//! A node's style, shared with every node that holds an equal one, and the
//! sets the arena keeps of what styles hold.
use super::*;

use crate::StyleId;

/// Paint, transform, inset and size rows with plain values: they change no
/// inheritance, reader or wide colour, so writing one changes none of the
/// indexes other than the transform indexes. The caller lays out again.
fn in_place_rows() -> crate::StyleMask {
    [
        StyleId::Left,
        StyleId::Top,
        StyleId::Right,
        StyleId::Bottom,
        StyleId::Width,
        StyleId::Height,
        StyleId::Translate,
        StyleId::TranslatePercent,
        StyleId::TranslateZ,
        StyleId::Opacity,
        StyleId::Rotate,
        StyleId::RotateAxis,
        StyleId::Scale,
    ]
    .into_iter()
    .fold(crate::StyleMask::EMPTY, |m, id| {
        m.union(crate::StyleMask::of(id))
    })
}

/// Whether a node's style scales or applies a box `transform` list, so
/// scroller overflow walks below it (`Kernel::has_scroll_transform_descendant`).
fn tracks_transform(node_type: NodeType, style: &StyleProps) -> bool {
    style.scale.x != 1.
        || style.scale.y != 1.
        || (!node_type.is_svg_element() && !style.transform.0.is_empty())
}

/// Whether every inset or size row `patch` writes stays a plain point or
/// percentage value; any other form interns because some read the environment,
/// which `readers` indexes.
fn plain_dimensions(held: &StyleProps, patch: &StyleProps) -> bool {
    use crate::style::Dimension::{Percent, Points};
    [
        (StyleId::Left, &held.left, &patch.left),
        (StyleId::Top, &held.top, &patch.top),
        (StyleId::Right, &held.right, &patch.right),
        (StyleId::Bottom, &held.bottom, &patch.bottom),
        (StyleId::Width, &held.width, &patch.width),
        (StyleId::Height, &held.height, &patch.height),
    ]
    .into_iter()
    .all(|(id, a, b)| {
        !patch.mask.has(id) || matches!((a, b), (Points(_) | Percent(_), Points(_) | Percent(_)))
    })
}

fn track_translation_and_rotation(slots: &mut SlotSet, slot: u32, style: &StyleProps) {
    if style.translate != crate::style::Vec2::default()
        || style.translate_percent != crate::style::Vec2::default()
        || style.rotate != 0.
        || style.translate_z != 0.
    {
        slots.insert(slot);
    } else {
        slots.remove(slot);
    }
}

impl NodeArena {
    /// A test's write in place, copied first when shared. Production writes
    /// go through [`set_style`](Self::set_style), which keeps an unset row
    /// at its initial value, as sharing assumes.
    #[cfg(test)]
    pub(crate) fn style_mut(&mut self, slot: u32) -> &mut StyleProps {
        Rc::make_mut(&mut self.styles[slot as usize])
    }

    /// Replace the slot's style, sharing an equal one's allocation.
    pub(crate) fn set_style(&mut self, slot: u32, style: StyleProps) {
        self.shared.unshared.remove(slot);
        let style = self.shared.intern(style);
        self.set_shared_style(slot, style);
    }

    /// Current layout viewport basis for retained `Translate` and `PressTranslate` rows.
    pub(crate) fn translate_viewport_basis(&self) -> (f32, f32) {
        self.translate_viewport
            .unwrap_or((self.env.viewport_width, self.env.viewport_height))
    }

    /// Store or clear the early viewport basis for retained translate rows.
    pub(crate) fn set_translate_viewport(&mut self, basis: Option<(f32, f32)>) {
        self.translate_viewport =
            basis.filter(|&(w, h)| self.env.viewport_width != w || self.env.viewport_height != h);
    }

