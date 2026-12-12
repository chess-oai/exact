//! Host environment invalidation. @ref LLP 1104 D4.
use super::*;

impl Kernel {
    /// The published epoch: bumps on every commit that changed something.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// Bumps on any commit that can change `handoff::pair_routes` (creating,
    /// destroying, reparenting, reordering, re-displaying, or changing a
    /// `sharedElement` prop) and on [`Kernel::reset`].
    pub fn shared_element_epoch(&self) -> u64 {
        self.shared_element_epoch
    }

    /// Monotonic count of commits that changed the displayed `value` of `key`
    /// (`bound_field_value` for text inputs, raw `PropId::Value` otherwise).
    pub fn value_revision(&self, key: NodeKey) -> u64 {
        self.value_revisions.get(&key).copied().unwrap_or(0)
    }

    /// What moves whenever a trial measure (`Kernel::measure_block`) could
    /// answer differently: the incarnation, the epoch (a commit that changed
    /// something) and the layout publications. A host that keeps measures
    /// keeps them while this stands: a change a trial would read either is
    /// such a commit or waits for a layout (`measure_block` refuses until).
    pub fn layout_stamp(&self) -> (u64, u64, u64) {
        (self.incarnation, self.epoch, self.arena.last_pass())
    }

    /// The kernel incarnation: bumps on every [`Kernel::reset`]. Keys from an
    /// earlier incarnation never resolve.
    pub fn incarnation(&self) -> u64 {
        self.incarnation
    }

    /// Continue a session's commit sequence in a replacement kernel (LLP 1029.000.002 D10).
    pub fn continue_epoch(&mut self, previous: u64) {
        self.epoch = self.epoch.max(previous);
        self.shared_element_epoch = self.shared_element_epoch.max(previous);
    }

    /// Restore the host's previous scale report after a refused update, including
    /// its absence. An absent report uses the layout default of one.
    pub fn restore_display_scale_report(&mut self, scale: Option<f32>) -> Result<(), KernelError> {
        self.set_display_scale(scale.unwrap_or(1.0))?;
        if scale.is_none() {
            self.arena.display_scale = None;
            self.arena.display_scale_next = None;
        }
        Ok(())
    }

    /// Format an instant with the same host that measures its reserved width.
    pub fn format_time(&mut self, request: &crate::time::TimeRequest<'_>) -> Option<String> {
        self.measurer.format_time(request)
    }

    /// Say which font stacks, by id, are the system's (LLP 1115.000 D12.3):
    /// those whose first member is a generic family. Bold Text weights
    /// them; unsaid, the eight generic stacks are.
    pub fn set_system_stacks(&mut self, system: Vec<bool>) {
        self.arena.system_stacks = system;
    }

    /// Whether Bold Text weights stack `family` now (LLP 1115.000 D12.3):
    /// the setting on, as the last commit applied it, and the stack the
    /// system's. A binding reading a font outside the plan (LLP 1121 D12)
    /// steps its weight by it.
    pub fn bold_text_weights(&self, family: u16) -> bool {
        self.arena.bold_text && self.arena.system_family(family)
    }

    /// The pixels one device pixel is on this display (what the hairline
    /// resolves to).
    pub fn device_pixel(&self) -> f32 {
        crate::style::relative::device_pixel(self.arena.display_scale.unwrap_or(1.0))
    }

    /// How many stacks [`Self::set_system_stacks`] has said: a runner says
    /// a runtime stack's too once it interns one.
    pub fn system_stack_count(&self) -> usize {
        self.arena.system_stacks.len()
    }

    /// Measure every paragraph again (LLP 1008 §3): the host's text engine
    /// rounds line boxes to another display's device pixels now (a Mac window
    /// moved to a display of another scale). Each paragraph's metric
    /// revision moves, so no answer from before stands, and the next layout
    /// measures it. Whether there was any text.
    pub fn remeasure_text(&mut self) -> bool {
        let owners: std::collections::BTreeSet<u32> = (self.arena.iter_live())
            .filter(|&slot| {
                matches!(
                    self.arena.node_type(slot),
                    NodeType::Text | NodeType::TextInput
                )
            })
            .map(|slot| self.arena.measure_owner(slot))
            .collect();
        for &owner in &owners {
            self.remeasure_paragraph(owner);
        }
        !owners.is_empty()
    }

