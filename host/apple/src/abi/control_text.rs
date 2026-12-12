//! The UIKit control font/chrome callbacks, kept per runtime.
use super::*;
impl<D: DataSource> Bridge<D> {
    /// Register the synchronous plan-font hook used by subsequent boots,
    /// with the context it is handed back.
    pub fn set_fonts(&mut self, fonts: Option<FontsFn>, ctx: *mut c_void) {
        self.fonts = fonts;
        self.fonts_ctx = ctx;
    }

    /// Install the optional control hooks before boot; other presenters leave both absent.
    pub fn set_control_text(
        &mut self,
        text: Option<crate::control_text::ControlTextFn>,
        chrome: Option<crate::control_text::FieldChromeFn>,
    ) {
        self.control_text = text;
        self.field_chrome = chrome;
    }
    /// The measurer a boot or a reload lays out with: the host's text engine
    /// and its control measurements, or the monospace reference measurer, plus
    /// the shared renewed-view set observed by `CallbackMeasurer`.
    pub(super) fn measurer(
        &mut self,
        hooks: &Hooks,
    ) -> (
        Box<dyn TextMeasurer>,
        Rc<std::cell::RefCell<exact_kernel::id::IdSet<exact_kernel::ViewId>>>,
    ) {
        let renewed = Rc::new(std::cell::RefCell::new(exact_kernel::id::IdSet::default()));
        let Some(f) = hooks.measure else {
            return (Box::new(MonospaceMeasurer::default()), renewed);
        };
        let revision = (self.measure_revision)
            .get_or_insert_with(|| Rc::new(std::cell::Cell::new(0)))
            .clone();
        (
            Box::new(
                CallbackMeasurer::of(f, hooks)
                    .with_field_chrome(self.field_chrome)
                    .with_button_measure(self.button_measure)
                    .with_segmented_measure(self.segmented_measure)
                    .with_measure_revision(revision)
                    .with_renewed(renewed.clone()),
            ),
            renewed,
        )
    }
    /// Install button measurement before boot; absent leaves AppKit unchanged.
    pub fn set_button_measure(&mut self, measure: Option<crate::control_text::ButtonMeasureFn>) {
        self.button_measure = measure;
    }
    /// Install segmented control measurement before boot; absent leaves a
    /// group the size its host reports.
    pub fn set_segmented_measure(
        &mut self,
        measure: Option<crate::control_text::SegmentedMeasureFn>,
    ) {
        self.segmented_measure = measure;
    }
    /// Measuring traits (scale, content size, legibility, appearance) changed;
    /// preserve the safe area and other environment facts.
    pub fn control_text_changed(&mut self, hooks: Hooks) -> u32 {
        if let Some(revision) = &self.measure_revision {
            revision.set(revision.get().wrapping_add(1));
        }
        let fonts = self
            .control_text
            .map(|f| crate::control_text::ControlFonts {
                styles: crate::control_text::text_styles(f, hooks.ctx),
                button_fonts: Some(crate::control_text::button_fonts(f, hooks.ctx)),
                field_fonts: crate::control_text::field_fonts(f, hooks.ctx),
                bar_item_font: crate::control_text::bar_item_font(f, hooks.ctx),
            });
        let out = match self.host.as_mut() {
            Some(host) => host.measuring_traits_changed(fonts),
            None => not_booted(),
        };
        self.emit(out)
    }
    /// The text engine rounds line boxes to another scale now (LLP 1008 §3):
    /// every paragraph is measured again and the tree laid out.
    pub fn text_scale_changed(&mut self) -> u32 {
        if let Some(revision) = &self.measure_revision {
            revision.set(revision.get().wrapping_add(1));
        }
        let out = match self.host.as_mut() {
            Some(host) => host.text_scale_changed(),
            None => not_booted(),
        };
        self.emit(out)
    }
    /// The window's size, which every viewport unit resolves against
    /// everywhere; a nonpositive size clears it (LLP 1075.003 §9.11).
    pub fn screen(&mut self, width: f32, height: f32) -> u32 {
        let screen = (width > 0.0 && height > 0.0).then_some((width, height));
        let observed = self.live_clock.map(|clock| clock());
        let out = self
            .host
            .as_mut()
            .map_or_else(not_booted, |h| h.set_screen_at(screen, observed));
        self.emit(out)
    }
    /// What changed of the view at once (`exact_view`), from the input
    /// buffer's first `len` bytes, little-endian words: a mask of what is
    /// given (1 the window's size, 2 the safe-area insets, 4 the layout
    /// regions, 8 the viewport, 16 the segments' rects), the window's width
    /// and height (nonpositive clears it), the insets top, right, bottom and
    /// left, the viewport's width and height, the regions' count (20, or 0
    /// when every region is the safe area) and their insets, then, with 16,
    /// the segments' count and their `x y w h`, then, with 32, the software
    /// keyboard's overlap (LLP 1039 D9), then, with 64, owner block,
    /// placement and update records in `exact_host_covers`' format.
    pub fn view(&mut self, len: usize) -> u32 {
        let bytes = self.input.get(..len).unwrap_or(&[]);
        let word = |i: usize| {
            bytes
                .get(i * 4..i * 4 + 4)
                .map(|w| [w[0], w[1], w[2], w[3]])
        };
        let float = |i: usize| word(i).map(f32::from_le_bytes).unwrap_or(0.0);
        let (mask, count) = (
            word(0).map_or(0, u32::from_le_bytes),
            word(9).map_or(0, u32::from_le_bytes) as usize,
        );
        let given = |bit: u32| mask & bit != 0;
        // With 16, the rects' count follows the regions, then 4 words a rect.
        let rects = match given(16) {
            false => Some(0),
            true => word(10 + count).map(|w| u32::from_le_bytes(w) as usize),
        };
        let length = rects.and_then(|n| {
            n.checked_mul(4)?
                .checked_add(
                    10 + count
                        + usize::from(given(16))
                        + usize::from(given(32))
                        + 4 * usize::from(given(128))
                        + usize::from(given(256)),
                )?
                .checked_mul(4)
        });
        // A window's mode goes with no blocks or aspect-fit guide, which a refused size would keep.
        if (count != 0 && count != 20)
            || (given(256) && (given(64) || given(128)))
            || !length.is_some_and(|n| {
                if given(64) {
                    n <= bytes.len()
                } else {
                    n == bytes.len()
                }
            })
        {
            return self.refuse("view: malformed");
        }
        let end = length.unwrap();
        let mut owners = super::collections::BlockChanges::default();
        if given(64) {
            let Ok(records) = super::collections::records(&bytes[end..]) else {
                return self.refuse("view: malformed blocks");
            };
            for record in records {
                match owners.push(record) {
                    Ok(true) => {}
                    Ok(false) => return self.refuse("view: invalid block record"),
                    Err(why) => {
                        return self.refuse(&format!("view: {}", why.trim_start_matches("block: ")))
                    }
                }
            }
        }
        let rects = rects.unwrap_or(0);
        let (width, height) = (float(1), float(2));
        let screen = given(1).then(|| (width > 0.0 && height > 0.0).then_some((width, height)));
        let insets = given(2).then(|| [float(3), float(4), float(5), float(6)]);
        let size = given(8).then(|| (float(7), float(8)));
        let values: Vec<f32> = (10..10 + count).map(float).collect();
        let regions = given(4).then(|| crate::Host::<D>::regions_from(&values));
        if self.host.is_none() && mask != 0 && mask & !7 == 0 {
            let mut geometry = self.launch_layout.geometry.clone();
            if let Some(screen) = screen {
                geometry.screen = screen;
            }
            if let Some(insets) = insets {
                geometry.insets = Some(insets);
            }
            if let Some(regions) = regions {
                geometry.regions = regions;
            }
            let [top, right, bottom, left] = geometry.insets.unwrap_or_default();
            let env = exact_kernel::Env::default()
                .with_insets(top, right, bottom, left)
                .with_screen(geometry.screen)
                .with_regions(geometry.regions);
            if !env.is_finite() {
                return self.refuse("view: invalid environment");
            }
            self.launch_layout.geometry = geometry;
            return self.emit(r#"{"ops":[],"unchanged":true}"#.into());
        }
        // With 256, the window's display mode (bits 11–13) and full-screen flag (bit 28).
        let mode_at = end - usize::from(given(256)) * 4;
        let window_mode = given(256).then(|| {
            let prefs = exact_runner::Preferences::from_bits(
                word(mode_at / 4).map_or(0, u32::from_le_bytes),
            );
            (prefs.display_mode, prefs.fullscreen)
        });
        // With 128, the window's aspect-fit guide, x y width height, after the keyboard; no size clears it
        let fit_at = mode_at - usize::from(given(128)) * 16;
        let fit = given(128).then(|| {
            let r = [0, 1, 2, 3].map(|i| float(fit_at / 4 + i));
            (r[2] > 0.0 || r[3] > 0.0).then_some(r)
        });
        let last = fit_at - usize::from(given(32)) * 4;
        let segments = given(16)
            .then(|| super::segments::segment_rects(&bytes[(11 + count) * 4..last], rects as u32));
        let keyboard = given(32).then(|| float(last / 4));
        // A size, or a screen told or cleared, changes the view at the presenter's time
        let observed = self
            .live_clock
            .filter(|_| size.is_some() || screen.is_some())
            .map(|clock| clock());
        let (out, accepted) = match self.host.as_mut() {
            Some(h) => h.set_view_checked(
                screen,
                insets,
                regions,
                size,
                segments,
                keyboard,
                fit,
                window_mode,
                &owners.blocks,
                &owners.placements,
                owners.reports,
                observed,
            ),
            None => (not_booted(), false),
        };
        if accepted {
            self.sync_window_mode();
        }
        self.emit(out)
    }

    pub(super) fn sync_window_mode(&mut self) {
        if let Some(h) = self.host.as_ref() {
            let held = h.runner().viewport().preferences;
            (self.preferences.display_mode, self.preferences.fullscreen) =
                (held.display_mode, held.fullscreen);
        }
    }
    /// The safe-area insets changed. Before a boot, the next boot's first
    /// layout takes them (the latest told).
    pub fn insets(&mut self, top: f32, right: f32, bottom: f32, left: f32) -> u32 {
        if self.host.is_none() {
            if ![top, right, bottom, left].iter().all(|v| v.is_finite()) {
                return self.refuse("insets must be finite");
            }
            self.launch_layout.geometry.insets = Some([top, right, bottom, left]);
        }
        let out = self
            .host
            .as_mut()
            .map_or_else(not_booted, |h| h.set_insets(top, right, bottom, left));
        self.emit(out)
    }
    /// The layout regions' insets changed (LLP 1123 D10): twenty values,
    /// or none, when every region is the safe area.
    pub fn regions(&mut self, insets: &[f32]) -> u32 {
        let out = self.host.as_mut().map_or_else(not_booted, |h| {
            h.set_regions(crate::Host::<D>::regions_from(insets))
        });
        self.emit(out)
    }
    /// The title-bar area changed (Window Controls Overlay): x, y, width,
    /// height, or none, when the window gives no such area.
    pub fn titlebar_area(&mut self, rect: &[f32]) -> u32 {
        let out = self.host.as_mut().map_or_else(not_booted, |h| {
            h.set_titlebar_area(crate::Host::<D>::titlebar_area_from(rect))
        });
        self.emit(out)
    }
}

/// Invalid environment answers refuse the candidate rather than silently inheriting the page.
pub(super) fn prepare<D: DataSource>(
    runner: &mut exact_runner::Runner<D>,
    callback: Option<crate::control_text::ControlTextFn>,
    ctx: *mut c_void,
) -> Result<(), crate::HostError> {
    if let Some(callback) = callback {
        let mut env = runner.kernel().env();
        env.control_text_styles = Some(crate::control_text::text_styles(callback, ctx));
        env.button_fonts = Some(crate::control_text::button_fonts(callback, ctx));
        env.field_fonts = crate::control_text::field_fonts(callback, ctx);
        env.bar_item_font = crate::control_text::bar_item_font(callback, ctx);
        runner
            .kernel_mut()
            .set_env(env)
            .map_err(|e| crate::HostError::Layout(format!("control text: {e:?}")))?;
    }
    Ok(())
}
