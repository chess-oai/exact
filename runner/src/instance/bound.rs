//! What a realized node's bindings last emitted.
use super::*;

impl NodeInst {
    /// Where binding `i` of `row` keeps its last value in `last`: past the
    /// bindings before it that can change. A plan's bindings are mostly
    /// constant (euxy's first screen: 3,652 of 3,974), and those are kept once
    /// for the plan's life in [`SiteIndex::constants`], not per instance.
    #[inline]
    pub(super) fn slot(sites: &SiteIndex, node: NodesId, i: usize) -> usize {
        sites.data.node_binding(node, i).slot as usize
    }

    #[inline]
    pub(super) fn constant(sites: &SiteIndex, node: NodesId, i: usize) -> bool {
        sites.data.node_binding(node, i).slot == u32::MAX
    }

    /// Record what a nonconstant binding last emitted.
    pub(super) fn set_emitted(&mut self, slot: usize, value: Option<Value>) {
        Rc::make_mut(self.last.as_mut().expect("binding slots"))[slot] = value;
    }

    /// The value binding `i` last emitted.
    pub(super) fn emitted(&self, plan: &Plan, sites: &SiteIndex, i: usize) -> Option<Value> {
        if Self::constant(sites, self.node, i) {
            let row = plan.node(self.node);
            let b = row.bindings.start + i as u32;
            return sites.constants.borrow().get(&b).cloned();
        }
        self.last.as_ref().expect("binding slots")[Self::slot(sites, self.node, i)].clone()
    }

    /// The value a style binding last emitted.
    pub(super) fn bound_style(
        &self,
        plan: &Plan,
        sites: &SiteIndex,
        style: exact_kernel::StyleId,
    ) -> Option<Value> {
        self.bound(plan, sites, BindingKind::Style, style as u16)
    }

    /// [`Self::bound_style`], or over it what the `@media` rows that matched
    /// when the node was last styled gave (`emit_media`): the row the node's
    /// style holds before its kernel node can say.
    pub(super) fn styled(
        &self,
        plan: &Plan,
        sites: &SiteIndex,
        style: exact_kernel::StyleId,
    ) -> Option<Value> {
        let matched = self
            .rare
            .as_ref()
            .map_or(&[][..], |r| r.media_mask.as_slice());
        let rules = plan.media_for(self.node).iter().zip(matched);
        let constants = sites.constants.borrow();
        let media = (rules.filter(|(_, on)| **on))
            .flat_map(|(m, _)| m.bindings.iter())
            .filter(|b| {
                let row = plan.binding(*b);
                row.kind == BindingKind::Style && row.id == style as u16
            })
            .filter_map(|b| constants.get(&b.0).cloned())
            .last();
        media.or_else(|| self.bound_style(plan, sites, style))
    }

    /// The value a prop binding last emitted.
    pub(super) fn bound_prop(
        &self,
        plan: &Plan,
        sites: &SiteIndex,
        prop: exact_kernel::PropId,
    ) -> Option<Value> {
        self.bound(plan, sites, BindingKind::Prop, prop as u16)
    }

    /// Whether binding `b` is currently trapped on this node.
    pub(super) fn is_trapped(&self, b: exact_plan::BindingsId) -> bool {
        self.rare.as_ref().is_some_and(|r| r.trapped.contains(&b.0))
    }

    fn bound(&self, plan: &Plan, sites: &SiteIndex, kind: BindingKind, id: u16) -> Option<Value> {
        let bindings = plan.node(self.node).bindings;
        let mut fallback = None;
        for i in (0..bindings.len as usize).rev() {
            let b = plan.binding(exact_plan::BindingsId(bindings.start + i as u32));
            if b.kind != kind || b.id != id {
                continue;
            }
            let Some(v) = self.emitted(plan, sites, i) else {
                continue;
            };
            if !matches!(v, Value::Option(None)) {
                return Some(v);
            }
            if fallback.is_none() {
                fallback = Some(v);
            }
        }
        fallback
    }