    /// Say whether text whose direction is unsaid takes each paragraph's
    /// base direction from its first strong character (LLP 1060.000 D3): a
    /// host whose platform fixes the layout direction for the process, and
    /// draws its own text so, says it before the first commit. Every
    /// paragraph is measured again. Whether it changed.
    pub fn set_natural_text(&mut self, on: bool) -> bool {
        if self.arena.natural_text == on {
            return false;
        }
        self.arena.natural_text = on;
        self.remeasure_text();
        true
    }

    /// Say whether Bold Text is on (LLP 1115.000 D12.3): the person's
    /// accessibility setting, which weights the system font, an authored
    /// weight included, and leaves a family the app ships alone. The next
    /// commit applies it. Whether it changed.
    pub fn set_bold_text(&mut self, on: bool) -> bool {
        if self.arena.bold_text_next.unwrap_or(self.arena.bold_text) == on {
            return false;
        }
        self.arena.bold_text_next = Some(on);
        true
    }

    /// The page's environment: what `env(safe-area-inset-*)`,
    /// `env(viewport-segment-*)`, `env(titlebar-area-*)` and the layout
    /// regions' `env(-exact-<region>-inset-*)` lengths resolve to (LLP 1001
    /// §2; LLP 1078 D3; LLP 1123 D10).
    pub fn env(&self) -> Env {
        self.arena.env().clone()
    }

    /// Layouts published by the kernel using any provisional native field or button measure.
    /// Hosts count presented batches separately; relayouts can remain silent.
    pub fn provisional_layouts(&self) -> u64 {
        self.provisional_layouts
    }

    /// How many layouts the kernel has made whose frames and observations stand, a trial's
    /// not among them: a reader of the layout's facts compares it to know a new layout from
    /// a report the next layout has yet to take (LLP 1123 D6).
    pub fn layouts(&self) -> u64 {
        self.layouts
    }

    /// Set the insets, the layout regions (LLP 1123 D10), the default padding (D11), the
    /// title-bar area and control text styles of the environment — what the host reports with the viewport (a
    /// rotation changes them); the segment grid
    /// `env` carries is ignored, [`Kernel::set_segments`] being its twin.
    /// Every node whose style holds an `env()` length gets its engine style
    /// re-derived and is marked dirty; returns whether any did (a layout is
    /// owed then). Changed control fonts immediately re-resolve `em` rows and
    /// invalidate the controls that read them. Non-finite/nonpositive font sizes,
    /// non-finite insets and a negative default padding are refused. A `reset` keeps the
    /// environment: it is the host's.
    pub fn set_env(&mut self, env: Env) -> Result<bool, KernelError> {
        if !env.is_finite() {
            return Err(LayoutError::InvalidEnv.into());
        }
        let next = self
            .arena
            .env()
            .with_insets(env.top, env.right, env.bottom, env.left);
        // Keep the live session keyboard rect once a host reports `SessionUpdate::keyboard`,
        // so safe-area or title-bar `set_env` updates do not clear `env(keyboard-inset-*)`.
        let keyboard_inset = if self
            .arena
            .observations
            .keyboards
            .session_keyboard_rect((0.0, 0.0))
            .is_some()
        {
            next.keyboard_inset
        } else {
            env.keyboard_inset
        };
        let next = Env {
            control_text_styles: env.control_text_styles,
            button_fonts: env.button_fonts,
            field_fonts: env.field_fonts,
            bar_item_font: env.bar_item_font,
            screen: env.screen,
            regions: env.regions,
            default_padding: env.default_padding,
            titlebar_area: env.titlebar_area,
            keyboard_inset,
            ..next
        };
        self.replace_env(next)
    }

    /// Set the document's virtual-keyboard intersection rectangle in the layout
    /// viewport's points (W3C VirtualKeyboard API §4.3; LLP 1123 Q2, LLP 1008
    /// §9). Refuses non-finite coordinates or a negative size. Re-derives and
    /// dirties only the nodes whose style reads `env(keyboard-inset-*)`.
    pub fn set_keyboard_inset(&mut self, rect: Rect) -> Result<bool, KernelError> {
        let next = self.arena.env().with_keyboard_inset(rect);
        if !next.is_finite() {
            return Err(LayoutError::InvalidEnv.into());
        }
        self.replace_env(next)
    }

