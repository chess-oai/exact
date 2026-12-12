//! Retained relative `translate` and `:active translate` lengths
//! (LLP 1001 §1, LLP 1069.000 D3, LLP 1123 D5).

use super::LengthSpec;
use crate::{StyleId, StyleProps, StyleValueError, Vec2, ViewportUnit};

/// One axis of a retained relative `translate` or `:active translate`
/// length (LLP 1001 §1, LLP 1069.000 D3, LLP 1123 D5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TranslateLength {
    /// Fixed pixels on this axis.
    Points(f32),
    /// A single non-container viewport unit (`vw`..`dvh`).
    Viewport(ViewportUnit, f32),
    /// A root-font-relative length, optionally summed with pixels (`px + rem * root_font_size`).
    /// Both coefficients stay at `f64` precision through resolution and narrow once to `f32`.
    /// `rem` is always finite and non-zero, and `-0.0` is normalized to `0.0`.
    Rem {
        /// Constant pixel offset.
        px: f64,
        /// Non-zero root font size multiplier.
        rem: f64,
    },
}

impl TranslateLength {
    /// Construct a `px + rem` axis, collapsing `rem == 0` to `Points(px)` and
    /// refusing non-finite terms or a value that overflows at CSS's initial root size.
    pub fn rem(px: f64, rem: f64) -> Option<Self> {
        if !px.is_finite() || !rem.is_finite() {
            return None;
        }
        let px = px + 0.0;
        let rem = rem + 0.0;
        if rem == 0.0 {
            let px32 = px as f32;
            return px32.is_finite().then_some(Self::Points(px32 + 0.0));
        }
        // Validate against CSS's initial root size before clamping occurs at resolution time.
        let initial = (px + rem * f64::from(super::MEDIUM)) as f32;
        initial.is_finite().then_some(Self::Rem { px, rem })
    }

    /// Construct a single non-container viewport axis, collapsing `n == 0` to
    /// `Points(0.0)` and refusing container units or non-finite values.
    pub fn viewport(unit: ViewportUnit, n: f64) -> Option<Self> {
        if unit.is_container() || !n.is_finite() {
            return None;
        }
        let n32 = n as f32 + 0.0;
        if !n32.is_finite() {
            return None;
        }
        Some(if n32 == 0.0 {
            Self::Points(0.0)
        } else {
            Self::Viewport(unit, n32)
        })
    }

    /// Whether this axis reads a viewport dimension.
    pub fn reads_viewport(self) -> bool {
        matches!(self, Self::Viewport(..))
    }

    /// Whether this axis reads the root font size.
    pub fn reads_rem(self) -> bool {
        matches!(self, Self::Rem { .. })
    }

    /// Whether this axis retains a relative length (`rem` or viewport).
    pub fn is_relative(self) -> bool {
        matches!(self, Self::Viewport(..) | Self::Rem { .. })
    }

    /// Whether this axis resolves to a non-zero `f32` for every finite positive
    /// root font size (so static checks like `transformDragFor` can diagnose
    /// unconditionally non-identity translates without false positives on
    /// cancelling sums such as `calc(1rem - 16px)`).
    pub fn provably_nonzero(self) -> bool {
        match self {
            Self::Points(px) => px != 0.0,
            Self::Viewport(..) => false,
            Self::Rem { px, rem } => {
                debug_assert!(px.is_finite() && rem.is_finite() && rem != 0.0);
                // With `root_font_size > 0`, same-sign (or zero-px) terms cannot cancel.
                // Guard against subnormal underflow to 0.0 when narrowing to `f32`.
                ((px as f32) != 0.0 || (rem as f32) != 0.0)
                    && (px == 0.0 || px.signum() == rem.signum())
            }
        }
    }

    /// Whether this axis's viewport basis changed between `old` and `new`.
    pub(crate) fn reads_viewport_change(self, old: &crate::Env, new: &crate::Env) -> bool {
        matches!(self, Self::Viewport(u, _) if u.basis(old) != u.basis(new))
    }