    /// Environment used to resolve retained `Translate` and `PressTranslate` rows.
    pub(crate) fn translate_env(&self) -> std::borrow::Cow<'_, crate::Env> {
        Self::env_with_translate_basis(&self.env, self.translate_viewport)
    }

    pub(crate) fn env_with_translate_basis<'a>(
        env: &'a crate::Env,
        basis: Option<(f32, f32)>,
    ) -> std::borrow::Cow<'a, crate::Env> {
        match basis {
            Some((w, h)) if env.viewport_width != w || env.viewport_height != h => {
                std::borrow::Cow::Owned(crate::Env {
                    viewport_width: w,
                    viewport_height: h,
                    ..env.clone()
                })
            }
            _ => std::borrow::Cow::Borrowed(env),
        }
    }

    /// Update only resolved `Translate` / `PressTranslate` pixel values on a slot
    /// that already carries their mask bits and `LengthSpec::Translate` entries.
    pub(crate) fn set_resolved_translate(&mut self, slot: u32, style: StyleProps) {
        debug_assert!(self.style(slot).mask == style.mask);
        debug_assert!(crate::txn::relative::retains_viewport_translate(
            &style.relative
        ));
        debug_assert!(self.relative.translates.contains(slot));
        self.shared.unshared.remove(slot);
        track_translation_and_rotation(&mut self.translated_or_rotated, slot, &style);
        self.styles[slot as usize] = self.shared.intern(style);
    }

    /// Patch a slot without copying a style another node already holds.
    pub(crate) fn patch_style(&mut self, slot: u32, patch: &StyleProps) {
        if patch.mask.is_empty() && patch.written.is_empty() {
            return;
        }
        // A patch that only changes the values of rows the style already sets
        // writes the style in place, copied once when another node holds it,
        // instead of interning a new one on every animation frame.
        let held = &self.styles[slot as usize];
        if !patch.mask.is_empty()
            && patch.mask.minus(in_place_rows()).is_empty()
            && patch.mask.minus(held.mask).is_empty()
            && patch.written.minus(patch.mask).is_empty()
            && patch.relative.is_empty()
            && held.relative.is_empty()
            && plain_dimensions(held, patch)
            // A box that ignores a region is measured again on any restyle
            // (`restyled_taker`), which only the general path does.
            && !self.ignoring.contains(slot)
        {
            let style = Rc::make_mut(&mut self.styles[slot as usize]);
            style.apply_patch(patch);
            if tracks_transform(self.node_types[slot as usize], style) {
                self.scaled.insert(slot);
            } else {
                self.scaled.remove(slot);
            }
            if style.translate_z != 0. {
                self.translated_z.insert(slot);
            } else {
                self.translated_z.remove(slot);
            }
            track_translation_and_rotation(&mut self.translated_or_rotated, slot, style);
            self.shared.unshared.insert(slot);
            return;
        }
        self.shared.unshared.remove(slot);
        let style = self.shared.patch(&self.styles[slot as usize], patch);
        self.set_shared_style(slot, style);
    }

    /// Clear rows without copying a style another node already holds.
    pub(crate) fn clear_style(&mut self, slot: u32, mask: crate::StyleMask, written: bool) {
        self.shared.unshared.remove(slot);
        let style = self
            .shared
            .clear(&self.styles[slot as usize], mask, written);
        self.set_shared_style(slot, style);
    }

    /// Whether a slot of `set` lies below `key`.
    pub(crate) fn holds_below(&self, set: &SlotSet, key: NodeKey) -> bool {
        !set.is_empty()
            && set.iter().any(|slot| {
                let mut parent = self.parent(slot);
                while let Some(at) = parent {
                    if self.key(at) == key {
                        return true;
                    }
                    parent = self.parent(at);
                }
                false
            })
    }

    fn set_shared_style(&mut self, slot: u32, style: Rc<StyleProps>) {
        if Rc::ptr_eq(&self.styles[slot as usize], &style) && !self.ignoring.contains(slot) {
            return;
        }
        let looks_relative = self.looks_have_relative(slot);
        self.relative.update(slot, &style.relative, looks_relative);
        track_translation_and_rotation(&mut self.translated_or_rotated, slot, &style);
        if tracks_transform(self.node_types[slot as usize], &style) {
            self.scaled.insert(slot);
        } else {
            self.scaled.remove(slot);
        }
        if style.translate_z != 0. {
            self.translated_z.insert(slot);
        } else {
            self.translated_z.remove(slot);
        }
        if style.transform.0.is_empty() || self.node_type(slot).is_svg_element() {
            self.transform_lists.remove(slot);
        } else {
            self.transform_lists.insert(slot);
        }
        if crate::fragment::is_multicol(&style) {
            self.frag.containers.insert(slot);
        } else {
            self.frag.containers.remove(slot);
        }
        let read = self.readers.observed.get(&slot).copied();
        let looks = self.looks.get(&slot).map_or(&[][..], |l| l);
        self.readers
            .update(slot, &self.styles[slot as usize], &style, looks);
        // Measure a reader again when it reads a new component, whose input may be stale
        let reads = self.readers.observed.get(&slot).copied();
        if reads.unwrap_or(0) & !read.unwrap_or(0) != 0 {
            self.observations.remeasure(slot);
        }
        if read.is_some() && reads.is_none() {
            self.observations.stopped_reading(slot);
        }
        // Measure the readers under a box that starts or stops scrolling on either axis
        // again, since that changes what its content observes, the keyboard included
        let scrolled = crate::kernel::area::scroll_axes(self, slot);
        // Keep the boxes that reserve, which the solve checks (`check_reservations`)
        match crate::kernel::block::reservation::reserves(&style) {
            true => self.reserving.insert(slot),
            false => self.reserving.remove(slot),
        };
        // And those whose style makes them a bar (LLP 1123 D12)
        match style.rare.safe_area_bar != 0 {
            true => self.observations.bars.styled.insert(slot),
            false => self.observations.bars.styled.remove(slot),
        };
        // And those that ignore, forgetting what one that stopped took
        if crate::kernel::ignore::ignores(&style) {
            self.ignoring.insert(slot);
            self.observations.restyled_taker(slot);
        } else if self.ignoring.remove(slot) {
            self.observations.forget_taken(slot);
        }
        // Measure the readers at and under a box whose margins changed again (D8): its own,
        // what its safe area adds, which it preserves, and which side leading maps to
        let old = &self.styles[slot as usize];
        let margins = crate::kernel::margins::ROWS
            .into_iter()
            .chain([crate::StyleId::Direction]);
        let restyled = margins.into_iter().any(|id| {
            old.mask.has(id) != style.mask.has(id)
                || style.mask.has(id) && old.get(id) != style.get(id)
        });
        self.styles[slot as usize] = style;
        if restyled || scrolled != crate::kernel::area::scroll_axes(self, slot) {
            self.observations.moved(slot);
        }
        self.refresh_style_sets(slot);
    }

    /// Distinct styles the arena holds for its nodes, beyond the initial one.
    pub fn shared_style_count(&self) -> usize {
        self.shared.len()
    }
}