    /// Current layout viewport basis for retained `Translate` and `PressTranslate` rows.
    pub fn viewport_basis(&self) -> (f32, f32) {
        self.arena.translate_viewport_basis()
    }

    /// Whether `env` in place of the environment moves the basis a retained
    /// viewport-relative `translate` or `:active translate` reads, so that
    /// setting it restates one.
    pub fn restates_viewport_translate(&self, env: &Env) -> bool {
        if self.arena.relative.translates.is_empty() {
            return false;
        }
        let (now, next) = (
            self.arena.translate_env(),
            NodeArena::env_with_translate_basis(env, self.arena.translate_viewport),
        );
        let mut reading = self.translates_reading_change(&now, &next);
        reading.next().is_some()
    }

    /// Whether `env` in place of the environment moves the viewport basis read
    /// by any live node's non-translate viewport length (dimension, object
    /// position, grid track, or relative style/look row).
    pub fn reads_viewport_change(&self, env: &Env) -> bool {
        let old = self.arena.env();
        let old_vp = old
            .screen
            .unwrap_or((old.viewport_width, old.viewport_height));
        let new_vp = env
            .screen
            .unwrap_or((env.viewport_width, env.viewport_height));
        if old_vp == new_vp {
            return false;
        }
        let dim = |d: &Dimension| match d {
            Dimension::Viewport(u, _) => !u.is_container() && u.basis(old) != u.basis(env),
            Dimension::Compare(c) => c.reads_viewport_change(old, env),
            _ => false,
        };
        let relative = |rel: &crate::style::relative::Relative| {
            rel.iter_specs().any(|(_, spec)| {
                !matches!(spec, crate::style::relative::LengthSpec::Translate(_))
                    && spec.reads_viewport_change(old, env)
            })
        };
        self.arena.iter_live().any(|slot| {
            let style = self.arena.style(slot);
            if relative(&style.relative)
                || self
                    .arena
                    .looks(slot)
                    .iter()
                    .any(|(_, p)| relative(&p.relative))
            {
                return true;
            }
            style.mask.iter().any(|id| match style.get(id) {
                RowValue::Dimension(d) => dim(&d),
                RowValue::ObjectPosition(p) => {
                    dim(&p.x)
                        || dim(&p.y)
                        || p.calculations()
                            .into_iter()
                            .flatten()
                            .any(|c| c.reads_viewport_change(old, env))
                }
                _ => match id {
                    StyleId::GridTemplateColumns => {
                        style.rare.grid_template_columns.reads_viewport()
                    }
                    StyleId::GridTemplateRows => style.rare.grid_template_rows.reads_viewport(),
                    _ => false,
                },
            })
        })
    }

    /// The resolved `PressTranslate` of each node whose `:active translate`
    /// is viewport-relative, by view.
    pub fn viewport_press_translates(&self) -> Vec<(ViewId, crate::Vec2)> {
        self.arena
            .relative
            .translates
            .iter()
            .filter_map(|slot| {
                let style = self.arena.style(slot);
                style
                    .relative
                    .get_spec(StyleId::PressTranslate)
                    .is_some_and(|spec| {
                        matches!(
                            spec,
                            crate::style::relative::LengthSpec::Translate(axes)
                                if axes.iter().any(|a| a.reads_viewport())
                        )
                    })
                    .then(|| (self.arena.local_id(slot), style.press_translate))
            })
            .collect()
    }

    /// Update the layout viewport basis (`viewport_width`, `viewport_height`)
    /// for retained `Translate` and `PressTranslate` rows before a resize commit,
    /// leaving `env` and all layout-affecting viewport lengths to the next layout
    /// pass. Returns `Ok(false)` (layout is never owed); `Translate` and
    /// `PressTranslate` changes are recorded for [`Kernel::take_restated`].
    pub fn set_viewport_basis(&mut self, width: f32, height: f32) -> Result<bool, KernelError> {
        if !width.is_finite() || !height.is_finite() || width < 0.0 || height < 0.0 {
            return Err(LayoutError::InvalidEnv.into());
        }
        if self.arena.translate_viewport_basis() == (width, height) {
            return Ok(false);
        }
        if self.arena.env().screen.is_some() || self.arena.relative.translates.is_empty() {
            self.arena.set_translate_viewport(Some((width, height)));
            return Ok(false);
        }
        let old_env = self.arena.translate_env().into_owned();
        self.arena.set_translate_viewport(Some((width, height)));
        let new_env = self.arena.translate_env().into_owned();
        self.restate_viewport_translates(&old_env, &new_env);
        Ok(false)
    }