    /// Key for caching all-constant style patches on a fresh unthemed mount.
    pub(super) fn static_style_key(
        &self,
        plan: &Plan,
        sites: &SiteIndex,
        row: &exact_plan::NodesRow,
    ) -> Option<Vec<(u16, exact_plan::Code, bool)>> {
        let len = row.bindings.len as usize;
        let mut key = Vec::new();
        for i in 0..len {
            let b = exact_plan::BindingsId(row.bindings.start + i as u32);
            let binding = plan.binding(b);
            if binding.kind != BindingKind::Style {
                continue;
            }
            if sites.data.node_binding(self.node, i).slot != u32::MAX {
                return None;
            }
            if matches!(
                exact_kernel::StyleId::from_bit(binding.id as u32),
                Some(
                    exact_kernel::StyleId::Animation
                        | exact_kernel::StyleId::ExitAnimation
                        | exact_kernel::StyleId::ViewTransitionNew
                        | exact_kernel::StyleId::ViewTransitionOld
                )
            ) {
                return None;
            }
            key.push((binding.id, binding.expr, binding.written));
        }
        (!key.is_empty()).then_some(key)
    }

    /// Reuse a cached static `StyleProps` patch for this node's constant style
    /// bindings, recording identical evaluation counters and constant values.
    pub(super) fn try_cached_static_styles(
        &self,
        u: &mut Update<'_>,
        row: &exact_plan::NodesRow,
        key: &[(u16, exact_plan::Code, bool)],
        patch: &mut Option<Box<StyleProps>>,
    ) -> bool {
        let cached = u.sites.static_styles.borrow().get(key).cloned();
        let Some((values, styles)) = cached else {
            return false;
        };
        let mut constants = u.sites.constants.borrow_mut();
        let mut vals = values.into_iter();
        for i in 0..row.bindings.len {
            let b_id = row.bindings.start + i;
            if u.env.plan.binding(exact_plan::BindingsId(b_id)).kind != BindingKind::Style {
                continue;
            }
            let Some(val) = vals.next() else {
                break;
            };
            if let std::collections::btree_map::Entry::Vacant(e) = constants.entry(b_id) {
                u.work.bindings_evaluated += 1;
                u.ids.evaluated(self.node, false);
                e.insert(val);
            }
        }
        *patch = Some(styles);
        true
    }

    /// Store a cleanly computed static `StyleProps` patch for reuse by sibling nodes.
    pub(super) fn cache_static_styles(
        &self,
        u: &Update<'_>,
        row: &exact_plan::NodesRow,
        key: Vec<(u16, exact_plan::Code, bool)>,
        patch: &StyleProps,
    ) {
        let constants = u.sites.constants.borrow();
        let mut values = Vec::with_capacity(key.len());
        for i in 0..row.bindings.len {
            let b_id = row.bindings.start + i;
            if u.env.plan.binding(exact_plan::BindingsId(b_id)).kind != BindingKind::Style {
                continue;
            }
            let Some(val) = constants.get(&b_id) else {
                return;
            };
            values.push(val.clone());
        }
        u.sites
            .static_styles
            .borrow_mut()
            .insert(key, (values, Box::new(patch.clone())));
    }

    /// Emit one evaluated prop binding onto `u.ops` or `u.notes`.
    pub(super) fn apply_prop_binding(
        &mut self,
        u: &mut Update<'_>,
        i: usize,
        node_type: exact_kernel::NodeType,
        binding: &exact_plan::BindingsRow,
        value: &Value,
    ) -> Result<(), InstanceError> {
        let plan = u.env.plan;
        match bridge::prop_value(node_type, binding.id, value) {
            Ok((prop, pv)) => {
                let id = self.view;
                let pv = bridge::icon_source(plan, prop, pv);
                let value = match prop {
                    exact_kernel::PropId::AtomFaces => self.faces(u, i, pv),
                    exact_kernel::PropId::DecorationStyles => {
                        Some(self.decoration_styles(u, i, pv))
                    }
                    _ => Some(pv),
                };
                if let Some(value) = value {
                    u.ops.push(Op::SetProp { value, id, prop });
                }
            }
            Err(
                e @ (bridge::BridgeError::PropKind { prop, .. } | bridge::BridgeError::Unset(prop)),
            ) => {
                let id = self.view;
                if prop == exact_kernel::PropId::AtomFaces {
                    self.unthemed_faces(u, i);
                }
                u.ops.push(Op::ClearProp { id, prop });
                if matches!(e, bridge::BridgeError::PropKind { .. }) {
                    u.notes.push(invalid(id, prop.name(), value));
                }
            }
            Err(e) => return Err(InstanceError::Bridge(e)),
        }
        Ok(())
    }