impl NodeArena {
    /// Whether any state look on `slot` holds a relative length.
    pub(crate) fn looks_have_relative(&self, slot: u32) -> bool {
        self.looks(slot).iter().any(|(_, p)| !p.relative.is_empty())
    }

    /// Whether any live node's own style or state look holds a hairline row.
    pub(crate) fn has_hairlines(&self) -> bool {
        use crate::style::relative::Unit;
        self.relative.all.iter().any(|slot| {
            let has = |r: &crate::style::relative::Relative| {
                r.iter().any(|(_, unit, _)| unit == Unit::Hairline)
            };
            has(&self.style(slot).relative)
                || self.looks(slot).iter().any(|(_, p)| has(&p.relative))
        })
    }

    /// Replace `slot`'s looks after resolving their relative lengths in place.
    pub(crate) fn replace_resolved_looks(&mut self, slot: u32, looks: Vec<(u8, StyleProps)>) {
        debug_assert!(!looks.is_empty());
        self.looks.insert(slot, looks.into());
    }

    /// Mark the colours its styles hold: the shared table's, the ones written
    /// in place, and the control, document and state look styles.
    pub(crate) fn wide_colors(&mut self, m: &mut crate::style::wide::WideMark) {
        use crate::style::wide::Colors;
        self.shared.wide_colors(m);
        for slot in self.shared.unshared.iter() {
            self.styles[slot as usize].colors(m);
        }
        if let Some(control) = &self.control_styles {
            control.colors(m);
        }
        self.document_style.colors(m);
        for entries in self.looks.values() {
            for (_, patch) in entries.iter() {
                patch.colors(m);
            }
        }
    }