    /// Set the viewport segments (LLP 1078 D3): `cols × rows` rects,
    /// row-major, in the layout viewport's points — none for one segment,
    /// where CSS defines no segment variable. Refuses a zero count, a count
    /// that is not `cols × rows` (any rect on a 1 × 1 grid), and a
    /// non-finite rect. Re-derives and dirties exactly the nodes whose style
    /// reads the environment, as `set_env` does, and says whether any did.
    pub fn set_segments(
        &mut self,
        cols: u8,
        rows: u8,
        segments: Vec<Rect>,
    ) -> Result<bool, KernelError> {
        let next = self.arena.env().with_segments(cols, rows, segments);
        if !next.segments_consistent() || !next.is_finite() {
            return Err(LayoutError::InvalidSegments.into());
        }
        // A box outside every owner that reads an owner segment reads the document's (LLP 1123
        // D16), and its calculation is derived again with every other
        self.replace_env(next)
    }

    /// Lay borders out as a terminal does: a drawn side is one cell (LLP
    /// 1101.001 P13). The terminal host sets it on its own kernel before
    /// the tree is built; it is this kernel's alone.
    pub fn set_cell_borders(&mut self, on: bool) {
        let next = self.arena.env().with_cell_borders(on);
        let _ = self.replace_env(next);
    }

    /// Resolve borders to whole device pixels before layout. The Apple host
    /// enables this before boot; authored widths remain in the style rows.
    pub fn set_pixel_borders(&mut self) {
        let mut next = self.arena.env().clone();
        next.border_scale = Some(self.display_scale());
        let _ = self.replace_env(next);
    }

    /// Whether a display scale can move a hairline or a snapped border.
    pub fn has_display_lengths(&self) -> bool {
        self.has_hairlines()
            || (self.arena.env().border_scale.is_some()
                && self.arena.iter_live().any(|slot| {
                    self.arena
                        .effective_style(slot)
                        .border_widths()
                        .iter()
                        .any(|w| *w > 0.0)
                }))
    }

    /// Lay spaces out as a terminal does: a padding, margin or gap in points
    /// is whole cells on its axis (LLP 1101 §4, LLP 1121 stage 11 (c)). The
    /// terminal host sets it beside [`Self::set_cell_borders`]; it is this
    /// kernel's alone.
    pub fn set_cell_spaces(&mut self, on: bool) {
        let next = self.arena.env().with_cell_spaces(on);
        let _ = self.replace_env(next);
    }

    pub(super) fn apply_layout_viewport(&mut self, offer: Offer) -> Result<bool, KernelError> {
        use crate::AxisOffer::Definite;
        if !matches!((offer.width, offer.height), (Definite(w), Definite(h)) if w >= 0.0 && h >= 0.0)
        {
            return Ok(false);
        }
        let mut next = self.arena.env().with_viewport(offer);
        if let Some(rect) = self
            .arena
            .observations
            .keyboards
            .session_keyboard_rect((next.viewport_width, next.viewport_height))
        {
            next.keyboard_inset = rect;
        }
        if *self.arena.env() == next {
            if self.arena.translate_viewport.is_some() {
                let old_tr = self.arena.translate_env().into_owned();
                self.arena.set_translate_viewport(None);
                let new_tr = self.arena.env().clone();
                self.restate_viewport_translates(&old_tr, &new_tr);
            }
            return Ok(false);
        }
        self.replace_env_inner(next, true)
    }

    pub(super) fn replace_env(&mut self, env: Env) -> Result<bool, KernelError> {
        self.replace_env_inner(env, false)
    }

    /// Live views whose non-translate style or look rows resolved to new px
    /// outside a commit (for example on a viewport or container resize), in
    /// deterministic order.
    pub fn take_restated_styles(&mut self) -> Vec<crate::ViewId> {
        if self.arena.relative.restated_styles.is_empty() {
            return Vec::new();
        }
        let restated = std::mem::take(&mut self.arena.relative.restated_styles);
        let mut out: Vec<crate::ViewId> = restated
            .into_iter()
            .filter_map(|key| {
                let slot = self.arena.resolve(key);
                debug_assert!(slot.is_some(), "dead key leaked in restated_styles");
                slot.map(|s| self.arena.local_id(s))
            })
            .collect();
        out.sort_unstable();
        out
    }