    /// Emit one evaluated style binding (`i`) onto `patch` or `u.ops`.
    pub(super) fn apply_style_binding(
        &mut self,
        u: &mut Update<'_>,
        i: usize,
        binding: &exact_plan::BindingsRow,
        value: &Value,
        themed_plan: bool,
        patch: &mut Option<Box<StyleProps>>,
    ) -> Result<(), InstanceError> {
        let plan = u.env.plan;
        // A missing class row removes its declaration. An authored CSS clear
        // keeps declaration intent while inheriting or using the initial value.
        if matches!(value, Value::Option(None)) || bridge::unsets(binding.id, value) {
            let style =
                exact_kernel::StyleId::from_bit(binding.id as u32).expect("known to the bridge");
            let mut mask = exact_kernel::StyleMask::default();
            mask.set(style);
            // A bound `normal` is `color-scheme` left off (LLP 1034 §8), not
            // an `inherit`: unwritten, so a readout a bar hosts still takes
            // the bar's scheme (LLP 1141.004 D3).
            let left_off = match value {
                Value::Option(None) => true,
                _ => {
                    style == exact_kernel::StyleId::ColorScheme
                        && value
                            .as_str()
                            .is_some_and(|text| text.trim().eq_ignore_ascii_case("normal"))
                }
            };
            u.ops.push(Op::ClearStyle {
                id: self.view,
                mask,
                written: binding.written && !left_off,
            });
            self.unthemed(u, i, style);
            return Ok(());
        }
        let p = patch.get_or_insert_with(|| u.patch_pool.pop().unwrap_or_default());
        let (family_value, family_id) =
            bridge::family_binding(plan, u.fonts.as_deref(), binding, value);
        // A row a runtime family or a refusal sets reads no token:
        // the index forgets what it read before.
        let row = exact_kernel::StyleId::from_bit(binding.id as u32);
        let styled = if let Some(id) = family_id {
            if let (true, Some(row)) = (themed_plan, row) {
                self.unthemed(u, i, row);
            }
            bridge::set_runtime_font_style(
                p,
                binding,
                id,
                plan.stacks.len() + u.fonts.as_ref().unwrap().borrow().names().len(),
            )
        } else if let Err(e) = bridge::inherited_varying(
            binding,
            family_value,
            |name| u.sites.varying_type(name),
            || u.sites.has_children(self.node),
        ) {
            if let (true, Some(row)) = (themed_plan, row) {
                self.unthemed(u, i, row);
            }
            Err(e)
        } else {
            exact_kernel::style::theme::take_named();
            let styled = bridge::set_binding_style(p, binding, family_value, plan);
            if themed_plan {
                self.index(u, i, binding, family_value, styled.is_ok());
            }
            styled
        };
        match styled {
            // Unlinked, the plan names no rule: it was refused at boot (LLP 1047.001 D5).
            Ok(exact_kernel::StyleId::Animation) => {
                if let Some(resolve) = u.sites.resolve_keyframes {
                    u.notes
                        .extend(resolve(&u.sites.keyframes, &mut p.animation));
                }
            }
            // An exit names keyframes as `animation` does (LLP 1063).
            Ok(exact_kernel::StyleId::ExitAnimation) => {
                if let Some(resolve) = u.sites.resolve_keyframes {
                    u.notes
                        .extend(resolve(&u.sites.keyframes, &mut p.rare.exit_animation));
                }
            }
            // So do a route's entrance and exit (LLP 1013.001 D1).
            Ok(
                row @ (exact_kernel::StyleId::ViewTransitionNew
                | exact_kernel::StyleId::ViewTransitionOld),
            ) => {
                if let Some(resolve) = u.sites.resolve_keyframes {
                    let list = match row {
                        exact_kernel::StyleId::ViewTransitionNew => &mut p.rare.view_transition_new,
                        _ => &mut p.rare.view_transition_old,
                    };
                    u.notes.extend(resolve(&u.sites.keyframes, list));
                }
            }
            Ok(_) => {}
            Err(e @ (bridge::BridgeError::Style(_) | bridge::BridgeError::StyleKind { .. })) => {
                let style = exact_kernel::StyleId::from_bit(binding.id as u32)
                    .expect("known to the bridge");
                let mut mask = exact_kernel::StyleMask::default();
                mask.set(style);
                u.ops.push(Op::ClearStyle {
                    id: self.view,
                    mask,
                    written: binding.written,
                });
                let name = style.name().replace('_', "-");
                let line = super::invalid(self.view, &name, value);
                // A refusal that says why names it before the line.
                let why = match e {
                    bridge::BridgeError::Style(exact_kernel::StyleValueError::BadAnchorInset {
                        ..
                    }) => Some(exact_kernel::position_try::anchor::BOUND_ANCHOR),
                    bridge::BridgeError::Style(
                        exact_kernel::StyleValueError::PlatformColorMix { .. },
                    ) => Some(exact_kernel::style::color_mix::PLATFORM_OPERAND),
                    _ => None,
                };
                u.notes.push(match why {
                    Some(why) => format!("{why}: {line}"),
                    None => line,
                });
            }
            Err(e) => return Err(InstanceError::Bridge(e)),
        }
        Ok(())
    }

