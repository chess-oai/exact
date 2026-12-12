//! Accent ink placed directly on an authored bar fill (LLP 1115.001 D11).
use super::{opaque, told, Inputs, Role};
use crate::paint::look::{ink_on, luminance, over};
use crate::presenter::palette::{BarSwatches, Material, Palette};
use material_colors::{
    color::Rgb,
    dynamic_color::{DynamicColor, DynamicScheme, MaterialDynamicColors},
};

pub(super) const TEXT: f32 = 4.5;
pub(super) const SYMBOL: f32 = 3.0;

/// Whether `-exact-secondary-label` is using the unset Apple-column fallback
/// (no session override and no host palette report for `dark`).
pub(in crate::presenter::bars) fn secondary_label_unset(dark: bool) -> bool {
    exact_kernel::style::roles::role("-exact-secondary-label").is_some_and(|id| {
        exact_kernel::style::roles::overridden(id).is_none()
            && exact_kernel::style::roles::reported(exact_kernel::ColorValue::Role(id), dark)
                .is_none()
    })
}

/// Secondary subtitle ink on an authored bar background (LLP 1115.001 D11):
/// uses the ground scheme's `onSurfaceVariant` while it reads at 4.5:1 with
/// matching polarity on `ground` (falling through from the unset Apple-column
/// fallback to Material 3's opaque baseline when no contrast theme, session
/// override, or host palette supplied `-exact-secondary-label`), else `ink_on`.
pub(super) fn subtitle_ink_on(ground: [u8; 4]) -> [u8; 4] {
    let plain = ink_on(ground);
    let ground_dark = plain[0] == 255;
    let bg = luminance(ground) + 0.05;
    let reads = |ink: [u8; 4]| {
        let fg = luminance(over(ink, ground)) + 0.05;
        (fg > bg) == ground_dark && fg.max(bg) / fg.min(bg) >= TEXT
    };
    let variant = Role::OnSurfaceVariant.color(ground_dark);
    if reads(variant) {
        return variant;
    }
    if crate::paint::look::contrast().is_none() && secondary_label_unset(ground_dark) {
        let baseline = if ground_dark {
            [0xCA, 0xC4, 0xD0, 255]
        } else {
            [0x49, 0x45, 0x4F, 255]
        };
        if reads(baseline) {
            return baseline;
        }
    }
    plain
}

fn rgb([r, g, b, _]: [u8; 4]) -> Rgb {
    Rgb::new(r, g, b)
}

#[derive(Default)]
pub(in crate::presenter) struct DeviceInks {
    primary: DeviceFamily,
    secondary: DeviceFamily,
    error: DeviceFamily,
}

#[derive(Default, PartialEq, Eq)]
struct DeviceFamily {
    tones: Vec<[u8; 4]>,
    keys: [u32; 2],
}