    fn replace_env_inner(&mut self, env: Env, adopt_viewport: bool) -> Result<bool, KernelError> {
        if *self.arena.env() == env {
            return Ok(false);
        }
        let only_keyboard_inset = self.arena.env().with_keyboard_inset(env.keyboard_inset) == env;
        let control_changed = self.arena.env().control_text_styles != env.control_text_styles
            || self.arena.env().button_fonts != env.button_fonts
            || self.arena.env().field_fonts != env.field_fonts
            || self.arena.env().bar_item_font != env.bar_item_font;
        let next_tr_basis = (!adopt_viewport)
            .then_some(self.arena.translate_viewport)
            .flatten();
        let viewport_users: Vec<_> = if self.arena.relative.all.is_empty() {
            Vec::new()
        } else {
            let old_tr = self.arena.translate_env();
            let new_tr = NodeArena::env_with_translate_basis(&env, next_tr_basis);
            self.arena
                .relative
                .all
                .iter()
                .filter(|&slot| {
                    let reads = |in_style: bool, (_, spec): (StyleId, &crate::style::relative::LengthSpec)| match spec {
                        crate::style::relative::LengthSpec::Translate(axes) => {
                            if axes.iter().any(|a| a.reads_viewport()) {
                                debug_assert!(
                                    !in_style || self.arena.relative.translates.contains(slot)
                                );
                                spec.reads_viewport_change(&old_tr, &new_tr)
                            } else {
                                false
                            }
                        }
                        _ => spec.reads_viewport_change(self.arena.env(), &env),
                    };
                    self.arena
                        .style(slot)
                        .relative
                        .iter_specs()
                        .any(|pair| reads(true, pair))
                        || self
                            .arena
                            .looks(slot)
                            .iter()
                            .any(|(_, p)| p.relative.iter_specs().any(|pair| reads(false, pair)))
                })
                .collect()
        };
        // Host border and cell rules can change plain px lengths too.
        let box_rules_changed = self.arena.env().cell_spaces != env.cell_spaces
            || self.arena.env().cell_borders != env.cell_borders
            || self.arena.env().border_scale != env.border_scale;
        // Restyle a box padded by default, which moves with the default (LLP 1123 D11)
        let padding_changed = self.arena.env().default_padding != env.default_padding;
        let before: Vec<_> = if control_changed {
            self.arena
                .iter_live()
                .filter(|&s| {
                    self.arena.is_native_text_control(s)
                        || self.arena.is_native_button(s)
                        || self.arena.is_native_sized_control(s)
                        || self.arena.hosted_readout(s)
                })
                .map(|s| {
                    (
                        s,
                        self.arena.computed_inherited(s),
                        self.arena.control_font(s).map(|f| f.family.clone()),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        if only_keyboard_inset {
            self.arena.set_keyboard_inset_env(env);
        } else {
            self.arena.set_env(env);
        }
        self.arena.set_translate_viewport(next_tr_basis);
        let users: Vec<u32> = if only_keyboard_inset {
            self.arena
                .iter_live()
                .filter(|&s| slot_reads_keyboard_inset(&self.arena, s))
                .collect()
        } else {
            self.arena
                .iter_live()
                // A covered box too: its top cover can hold an inset (cover.rs).
                .filter(|s| {
                    box_rules_changed
                        || uses_env(self.arena.style(*s))
                        || padding_changed
                            && block::reservation::pads_by_default(self.arena.style(*s))
                        || self.arena.cover(*s).is_some()
                        || self.arena.neutral_alert(*s)
                })
                .collect()
        };
        if !only_keyboard_inset || !users.is_empty() {
            if let Some(r) = &mut self.region {
                r.invalidate();
            }
        }
        let mut touched = Vec::new();
        let mut receipt = CommitReceipt::default();
        for slot in &users {
            if let (Some(node), Some(layout)) =
                (self.arena.taffy(*slot), self.layout.as_deref_mut())
            {
                layout.restyle(&self.arena, *slot, node);
                layout.mark_dirty(node);
            }
            self.arena.flags_mut(*slot).insert(NodeFlags::STYLE_DIRTY);
            self.restyled.insert(self.arena.key(*slot));
            self.inline_image_resized(*slot);
            // A run's padding, border and margin are its paragraph's measurement.
            if self.arena.is_inline_run(*slot) {
                self.remeasure_paragraph(*slot);
            }
            if self
                .arena
                .style(*slot)
                .mask
                .has(StyleId::TextUnderlineOffset)
            {
                self.arena.revise_text(*slot, false);
                let mut unmirrored = Unmirrored;
                let layout = self.layout.as_deref_mut().unwrap_or(&mut unmirrored);
                txn::propagate_inherited(
                    &mut self.arena,
                    layout,
                    *slot,
                    StyleMask::of(StyleId::TextUnderlineOffset),
                    &mut touched,
                    &mut receipt,
                );
            }
        }
        // A replayed row checks its styles, which a handle leaves as they
        // were, not what the handle now resolves to
        if !users.is_empty() {
            if let Some(tree) = self.layout.as_deref_mut().and_then(|l| l.tree()) {
                tree.forget_memo();
            }
        }
        let mut controls_dirty = false;
        let mut unmirrored = Unmirrored;
        let layout = self.layout.as_deref_mut().unwrap_or(&mut unmirrored);
        for (slot, old, old_family) in before {
            self.arena.relative.invalidate(slot);
            let changed = old.changed_mask(&self.arena.computed_inherited(slot));
            let family_changed = !self.arena.style(slot).mask.has(StyleId::FontFamily)
                && old_family.as_deref()
                    != self.arena.control_font(slot).map(|f| f.family.as_str());
            if !changed.is_empty() || family_changed {
                if self.arena.hosted_readout(slot) {
                    crate::arena::bar_text::bar_type_changed(
                        &mut self.arena,
                        layout,
                        slot,
                        &mut touched,
                    );
                } else {
                    txn::control_env_changed(
                        &mut self.arena,
                        layout,
                        slot,
                        &mut touched,
                        &mut receipt,
                    );
                }
                controls_dirty = true;
            }
        }
        for &slot in &viewport_users {
            self.arena.relative.invalidate(slot);
        }
        let resolved = (control_changed || !viewport_users.is_empty())
            && txn::relative::resolve_queued(&mut self.arena, layout, &mut touched);
        self.restyled.extend(touched);
        #[cfg(debug_assertions)]
        self.assert_viewport_translates_synced(&self.arena.translate_env());
        Ok(!users.is_empty() || controls_dirty || resolved)
    }

    /// The slots whose retained viewport translate reads a basis that differs
    /// between `old` and `new`.
    fn translates_reading_change<'a>(
        &'a self,
        old: &'a Env,
        new: &'a Env,
    ) -> impl Iterator<Item = u32> + 'a {
        self.arena.relative.translates.iter().filter(move |&slot| {
            #[cfg(test)]
            RESTATE_SCANNED.with(|c| c.set(c.get() + 1));
            self.arena
                .style(slot)
                .relative
                .iter_specs()
                .any(|(_, spec)| {
                    matches!(spec, crate::style::relative::LengthSpec::Translate(_))
                        && spec.reads_viewport_change(old, new)
                })
        })
    }

    fn restate_viewport_translates(&mut self, old_env: &Env, new_env: &Env) {
        if self.arena.relative.translates.is_empty() {
            return;
        }
        let slots: Vec<u32> = self.translates_reading_change(old_env, new_env).collect();
        for slot in slots {
            let mut next = StyleProps::clone(self.arena.style(slot));
            let mut changed = StyleMask::EMPTY;
            for (id, spec) in self.arena.style(slot).relative.iter_specs() {
                if let Some(v) = spec.vec2(new_env) {
                    if next.set_resolved_vec2(id, v) {
                        changed.set(id);
                    }
                }
            }
            if changed.is_empty() {
                continue;
            }
            self.arena.set_resolved_translate(slot, next);
            let (key, live) = (self.arena.key(slot), self.arena.live_count());
            self.arena.relative.record_restated(key, changed, live);
            self.restyled.insert(key);
            self.arena.mark_export_dirty(slot, NodeFlags::PAINT_DIRTY);
        }
        #[cfg(debug_assertions)]
        self.assert_viewport_translates_synced(new_env);
    }
}

/// Whether `slot` reads `env(keyboard-inset-*)` directly or through an inherited custom property.
fn slot_reads_keyboard_inset(arena: &NodeArena, slot: u32) -> bool {
    if crate::style::env::reads_keyboard_inset(arena.style(slot)) {
        return true;
    }
    if arena.readers.properties.contains(slot) {
        if let Some(props) = &arena.env_of(slot).properties {
            return props
                .0
                .iter()
                .filter_map(|(_, v, _)| v.as_ref())
                .any(crate::style::calc::Node::reads_keyboard_inset);
        }
    }
    false
}

impl Kernel {
    #[cfg(debug_assertions)]
    fn assert_viewport_translates_synced(&self, env: &Env) {
        for slot in self.arena.relative.translates.iter() {
            debug_assert!(self.arena.is_live(slot), "dead slot in relative.translates");
            let s = self.arena.style(slot);
            debug_assert!(
                crate::txn::relative::retains_viewport_translate(&s.relative),
                "slot in relative.translates lacks a viewport translate"
            );
            for (id, spec) in s.relative.iter_specs() {
                if let Some(expected) = spec.vec2(env) {
                    if !expected.x.is_finite() || !expected.y.is_finite() {
                        continue;
                    }
                    let actual = match id {
                        StyleId::Translate => s.translate,
                        StyleId::PressTranslate => s.press_translate,
                        _ => unreachable!(),
                    };
                    debug_assert_eq!(actual, expected, "viewport translate row out of sync");
                }
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    static RESTATE_SCANNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod viewport_basis_scan_tests {
    use super::*;
    use crate::style::relative::TranslateLength::{self, Points, Viewport};
    use crate::{StyleValue, ViewportUnit::Vh};

    fn translate(y: TranslateLength) -> Box<StyleProps> {
        let mut s = StyleProps::default();
        s.set_viewport_translate(StyleId::Translate, [Points(0.0), y])
            .unwrap();
        Box::new(s)
    }

    /// The nodes `set_viewport_basis` looked at to move the viewport to `height`.
    fn scanned(k: &mut Kernel, height: f32) -> usize {
        RESTATE_SCANNED.with(|c| c.set(0));
        assert!(!k.set_viewport_basis(400.0, height).unwrap());
        RESTATE_SCANNED.with(|c| c.get())
    }

    #[test]
    fn set_viewport_basis_scans_only_viewport_translates() {
        let mut k = Kernel::with_monospace();
        let children: Vec<ViewId> = (2..2002).collect();
        let (id, node_type) = (1, NodeType::View);
        let mut ops = vec![Op::CreateView { id, node_type }];
        for &id in &children {
            let mut rem = StyleProps::default();
            let size = StyleValue::Text("1rem".into());
            rem.set_dynamic(StyleId::FontSize, &size).unwrap();
            let (node_type, patch) = (NodeType::Text, Box::new(rem));
            ops.extend([Op::CreateView { id, node_type }, Op::SetStyle { id, patch }]);
        }
        ops.extend([Op::SetChildren { id, children }, Op::AttachRoot { id }]);
        k.apply(0, 1, &ops).unwrap();
        k.compute_layout(1, Offer::definite(400.0, 200.0)).unwrap();
        // 2,000 `1rem` nodes and no viewport translate: none is looked at
        assert_eq!(scanned(&mut k, 600.0), 0);
        assert!(k.restated_is_empty());
        let vh = |id| Op::SetStyle {
            id,
            patch: translate(Viewport(Vh, 50.0)),
        };
        k.apply(1, 2, &[vh(2)]).unwrap();
        assert_eq!(k.node(2).unwrap().style.translate.y, 300.0);
        assert_eq!(scanned(&mut k, 800.0), 1);
        assert_eq!(k.node(2).unwrap().style.translate.y, 400.0);
        let _ = k.take_restated();
        // A px translate in its place leaves none again, and a node mounted after
        // reads the basis that was set
        let patch = translate(Points(12.0));
        k.apply(2, 3, &[Op::SetStyle { id: 2, patch }]).unwrap();
        assert_eq!(scanned(&mut k, 1000.0), 0);
        assert!(k.restated_is_empty());
        let (id, node_type, children) = (2002, NodeType::View, (2..2003).collect());
        let mount = [
            Op::CreateView { id, node_type },
            vh(id),
            Op::SetChildren { id: 1, children },
        ];
        k.apply(3, 4, &mount).unwrap();
        assert_eq!(k.node(id).unwrap().style.translate.y, 500.0);
    }
}