    /// Resolve every dirty layered style row on `row`: the latest non-`none`
    /// (or trapped) binding wins, keeping its own `written` provenance.
    pub(super) fn emit_layered_styles(
        &mut self,
        u: &mut Update<'_>,
        row: &exact_plan::NodesRow,
        mut dirty: exact_kernel::StyleMask,
        changed: &[usize],
        themed_plan: bool,
        patch: &mut Option<Box<StyleProps>>,
    ) -> Result<(), InstanceError> {
        let plan = u.env.plan;
        for b in row.bindings.iter() {
            let b = plan.binding(b);
            if b.kind != BindingKind::Style {
                continue;
            }
            let Some(style) = exact_kernel::StyleId::from_bit(b.id as u32) else {
                continue;
            };
            if !dirty.has(style) {
                continue;
            }
            dirty.clear(style);
            let mut winner: Option<(usize, exact_plan::BindingsRow, Option<Value>)> = None;
            let mut affected = false;
            let mut first_idx = 0usize;
            for i in (0..row.bindings.len as usize).rev() {
                let bid = exact_plan::BindingsId(row.bindings.start + i as u32);
                let binding = plan.binding(bid);
                if binding.kind != BindingKind::Style || binding.id != style as u16 {
                    continue;
                }
                first_idx = i;
                if winner.is_some() {
                    continue;
                }
                if changed.contains(&i) {
                    affected = true;
                }
                if self.is_trapped(bid) {
                    winner = Some((i, binding, None));
                } else if let Some(val) = self.emitted(plan, u.sites, i) {
                    if !matches!(val, Value::Option(None)) {
                        winner = Some((i, binding, Some(val)));
                    }
                }
            }
            if !affected {
                continue;
            }
            let win_idx = winner.as_ref().map(|(i, ..)| *i);
            for (j, bid) in row.bindings.iter().enumerate() {
                let binding = plan.binding(bid);
                if binding.kind == BindingKind::Style
                    && binding.id == style as u16
                    && Some(j) != win_idx
                {
                    self.themed.set(j, false, false);
                }
            }
            match winner {
                Some((i, binding, Some(val))) => {
                    self.apply_style_binding(u, i, &binding, &val, themed_plan, patch)?;
                }
                Some((i, binding, None)) => {
                    self.unset_trapped(u, i, &binding);
                }
                None => {
                    let mut mask = exact_kernel::StyleMask::default();
                    mask.set(style);
                    u.ops.push(Op::ClearStyle {
                        id: self.view,
                        mask,
                        written: false,
                    });
                    self.unthemed(u, first_idx, style);
                }
            }
        }
        Ok(())
    }
}

