//! Projected top app bars for modal sheets (LLP 1156.008.001 B5).
use super::*;

impl<D: DataSource> Presenter<D> {
    pub(super) fn layout_sheet_bar(
        &self,
        route: ViewId,
        width: f32,
        scrolled: Option<bool>,
    ) -> Option<Shown<Top>> {
        let r = self.sheet_route_header(route)?;
        let scrolled = scrolled.unwrap_or_else(|| {
            self.content_scroller(route)
                .is_some_and(|s| self.scroll.get(&s).is_some_and(|at| at.1 > 0.5))
        });
        let plan = Top {
            scrolled,
            ..self.top_plan(r)
        };
        let dark = self.dark_at(r.shape.header);
        let mut authored =
            self.bar_colors_over(Some(r.shape.header), dark, || self.sheet_backdrop(route));
        if authored.container.is_none() && !plan.scrolled {
            let ground = self.sheet_backdrop(route);
            authored.container = Some(look::BarFill {
                paint: [0, 0, 0, 0],
                ground,
            });
        }
        let (_, safe, _) = self.bar_window();
        let margin = (self.viewport.0 - width).max(0.0) / 2.0;
        let inputs = Inputs {
            device_inks: &self.bars.device_inks,
            colors: BarColors {
                seed: self.bars.seed,
                ..authored
            },
            dark,
            font_scale: self.bar_font_scale(),
            width,
            edge: 0.0,
            sides: ((safe[3] - margin).max(0.0), (safe[1] - margin).max(0.0)),
        };
        let layout = Layout::top(&mut self.text.borrow_mut(), &plan, &inputs);
        let frame = [0.0, 0.0, layout.size.0, layout.size.1];
        Some(Shown {
            plan,
            layout,
            frame,
        })
    }

    pub(super) fn sync_sheet_bar(&mut self) {
        let Some((route, rect)) = self.top_sheet() else {
            self.bars.sheet_top = None;
            self.bars.sheet_key = None;
            return;
        };
        let epoch = self.host.kernel().epoch();
        let scroller = match self.bars.sheet_key {
            Some(k) if k.route == route && k.epoch == epoch => k.scroller,
            _ => self.content_scroller(route),
        };
        let scrolled = scroller.is_some_and(|s| self.scroll.get(&s).is_some_and(|at| at.1 > 0.5));
        let dark = self
            .sheet_route_header(route)
            .map_or_else(|| self.dark(), |r| self.dark_at(r.shape.header));
        let backdrop = self.sheet_backdrop(route);
        let key = SheetKey {
            route,
            epoch,
            width_bits: rect.2.to_bits(),
            scrolled,
            scroller,
            dark,
            backdrop,
            roles_gen: exact_kernel::style::roles::generation(),
            contrast: crate::paint::look::contrast().is_some(),
        };
        if self.bars.sheet_key != Some(key) {
            self.bars.sheet_key = Some(key);
            self.bars.sheet_top = self
                .layout_sheet_bar(route, rect.2, Some(scrolled))
                .map(|shown| (route, shown));
        }
        let page = self.chrome().frame;
        let handle = self.top_sheet_handle();
        if let Some((_, shown)) = self.bars.sheet_top.as_mut() {
            shown.frame = [
                page[0] + rect.0,
                page[1] + rect.1 + handle,
                shown.layout.size.0,
                shown.layout.size.1,
            ];
        }
    }