    /// Resolve this axis to finite pixels under `env`, clamping `rem` overflow
    /// to `[-f32::MAX, f32::MAX]` so one overflowing axis cannot freeze its sibling.
    pub fn px(self, env: &crate::Env) -> f32 {
        let resolved = match self {
            Self::Points(px) => px,
            Self::Viewport(u, n) => u.resolve_px(n, env),
            Self::Rem { px, rem } => {
                let raw = px + rem * f64::from(env.root_font_size);
                if raw.is_nan() {
                    0.0
                } else {
                    let limit = f64::from(f32::MAX);
                    raw.clamp(-limit, limit) as f32 + 0.0
                }
            }
        };
        debug_assert!(resolved.is_finite());
        resolved
    }
}

impl StyleProps {
    /// Write resolved pixel offsets for `Translate` or `PressTranslate`,
    /// retaining its `LengthSpec::Translate`. Returns `false` if unchanged.
    pub(crate) fn set_resolved_vec2(&mut self, id: StyleId, v: Vec2) -> bool {
        debug_assert!(matches!(id, StyleId::Translate | StyleId::PressTranslate));
        if !v.x.is_finite() || !v.y.is_finite() {
            return false;
        }
        let had = self.mask.has(id);
        let slot = match id {
            StyleId::Translate => &mut self.translate,
            StyleId::PressTranslate => &mut self.press_translate,
            _ => return false,
        };
        if had && *slot == v {
            return false;
        }
        *slot = v;
        self.mask.set(id);
        true
    }

    /// Write resolved pixel depth for `TranslateZ`, retaining its
    /// `LengthSpec::TranslateZ`. Returns `false` if unchanged or non-finite.
    pub(crate) fn set_resolved_translate_z(&mut self, px: f32) -> bool {
        if !px.is_finite() {
            return false;
        }
        let had = self.mask.has(StyleId::TranslateZ);
        if had && self.translate_z == px {
            return false;
        }
        self.translate_z = px;
        self.mask.set(StyleId::TranslateZ);
        true
    }

    /// Set `Translate` or `PressTranslate` with retained relative lengths
    /// (LLP 1001 §1), storing provisional px at CSS's initial root size and
    /// unset viewport until the kernel resolves against `env`.
    pub fn set_viewport_translate(
        &mut self,
        id: StyleId,
        axes: [TranslateLength; 2],
    ) -> Result<(), StyleValueError> {
        if !matches!(id, StyleId::Translate | StyleId::PressTranslate) {
            return Err(StyleValueError::WrongKind {
                style: id,
                expected: "Translate or PressTranslate",
            });
        }
        let mut normalized = axes;
        for axis in &mut normalized {
            match *axis {
                TranslateLength::Points(px) if px.is_finite() => {}
                TranslateLength::Viewport(u, n) if !u.is_container() && n.is_finite() => {}
                TranslateLength::Rem { px, rem } => {
                    let Some(rem_axis @ TranslateLength::Rem { .. }) =
                        TranslateLength::rem(px, rem)
                    else {
                        return Err(StyleValueError::WrongKind {
                            style: id,
                            expected: "finite px, rem, or non-container viewport lengths",
                        });
                    };
                    *axis = rem_axis;
                }
                _ => {
                    return Err(StyleValueError::WrongKind {
                        style: id,
                        expected: "finite px, rem, or non-container viewport lengths",
                    });
                }
            }
        }
        let env = crate::Env::default();
        let provisional = Vec2 {
            x: normalized[0].px(&env),
            y: normalized[1].px(&env),
        };
        match id {
            StyleId::Translate => self.translate = provisional,
            StyleId::PressTranslate => self.press_translate = provisional,
            _ => unreachable!(),
        }
        let retained = normalized
            .iter()
            .any(|a| a.is_relative())
            .then_some(LengthSpec::Translate(normalized));
        self.relative.put(id, retained);
        self.mask.set(id);
        Ok(())
    }
}