impl NodeInst {
    /// The order `emit_bindings` visits node `node`'s bindings in: a `mode`
    /// binding first, then every other one, or only the dynamic ones when
    /// nothing forces the constants again (`redo`).
    pub(super) fn binding_order<'s>(
        sites: &'s SiteIndex,
        node: NodesId,
        row: &exact_plan::NodesRow,
        mode: Option<usize>,
        redo: bool,
    ) -> impl Iterator<Item = usize> + 's {
        let dyn_only = !redo && mode.is_none();
        let dynamic: &'s [u32] = if dyn_only {
            &sites.data.dynamic_bindings[sites.data.node_dynamic[node.0 as usize].clone()]
        } else {
            &[]
        };
        let all = if dyn_only {
            0..0
        } else {
            0..row.bindings.len as usize
        };
        mode.into_iter()
            .chain(dynamic.iter().map(|i| *i as usize))
            .chain(all.filter(move |i| Some(*i) != mode))
    }

    /// A dynamic binding's value on this pass: the value an earlier binding
    /// of the node with the same bytecode evaluated to (`dup_last`), or its
    /// own evaluation, kept in `dup_last` when a later binding reuses it.
    pub(super) fn eval_shared(
        &mut self,
        u: &mut Update<'_>,
        b: exact_plan::BindingsId,
        i: usize,
        meta: super::index::NodeBindingMeta,
        frames: &[Frame],
        dup_last: &mut Option<(u32, Value)>,
    ) -> Result<Evaluated, InstanceError> {
        let cached = dup_last
            .as_ref()
            .filter(|(k, _)| meta.dup_of != u32::MAX && *k == meta.dup_of)
            .map(|(_, v)| v.clone());
        if let Some(value) = cached {
            if let Some(rare) = self.rare.as_mut() {
                rare.trapped.retain(|t| *t != b.0);
            }
            return Ok(Evaluated::Value(value));
        }
        u.work.bindings_evaluated += 1;
        let res = self.eval_row(u, b, frames)?;
        if meta.dup_source {
            if let Evaluated::Value(val) = &res {
                *dup_last = Some((i as u32, val.clone()));
            }
        }
        Ok(res)
    }
}

impl NodeInst {
    /// True when nothing forces the row again (`redo`), a `TranslatePercent`
    /// or `TranslateZ` row shares its bytecode with this node's `Translate`
    /// row (`dup_translate`), `Translate` already set
    /// its patch on this pass, and both the prior and new raw strings are 2D
    /// pixel translates, so percent and z stay `(0, 0)` / `0` with their mask
    /// bits already set and no theme tokens to unregister.
    pub(super) fn skip_zero_translate(
        &self,
        redo: bool,
        meta: super::index::NodeBindingMeta,
        patch: Option<&StyleProps>,
        value: &Value,
        slot: Option<usize>,
    ) -> bool {
        let skip = !redo
            && meta.dup_translate
            && patch.is_some_and(|p| p.mask.has(exact_kernel::StyleId::Translate))
            && value.as_str().is_some_and(is_plain_2d_translate)
            && slot.is_some_and(|s| {
                self.last.as_ref().expect("binding slots")[s]
                    .as_ref()
                    .and_then(Value::as_str)
                    .is_some_and(is_plain_2d_translate)
            });
        #[cfg(test)]
        if skip {
            tests::SKIPPED.with(|n| n.set(n.get() + 1));
        }
        skip
    }
}

/// True when `s` is one or two lengths the kernel parses as pixels alone: no
/// percentage, no math function, no z. The kernel's own parser decides, so a
/// spelling it refuses (`1.px`, a keyword, a token or metric name) is never
/// taken for one.
pub(super) fn is_plain_2d_translate(s: &str) -> bool {
    !s.contains('(')
        && (1..=2).contains(&s.split_ascii_whitespace().count())
        && exact_kernel::style::space::translation(s, false).is_ok_and(|t| {
            t.percent == exact_kernel::style::Vec2::default()
                && t.axes.iter().all(|a| !a.is_relative())
        })
}