    /// A modal sheet route's projected top bar picture (LLP 1156.008.001 B5).
    pub(in crate::presenter) fn sheet_bar_picture(
        &mut self,
        route: ViewId,
        width: f32,
        active: bool,
    ) -> Option<std::rc::Rc<crate::paint::tape::Tape>> {
        self.sync_bars();
        self.ripple_bars();
        let _roles = self.host.runner().bind_roles();
        let owned;
        let shown = match self.bars.sheet_top.as_ref().filter(|(r, _)| {
            *r == route
                && self
                    .bars
                    .sheet_key
                    .is_some_and(|k| k.width_bits == width.to_bits())
        }) {
            Some((_, shown)) => shown,
            None => {
                owned = self.layout_sheet_bar(route, width, None)?;
                &owned
            }
        };
        let (now, still) = self.bar_clock();
        let lit = active
            .then(|| match self.bars.ripple.filter(|r| r.0 == SHEET_TOP) {
                Some((_, index, r)) => Some((index, Some((r, now, still)))),
                None => self
                    .bars
                    .focused
                    .filter(|f| f.0 == SHEET_TOP)
                    .map(|f| (f.1, None)),
            })
            .flatten();
        let text = self.text.clone();
        let title_opacity = self
            .sheet_route_header(route)
            .map_or(TitleOpacity::OPAQUE, |r| self.route_title_opacity(r));
        Some(crate::paint::stage::picture(|backend| {
            shown.layout.paint_with_title_opacity(
                backend,
                &mut text.borrow_mut(),
                lit,
                title_opacity,
            )
        }))
    }

    pub(in crate::presenter) fn prepare_sheet_bars(
        &mut self,
    ) -> BTreeMap<exact_kernel::NodeKey, std::rc::Rc<crate::paint::tape::Tape>> {
        let (width, top_modal, sheets, crossing) = self.sheet_bar_slots();
        for (modal, shown) in sheets {
            let bar = self
                .host
                .kernel()
                .node_by_key(shown)
                .map(|n| n.id)
                .and_then(|id| self.sheet_bar_picture(id, width, top_modal == Some(modal)));
            self.set_sheet_bar(modal, shown, bar);
        }
        let mut out = BTreeMap::new();
        for key in crossing {
            if let Some(id) = self.host.kernel().node_by_key(key).map(|n| n.id) {
                if let Some(tape) = self.sheet_bar_picture(id, width, false) {
                    out.insert(key, tape);
                }
            }
        }
        out
    }

    /// The top open sheet's bar target at page coordinates `(x, y)`, if any.
    pub(in crate::presenter) fn sheet_bar_target_at(
        &mut self,
        x: f32,
        y: f32,
    ) -> Option<(usize, What, (f32, f32))> {
        self.sync_bars();
        let (_, shown) = self.bars.sheet_top.as_ref()?;
        let page = self.chrome().frame;
        let (lx, ly) = (x + page[0] - shown.frame[0], y + page[1] - shown.frame[1]);
        if lx < 0.0 || ly < 0.0 || lx > shown.frame[2] || ly > shown.frame[3] {
            return None;
        }
        let index = shown.layout.target_at(lx, ly)?;
        let target = shown.layout.targets[index];
        target
            .enabled
            .then_some((index, target.what, target.held_at(lx, ly)))
    }

    pub(in crate::presenter) fn sheet_bar_ripple(
        &mut self,
        press: Option<(usize, (f32, f32))>,
        now_ms: f64,
    ) {
        let now = now_ms.max(self.host.now());
        match press {
            Some((index, point)) => {
                self.bars.ripple = Some((SHEET_TOP, index, Ripple::new(Some(point), now)));
                self.bars.rippled = None;
                self.dirty = true;
            }
            None => {
                if let Some((SHEET_TOP, _, ripple)) = &mut self.bars.ripple {
                    ripple.release(now, false);
                    self.dirty = true;
                }
            }
        }
    }

    /// The active modal sheet's bar plan and geometry for accessibility.
    pub(in crate::presenter) fn sheet_bar_access(&mut self) -> Option<SheetBarAccess> {
        self.sync_bars();
        let (route, shown) = self.bars.sheet_top.as_ref()?;
        let opacity = self
            .sheet_route_header(*route)
            .map_or(TitleOpacity::OPAQUE, |r| self.route_title_opacity(r));
        Some((
            shown.plan.clone(),
            shown.frame,
            shown.layout.targets.clone(),
            shown.layout.texts(),
            opacity,
        ))
    }
}