impl super::super::State {
    pub(in crate::presenter) fn set_device_inks(
        &mut self,
        palette: &Palette,
        swatches: &BarSwatches,
    ) -> bool {
        use Material::*;
        let family = |roles: &[Material], extra: &[u32; 13]| {
            let tones = roles
                .iter()
                .flat_map(|&r| [false, true].map(|d| palette.rgba(r, d)))
                .chain(extra[..11].iter().map(|v| {
                    let [a, r, g, b] = v.to_be_bytes();
                    [r, g, b, a]
                }))
                .filter(|c| c[3] == 255)
                .collect();
            DeviceFamily {
                tones,
                keys: [extra[11], extra[12]],
            }
        };
        let primary = family(
            &[
                Primary,
                OnPrimary,
                PrimaryContainer,
                OnPrimaryContainer,
                InversePrimary,
            ],
            &swatches[0],
        );
        let secondary = family(
            &[
                Secondary,
                OnSecondary,
                SecondaryContainer,
                OnSecondaryContainer,
            ],
            &swatches[1],
        );
        let error = family(
            &[Error, OnError, ErrorContainer, OnErrorContainer],
            &swatches[2],
        );
        let changed = [
            primary != self.device_inks.primary,
            secondary != self.device_inks.secondary,
            error != self.device_inks.error,
        ];
        for (dirty, change) in self.ink_changed.iter_mut().zip(changed) {
            *dirty |= change;
        }
        self.device_inks = DeviceInks {
            primary,
            secondary,
            error,
        };
        changed.contains(&true)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Accent {
    Primary,
    Secondary,
    OnSecondaryContainer,
    Error,
}

impl Accent {
    fn device(self, dark: bool) -> [u8; 4] {
        match self {
            Self::Primary => Role::Primary.color(dark),
            Self::Secondary => told(Material::Secondary, dark, 0xFF62_5B71, 0xFFCC_C2DC),
            Self::OnSecondaryContainer => told(
                Material::OnSecondaryContainer,
                dark,
                0xFF1D_192B,
                0xFFE8_DEF8,
            ),
            Self::Error => Role::Error.color(dark),
        }
    }

    fn role(self) -> DynamicColor<'static> {
        match self {
            Self::Primary => MaterialDynamicColors::primary(),
            Self::Secondary => MaterialDynamicColors::secondary(),
            Self::OnSecondaryContainer => MaterialDynamicColors::on_secondary_container(),
            Self::Error => MaterialDynamicColors::error(),
        }
    }
}

impl Inputs<'_> {
    pub(super) fn accent_ink(
        &self,
        scheme: Option<&DynamicScheme>,
        accent: Accent,
        ground: Option<[u8; 4]>,
        minimum: f32,
    ) -> [u8; 4] {
        let role = accent.role();
        let ink = scheme.map_or_else(|| accent.device(self.dark), |s| opaque(role.get_rgb(s)));
        let Some(background) = ground else { return ink };
        let ground = luminance(background) + 0.05;
        let contrast = |ink| {
            let y = luminance(over(ink, background)) + 0.05;
            y.max(ground) / y.min(ground)
        };
        let reads = |ink| contrast(ink) >= minimum;
        if reads(ink) {
            return ink;
        }
        let counterpart = scheme.map_or_else(
            || accent.device(!self.dark),
            |s| {
                let other = DynamicScheme {
                    is_dark: !s.is_dark,
                    ..s.clone()
                };
                opaque(role.get_rgb(&other))
            },
        );
        if reads(counterpart) {
            return counterpart;
        }

        let black = [0, 0, 0, 255];
        let white = [255; 4];
        let plain = ink_on(background);
        let palette = if let Some(scheme) = scheme {
            *role.palette(scheme)
        } else {
            let family = match accent {
                Accent::Primary => &self.device_inks.primary,
                Accent::Secondary | Accent::OnSecondaryContainer => &self.device_inks.secondary,
                Accent::Error => &self.device_inks.error,
            };
            if let Some(ink) = family
                .tones
                .iter()
                .copied()
                .filter(|&c| c != black && c != white && reads(c))
                .min_by(|a, b| contrast(*a).total_cmp(&contrast(*b)))
            {
                return ink;
            }
            let [alpha, r, g, b] = family.keys[self.dark as usize].to_be_bytes();
            if alpha == 0 {
                return plain;
            }
            material_colors::palette::TonalPalette::from_hct(Rgb::new(r, g, b).into())
        };
        let ground_tone = rgb(background).as_lstar();
        let at = |tone| opaque(palette.get_hct(tone).into());
        let suggested = at(DynamicColor::foreground_tone(
            ground_tone,
            f64::from(minimum),
        ));
        if suggested != black && suggested != white && reads(suggested) {
            return suggested;
        }

        // A midtone can leave less than one HCT tone between readable ink and black or white.
        let ends = if plain == black {
            [0., 100.]
        } else {
            [100., 0.]
        };
        for mut end in ends {
            let endpoint = at(end);
            if !reads(endpoint) {
                continue;
            }
            let mut near = ground_tone;
            loop {
                let mid = (near + end) / 2.;
                if mid == near || mid == end {
                    break;
                }
                let ink = at(mid);
                if ink == endpoint {
                    end = mid;
                } else if reads(ink) {
                    return ink;
                } else {
                    near = mid;
                }
            }
        }
        plain
    }
}