/// The string node `n`'s `prop` is bound to, when that binding is a literal.
pub(super) fn literal_str(plan: &Plan, n: NodesId, prop: exact_kernel::PropId) -> Option<&str> {
    plan.node(n).bindings.iter().find_map(|b| {
        let b = plan.binding(b);
        if b.kind != BindingKind::Prop || b.id != prop as u16 {
            return None;
        }
        crate::uses::constant_str(plan, plan.code(b.expr))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    std::thread_local! {
        /// The rows `skip_zero_translate` left alone on this thread.
        pub(super) static SKIPPED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn plain_2d_translate_classifier_rejects_empty_percent_calc_and_3d() {
        assert!(is_plain_2d_translate("10px"));
        assert!(is_plain_2d_translate("10px 20px"));
        assert!(is_plain_2d_translate("  -12.5px\t4.0px "));
        assert!(is_plain_2d_translate("0"));
        assert!(is_plain_2d_translate("0 0"));
        assert!(is_plain_2d_translate("10px 0"));
        assert!(!is_plain_2d_translate(""));
        assert!(!is_plain_2d_translate("   "));
        assert!(!is_plain_2d_translate("10px 20px 30px"));
        assert!(!is_plain_2d_translate("50% 0px"));
        assert!(!is_plain_2d_translate("1rem 0px"));
        assert!(!is_plain_2d_translate("calc(10px + 2px) 0px"));
        assert!(!is_plain_2d_translate("calc(1rem - 4px) 0px"));
        assert!(!is_plain_2d_translate("unset"));
        assert!(!is_plain_2d_translate("none"));
        assert!(!is_plain_2d_translate("bad-value"));
        assert!(!is_plain_2d_translate("shift"));
        assert!(!is_plain_2d_translate("-exact-grouped-section-width"));
        assert!(!is_plain_2d_translate("10 20"));
        assert!(!is_plain_2d_translate("1.px"));
        assert!(!is_plain_2d_translate("1e-50"));
    }

    #[test]
    fn dynamic_translate_deduplicates_skips_zero_percent_z_and_recycles_patch() {
        use crate::{DataError, DataSource, Event, Runner};
        use exact_kernel::style::Vec2;
        use exact_kernel::Kernel;

        struct NoData;
        impl DataSource for NoData {
            fn query(&mut self, s: &str, _: &[Value]) -> Result<Value, DataError> {
                Err(DataError::UnknownSource(s.into()))
            }
        }

        let make_src = |init_step: i32| {
            format!(
                r#"
component App
  state step = {init_step}
  derive tx = step == 0 ? "10px 20px" : step == 1 ? "30px 40px" : step == 2 ? "50% 0px" : step == 3 ? "5px 6px" : step == 4 ? "bad-value" : step == 5 ? "12px 14px" : step == 6 ? "unset" : step == 7 ? "18px 22px" : step == 8 ? "1.px" : "20px 24px"

  action next
    step = step + 1

  view
    column
      view testId="box" translate=tx
      button testId="go" press=next
        text "go"
"#
            )
        };
        let boot_at = |step: i32| {
            let plan = contract::compile(&make_src(step)).unwrap();
            Runner::boot(
                plan,
                NoData,
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap()
        };
        let box_style = |r: &Runner<NoData>| {
            let k = r.kernel().find_first_by_test_id("box").unwrap();
            let id = r.kernel().node_by_key(k).unwrap().id;
            r.kernel().node(id).unwrap().style.clone()
        };
        let mut r = boot_at(0);
        let go_id = {
            let k = r.kernel().find_first_by_test_id("go").unwrap();
            r.kernel().node_by_key(k).unwrap().id
        };
        let press = |r: &mut Runner<NoData>| {
            r.dispatch(go_id, Event::Press).unwrap();
            r.last_instance_work()
        };
        // Percent and z rows the shortcut left alone since the last call.
        let skipped = || SKIPPED.with(|n| n.replace(0));
        skipped();

        // 0 -> 1: px -> px: 1 evaluation (Translate/TranslatePercent/TranslateZ deduped),
        // TranslatePercent/TranslateZ skipped, scalar patch box recycled into patch_pool.
        let work = press(&mut r);
        assert_eq!(work.bindings_evaluated, 1);
        assert_eq!(box_style(&r), box_style(&boot_at(1)));
        assert_eq!(box_style(&r).translate, Vec2 { x: 30.0, y: 40.0 });
        assert_eq!(skipped(), 2);
        assert!(!r.patch_pool.is_empty());

        // Pin that the next update reuses the recycled patch box from `patch_pool`
        // rather than growing the pool with a second allocation.
        let pool_ptr = &*r.patch_pool[0] as *const StyleProps;
        let pool_len_before = r.patch_pool.len();

        // 1 -> 2: px -> 50% 0px: translate_percent updates to 50 and matches fresh mount.
        let work = press(&mut r);
        assert_eq!(work.bindings_evaluated, 1);
        assert_eq!(box_style(&r), box_style(&boot_at(2)));
        assert_eq!(box_style(&r).translate_percent, Vec2 { x: 50.0, y: 0.0 });
        assert_eq!(skipped(), 0);
        assert_eq!(r.patch_pool.len(), pool_len_before);
        assert_eq!(&*r.patch_pool[0] as *const StyleProps, pool_ptr);

        // 2 -> 3: 50% 0px -> 5px 6px: translate_percent resets to 0.
        let work = press(&mut r);
        assert_eq!(work.bindings_evaluated, 1);
        assert_eq!(box_style(&r), box_style(&boot_at(3)));

        // 3 -> 4: style refusal clears rows; 4 -> 5: recovery matches fresh mount (including mask).
        let _ = press(&mut r);
        assert!(!box_style(&r).mask.has(exact_kernel::StyleId::Translate));
        let work = press(&mut r);
        assert_eq!(work.bindings_evaluated, 1);
        assert_eq!(box_style(&r), box_style(&boot_at(5)));

        // 5 -> 6: `unset` clears Translate/TranslatePercent/TranslateZ mask bits;
        // 6 -> 7: plain px recovery restores all three mask bits to match a fresh mount.
        let _ = press(&mut r);
        assert_eq!(box_style(&r), box_style(&boot_at(6)));
        let work = press(&mut r);
        assert_eq!(work.bindings_evaluated, 1);
        assert_eq!(box_style(&r), box_style(&boot_at(7)));
        assert_eq!(skipped(), 0, "`unset` is not a pixel translate");

        // 7 -> 8: `1.px`, which the kernel refuses, clears the rows; 8 -> 9:
        // the percent and z rows are set again, as a fresh mount sets them.
        let _ = press(&mut r);
        assert!(!box_style(&r)
            .mask
            .has(exact_kernel::StyleId::TranslatePercent));
        let _ = press(&mut r);
        assert_eq!(box_style(&r), box_style(&boot_at(9)));
        assert_eq!(skipped(), 0);
    }

    #[test]
    fn overlapping_node_binding_ranges_do_not_collide_in_site_index() {
        use exact_plan::{
            asm::Asm, builder::PlanBuilder, BindingKind, BindingsRange, BindingsRow, Opcode,
            TypeKind,
        };

        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let ty = b.primitive(TypeKind::Number);
        let init = b.constant(&Value::Number(0.5));
        let slot = b.slot("x", ty, init);
        let mut asm = Asm::new();
        asm.load_slot(slot).op(Opcode::Return, &[]);
        let expr = b.code(asm);
        let rows = [
            BindingsRow {
                kind: BindingKind::Style,
                id: exact_kernel::StyleId::Opacity as u16,
                expr,
                written: true,
            },
            BindingsRow {
                kind: BindingKind::Style,
                id: exact_kernel::StyleId::ZIndex as u16,
                expr,
                written: true,
            },
        ];
        let n0 = b.node(
            exact_kernel::NodeType::View as u8,
            None,
            None,
            0,
            &rows,
            &[],
            None,
        );
        let n1 = b.node(
            exact_kernel::NodeType::View as u8,
            None,
            None,
            1,
            &[],
            &[],
            None,
        );
        let mut plan = b.finish().unwrap();
        // Give n1 a binding range that overlaps n0's second binding (1..2).
        plan.nodes.to_mut()[n1.0 as usize].bindings = BindingsRange { start: 1, len: 1 };

        let index = SiteIndex::new(&plan);
        assert_eq!(index.data.node_binding(n0, 0).slot, 0);
        assert_eq!(index.data.node_binding(n0, 1).slot, 1);
        assert_eq!(index.data.node_binding(n0, 1).dup_of, 0);
        assert_eq!(index.data.node_binding(n1, 0).slot, 0);
        assert_eq!(index.data.node_binding(n1, 0).dup_of, u32::MAX);
    }

    #[test]
    fn static_style_cache_preserves_prop_and_style_constants_across_differing_binding_offsets() {
        use exact_kernel::{Kernel, PropId, StyleId, Visibility};
        use exact_plan::{BindingKind, BindingsId};

        let plan = contract::compile(
            r#"
component App
  view
    column
      view visibility="hidden"
      text "Card" visibility="hidden"
"#,
        )
        .unwrap();
        // Verify the fixture hits differing local binding offsets for the same style key:
        // child 0 puts `visibility` at index 0; child 1 puts `PropId::Text` at 0 and `visibility` at 1.
        let bindings_of = |row: exact_plan::NodesRow| {
            (0..row.bindings.len)
                .map(|i| plan.binding(BindingsId(row.bindings.start + i)))
                .collect::<Vec<_>>()
        };
        assert!(plan.nodes.iter().any(|n| {
            let b = bindings_of(n);
            b.len() == 1 && b[0].kind == BindingKind::Style && b[0].id == StyleId::Visibility as u16
        }));
        assert!(plan.nodes.iter().any(|n| {
            let b = bindings_of(n);
            b.len() == 2
                && b[0].kind == BindingKind::Prop
                && b[0].id == PropId::Text as u16
                && b[1].kind == BindingKind::Style
                && b[1].id == StyleId::Visibility as u16
        }));

        let strings = crate::vm::intern(&plan);
        let sites = SiteIndex::new(&plan);
        let mut ids = Ids::default();
        let env = Env {
            plan: &plan,
            strings: &strings,
            slots: &[],
            router: None,
            traversal: None,
            lists: Some(&LISTS),
            format: None,
            #[cfg(not(target_arch = "wasm32"))]
            fold_accents: None,
            geometry: None,
            derives: &[],
            child_derives: None,
            resources: (&[]).into(),
            params: &[],
            frames: &[],
            now_ms: 0.0,
            pending_resources: (&[]).into(),
            current_resources: (&[]).into(),
            failed_resources: (&[]).into(),
            failed_why: (&[]).into(),
            pending_mutations: &[],
            failed_mutations: &[],
            store_dependent_derives: &[],
            store_dependent_resources: (&[]).into(),
        };
        let mut u = Update::new(env, &sites, &mut ids);
        let tree = Tree::create(&mut u).unwrap();
        let mut kernel = Kernel::with_monospace();
        kernel.apply(0, 1, &u.ops).unwrap();

        let Child::Node(root) = &tree.children[0] else {
            panic!("expected root node");
        };
        let Child::Node(view) = &root.children[0] else {
            panic!("expected view child");
        };
        let Child::Node(text) = &root.children[1] else {
            panic!("expected text child");
        };
        assert_eq!(
            view.bound_style(&plan, &sites, StyleId::Visibility),
            Some(Value::str("hidden"))
        );
        assert_eq!(
            text.bound_prop(&plan, &sites, PropId::Text),
            Some(Value::str("Card"))
        );
        assert_eq!(
            text.bound_style(&plan, &sites, StyleId::Visibility),
            Some(Value::str("hidden"))
        );
        let k_text = kernel.node(text.view).expect("mounted text node");
        assert_eq!(k_text.props.str(PropId::Text), Some("Card"));
        assert_eq!(k_text.style.visibility, Visibility::Hidden);
    }
}