    /// The same, visiting every style (for a clone, once).
    pub(super) fn wide_colors_shared(&self, m: &mut crate::style::wide::WideMark) {
        use crate::style::wide::Colors;
        self.shared.visit(m);
        for slot in self.shared.unshared.iter() {
            self.styles[slot as usize].colors(m);
        }
        if let Some(control) = &self.control_styles {
            control.colors(m);
        }
        self.document_style.colors(m);
        for entries in self.looks.values() {
            for (_, patch) in entries.iter() {
                patch.colors(m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generated::{StyleId, StyleProps};
    use crate::style::Vec2;

    fn patch(f: impl FnOnce(&mut StyleProps), rows: &[StyleId]) -> StyleProps {
        let mut p = StyleProps::default();
        f(&mut p);
        for &id in rows {
            p.mask.set(id);
        }
        p
    }

    #[test]
    fn a_value_patch_writes_in_place_and_a_row_change_interns() {
        let mut arena = NodeArena::default();
        let a = arena.alloc(1, NodeType::View).unwrap();
        let b = arena.alloc(2, NodeType::View).unwrap();
        let moved = |x| patch(|p| p.translate = Vec2 { x, y: 0. }, &[StyleId::Translate]);
        arena.set_style(a, moved(1.));
        arena.set_style(b, moved(1.));
        assert!(Rc::ptr_eq(
            &arena.styles[a as usize],
            &arena.styles[b as usize]
        ));

        // The first write copies the style `b` shares; the next reuses the copy.
        arena.patch_style(a, &moved(10.));
        assert_eq!(arena.style(b).translate.x, 1.);
        let copy = Rc::as_ptr(&arena.styles[a as usize]);
        arena.patch_style(a, &moved(30.));
        assert_eq!(Rc::as_ptr(&arena.styles[a as usize]), copy);
        assert_eq!(arena.style(a).translate.x, 30.);
        assert!(arena.shared.unshared.contains(a));

        // A row the style does not set yet interns, and `scaled` follows either way.
        let scaled = |x| patch(|p| p.scale = Vec2 { x, y: x }, &[StyleId::Scale]);
        arena.patch_style(a, &scaled(2.));
        assert!(!arena.shared.unshared.contains(a));
        assert!(arena.scaled.contains(a));
        arena.patch_style(a, &scaled(1.));
        assert!(arena.shared.unshared.contains(a));
        assert!(!arena.scaled.contains(a));

        // `translated_z` follows both interned and in-place `TranslateZ` patches.
        let lifted = |z| patch(|p| p.translate_z = z, &[StyleId::TranslateZ]);
        arena.patch_style(a, &lifted(100.));
        assert!(!arena.shared.unshared.contains(a));
        assert!(arena.translated_z.contains(a));
        arena.patch_style(a, &lifted(0.));
        assert!(arena.shared.unshared.contains(a));
        assert!(!arena.translated_z.contains(a));
        arena.patch_style(a, &lifted(50.));
        assert!(arena.translated_z.contains(a));

        // An authored clear unsets the row, so it interns and the sets follow.
        let mut clear = StyleProps::default();
        clear.written.set(StyleId::Translate);
        arena.patch_style(a, &clear);
        assert!(!arena.shared.unshared.contains(a));
        assert!(!arena.style(a).mask.has(StyleId::Translate));

        arena.patch_style(a, &scaled(3.));
        assert!(arena.shared.unshared.contains(a));

        // A trim shares equal styles written in place again.
        let c = arena.alloc(3, NodeType::View).unwrap();
        let d = arena.alloc(4, NodeType::View).unwrap();
        for slot in [c, d] {
            arena.set_style(slot, moved(1.));
            arena.patch_style(slot, &moved(5.));
        }
        assert!(!Rc::ptr_eq(
            &arena.styles[c as usize],
            &arena.styles[d as usize]
        ));
        arena.trim();
        assert!(Rc::ptr_eq(
            &arena.styles[c as usize],
            &arena.styles[d as usize]
        ));
        assert_eq!(arena.style(c).translate.x, 5.);
        assert!(!arena.shared.unshared.contains(c) && !arena.shared.unshared.contains(d));
        arena.reset();
        assert!(!arena.shared.unshared.contains(a));
        assert!(arena.translated_z.is_empty());
    }

    #[test]
    fn plain_inset_and_size_patches_write_in_place_and_non_plain_ones_intern() {
        use crate::style::Dimension;
        let mut arena = NodeArena::default();
        let a = arena.alloc(1, NodeType::View).unwrap();
        let b = arena.alloc(2, NodeType::View).unwrap();
        let box_style = |l, w| {
            patch(
                |p| {
                    p.left = l;
                    p.width = w;
                },
                &[StyleId::Left, StyleId::Width],
            )
        };
        let initial = box_style(Dimension::Points(1.), Dimension::Percent(25.));
        arena.set_style(a, initial.clone());
        arena.set_style(b, initial);
        assert!(Rc::ptr_eq(
            &arena.styles[a as usize],
            &arena.styles[b as usize]
        ));

        // Plain point and percentage updates write in place after one copy.
        arena.patch_style(
            a,
            &box_style(Dimension::Points(12.), Dimension::Percent(50.)),
        );
        assert!(arena.shared.unshared.contains(a));
        assert_eq!(arena.style(a).left, Dimension::Points(12.));
        assert_eq!(arena.style(a).width, Dimension::Percent(50.));
        assert_eq!(arena.style(b).left, Dimension::Points(1.));
        let own = Rc::as_ptr(&arena.styles[a as usize]);
        arena.patch_style(
            a,
            &box_style(Dimension::Points(24.), Dimension::Points(120.)),
        );
        assert_eq!(Rc::as_ptr(&arena.styles[a as usize]), own);
        assert_eq!(arena.style(a).left, Dimension::Points(24.));
        assert_eq!(arena.style(a).width, Dimension::Points(120.));

        // Non-plain dimensions intern on either side so `readers` stays current.
        arena.patch_style(a, &patch(|p| p.left = Dimension::Auto, &[StyleId::Left]));
        assert!(!arena.shared.unshared.contains(a));
        assert_eq!(arena.style(a).left, Dimension::Auto);

        let mut local_left = StyleProps::default();
        local_left
            .set_dynamic(
                StyleId::Left,
                &crate::StyleValue::Text("var(--exact-safe-area-inset-left)".into()),
            )
            .unwrap();
        arena.patch_style(a, &local_left);
        assert!(!arena.shared.unshared.contains(a));
        assert!(arena.readers.observers.contains(a));
        arena.patch_style(
            a,
            &patch(|p| p.left = Dimension::Points(8.), &[StyleId::Left]),
        );
        assert!(!arena.shared.unshared.contains(a));
        assert!(!arena.readers.observers.contains(a));
        assert_eq!(arena.style(a).left, Dimension::Points(8.));

        // A box that ignores a region takes the general path, which measures it again.
        let mut ignores = box_style(Dimension::Points(1.), Dimension::Points(0.));
        ignores
            .set_dynamic(
                StyleId::SafeAreaIgnore,
                &crate::StyleValue::Text("container".into()),
            )
            .unwrap();
        arena.set_style(b, ignores);
        assert!(arena.ignoring.contains(b));
        arena.patch_style(b, &box_style(Dimension::Points(1.), Dimension::Percent(0.)));
        assert!(!arena.shared.unshared.contains(b));
        assert_eq!(arena.style(b).width, Dimension::Percent(0.));
    }

    #[test]
    fn scaled_set_tracks_box_transform_and_ignores_svg_transform() {
        let mut arena = NodeArena::default();
        let box_slot = arena.alloc(1, NodeType::View).unwrap();
        let svg_slot = arena.alloc(2, NodeType::SvgRect).unwrap();
        let skew = crate::svg::TransformList::parse("skewX(20deg)").unwrap();

        let with_tf = patch(|p| p.transform = skew.clone(), &[StyleId::Transform]);
        arena.set_style(box_slot, with_tf.clone());
        arena.set_style(svg_slot, with_tf);
        assert!(arena.scaled.contains(box_slot));
        assert!(!arena.scaled.contains(svg_slot));

        // Resetting `scale` in place to 1 must keep `box_slot` tracked while `transform` stays set.
        arena.patch_style(box_slot, &patch(|p| p.scale.x = 2., &[StyleId::Scale]));
        assert!(arena.scaled.contains(box_slot));
        arena.patch_style(box_slot, &patch(|p| p.scale.x = 1., &[StyleId::Scale]));
        assert!(arena.scaled.contains(box_slot));

        // Clearing `transform` removes `box_slot` from `scaled`.
        arena.patch_style(
            box_slot,
            &patch(
                |p| p.transform = crate::svg::TransformList::default(),
                &[StyleId::Transform],
            ),
        );
        assert!(!arena.scaled.contains(box_slot));
    }
}
