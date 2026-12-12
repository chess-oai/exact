//! Painted editors scroll their value independently of the surrounding page.
use super::*;

impl<D: DataSource> Presenter<D> {
    /// The focused insertion point in viewport coordinates, clipped to its field.
    pub fn caret_frame(&self) -> Option<Rect4> {
        let id = self.focus?;
        let selection = self.field_selection(id);
        if selection.start != selection.end || self.shape_surface_open() {
            return None;
        }
        #[cfg(windows)]
        if let Some([x, y, w, h]) = exact_ink::device::d3d11::fields::caret(id) {
            let s = self.brush.scale;
            return Some((x / s, y / s, w / s, h / s));
        }
        if self.ime_paint().is_some_and(|c| !c.cursor) {
            return None;
        }
        self.insertion_frame(self.field_cursor(id))
    }

    /// Candidate windows follow the active composition clause, even when
    /// that clause is selected and the ordinary insertion caret is hidden.
    pub fn ime_cursor_area(&self) -> Option<Rect4> {
        self.ime_target()?;
        let id = self.focus?;
        let cursor = if self.ime_owns(id) {
            crate::text::field::Cursor {
                offset: self.field_selection(id).start,
                upstream: false,
            }
        } else {
            self.field_cursor(id)
        };
        self.insertion_frame(cursor)
    }

    fn insertion_frame(&self, cursor: crate::text::field::Cursor) -> Option<Rect4> {
        let id = self.focus?;
        let field = self.brush.field_text.get(&id)?;
        let box_ = self.boxes.iter().find(|b| b.id == id)?;
        if !box_.flat() {
            return None;
        }
        let rect = field.caret_frame(cursor);
        let clip = box_
            .clip
            .unwrap_or((0., 0., self.viewport.0, self.viewport.1));
        let left = rect.0.max(clip.0).max(0.);
        let top = rect.1.max(clip.1).max(0.);
        let right = (rect.0 + rect.2).min(clip.0 + clip.2).min(self.viewport.0);
        let bottom = (rect.1 + rect.3).min(clip.1 + clip.3).min(self.viewport.1);
        (right > left && bottom > top)
            .then_some((left, top, right - left, bottom - top))
            .filter(|&r| box_.visible_through_shapes(r, self.brush.scale))
    }

    /// Set the next paint's caret visibility without changing selection or focus.
    pub fn set_caret_visible(&mut self, visible: bool) {
        self.set_caret_opacity(if visible { 255 } else { 0 });
    }

    /// Set insertion caret opacity for the next paint and report whether it changed.
    pub fn set_caret_opacity(&mut self, opacity: u8) -> bool {
        std::mem::replace(&mut self.brush.caret_opacity, opacity) != opacity
    }

    pub(crate) fn reveal_field_cursor(&mut self) -> Option<ViewId> {
        if !std::mem::take(&mut self.field_reveal) {
            return None;
        }
        let id = self.focus?;
        let field = self.brush.field_text.get(&id)?;
        let key = self.host.kernel().node(id)?.key;
        let next = self
            .field_drag
            .as_mut()
            .and_then(|drag| drag.take_scroll(key, &field.value))
            .map(|(x, y)| {
                (
                    x.clamp(0., field.scroll_max.0),
                    y.clamp(0., field.scroll_max.1),
                )
            })
            .unwrap_or_else(|| field.reveal_cursor(self.field_cursor(id)));
        if self.scroll_of(id) == next {
            return None;
        }
        self.scroll.insert(id, next);
        self.publish_scroll_offset(id);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_runner::FieldSelection;

    fn fixture(tag: &str, value: &str) -> (Presenter<()>, ViewId) {
        fixture_with_padding(tag, value, 4)
    }

    fn fixture_with_padding(tag: &str, value: &str, padding: u32) -> (Presenter<()>, ViewId) {
        let source = format!("component App\n  view\n    {tag} testId=\"editor\" value={} width=200 height=64 padding={padding} appearance=\"none\" outline=\"none\" font-size=16 line-height=\"24px\" caret-color=\"#ff0000\"\n", serde_json::to_string(value).unwrap());
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(&source),
            (),
            (300., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let k = p.host.kernel();
        let id = k.node_by_key(k.find_by_test_id("editor")[0]).unwrap().id;
        p.set_focus(Some(id), 0.);
        (p, id)
    }

    #[test]
    fn accessibility_scrolls_a_wrapped_range_to_either_edge_without_moving_the_caret() {
        let value = "🦀 one two three four ".repeat(32);
        let (mut p, view) = fixture("textarea", &value);
        p.set_focus(None, 0.);
        p.frame();
        p.reader_access(1., true);
        let id = p.access_told().iter().find(|n| n.view == view).unwrap().id;
        let mut starts = Vec::new();
        for run in p.access_text_layout(view, &value).unwrap().runs() {
            if run.line == starts.len() {
                starts.push(run.start);
            }
        }
        assert!(starts.len() > 12);
        let offset = starts[starts.len() / 2];
        let frame = |p: &Presenter<()>| {
            p.brush.field_text[&view]
                .range_frame(offset, offset + 1)
                .unwrap()
        };
        let rect = p.rect_of(view).unwrap();
        assert!(frame(&p).1 > rect.1 + rect.3);
        let selection = p.access_selection(id);
        for top in [true, false] {
            assert!(p.access_scroll_text_line(id, offset, top));
            p.frame();
            let (_, y, _, height) = frame(&p);
            assert!(y >= rect.1 && y + height <= rect.1 + rect.3);
            if top {
                assert!(y < rect.1 + 24., "{y}, {rect:?}");
            } else {
                assert!(y + height > rect.1 + rect.3 - 24., "{y}, {rect:?}");
            }
            assert_eq!(p.access_selection(id), selection);
            assert_eq!(p.access_focus(), None);
        }
    }

    #[test]
    fn accessibility_character_boxes_follow_the_painted_bidi_runs() {
        use unicode_segmentation::UnicodeSegmentation;
        let value = "first cedar\nsecond VISIBLE אבגד e\u{301}\nthird oak";
        let (mut p, view) = fixture("textarea", value);
        p.frame();
        let layout = p.access_text_layout(view, value).unwrap();
        let runs: Vec<_> = layout.runs().collect();
        assert!(runs.iter().any(|run| run.rtl));
        let len = value.encode_utf16().count() as u32;
        let mut boundaries = vec![0];
        for g in value.graphemes(true) {
            boundaries.push(boundaries.last().unwrap() + g.encode_utf16().count() as u32);
        }
        let [_, _, _, _, tx, ty] = layout.transform.unwrap();
        for (i, run) in runs.iter().enumerate() {
            let end = runs.get(i + 1).map_or(len, |next| next.start);
            let offsets: Vec<_> = boundaries
                .iter()
                .copied()
                .filter(|n| *n >= run.start && *n <= end)
                .map(|n| n - run.start)
                .collect();
            let (positions, widths) = run.character_metrics(run.start, &offsets);
            let (left, top, width, height) = run.bounds;
            for (j, pair) in offsets.windows(2).enumerate() {
                let x = if run.rtl {
                    left + width - positions[j] - widths[j]
                } else {
                    left + positions[j]
                };
                let actual = [tx as f32 + x, ty as f32 + top, widths[j], height];
                let (x, y, w, h) = p.brush.field_text[&view]
                    .range_frame(run.start + pair[0], run.start + pair[1])
                    .unwrap();
                for (got, want) in actual.into_iter().zip([x, y, w, h]) {
                    assert!(
                        (got - want).abs() < 0.01,
                        "run {i}, character {j}: {got}, expected {want}"
                    );
                }
            }
        }
    }

    fn assert_caret_in_field(p: &mut Presenter<()>, id: ViewId) {
        let pixels = p.frame();
        let r = p.rect_of(id).unwrap();
        let mut count = 0;
        for y in 0..pixels.height() {
            for x in 0..pixels.width() {
                let pixel = pixels.pixel(x, y).unwrap();
                let coverage = pixel.red().saturating_sub(pixel.green());
                if coverage > 0 {
                    count += u32::from(coverage);
                    assert!(x as f32 >= r.0 && (x as f32) < r.0 + r.2);
                    assert!(y as f32 >= r.1 && (y as f32) < r.1 + r.3);
                }
            }
        }
        assert!(
            count >= 16 * 255,
            "caret coverage={count}, scroll={:?}",
            p.scroll_of(id)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn typing_while_an_unchanged_frame_is_pending_keeps_the_final_caret_visible() {
        for ahead in [false, true] {
            let (mut p, id) = fixture("input", &"wide text ".repeat(8));
            p.field_key(id, "End", 0.);
            let a = p.panel_frame_ahead(true).unwrap();
            assert!(p.panel_complete(&a));
            assert!(p.display_presented(&a, 0.).is_none());
            assert!(p.caret_frame().is_some());
            let old_scroll = p.scroll_of(id).0;
            assert!(old_scroll > 0.);

            // An unchanged redraw can await present while the person types.
            p.repaint();
            let b = p.panel_frame_ahead(true).unwrap();
            for n in 0..6 {
                p.field_key(id, "W", 1. + f64::from(n));
            }
            assert!(p.field_text(id).ends_with("WWWWWW"));
            let prepared = ahead.then(|| p.panel_frame_ahead(true)).flatten();
            assert!(p.panel_complete(&b));
            assert!(p.display_presented(&b, 16.).is_none());
            let c = prepared.unwrap_or_else(|| p.panel_frame_ahead(true).unwrap());
            assert!(p.panel_complete(&c));
            assert!(p.display_presented(&c, 32.).is_none());

            let final_frame = p.panel_frame_ahead(true).unwrap();
            assert!(p.panel_complete(&final_frame));
            assert!(p.display_presented(&final_frame, 48.).is_none());
            let caret = p.caret_frame().unwrap_or_else(|| {
                panic!(
                    "caret hidden after pending redraw and typing: ahead={ahead}, scroll={:?}",
                    p.scroll_of(id)
                )
            });
            let field = p.rect_of(id).unwrap();
            assert!(caret.0 >= field.0 && caret.0 + caret.2 <= field.0 + field.2);
            let pixels = final_frame.mirror().unwrap();
            let coverage: u32 = pixels
                .pixels()
                .iter()
                .map(|pixel| u32::from(pixel.red().saturating_sub(pixel.green())))
                .sum();
            assert!(coverage >= 16 * 255, "caret pixels missing: ahead={ahead}");
        }
    }

    #[test]
    fn scrolled_selection_keeps_the_visible_parts_of_the_full_range() {
        let value = "אב 😀 a line long enough to wrap in the field\n\n".repeat(16);
        let (mut p, id) = fixture("textarea", &value);
        p.frame();
        let geometry = &p.brush.field_text[&id].geometry;
        let len = value.encode_utf16().count() as u32;
        for (start, end) in [(0, len), (3, len - 5)] {
            let all = geometry.highlight(start, end, None);
            let bottom = all.last().unwrap().1;
            for top in [-100., 0., 57.5, bottom - 24., bottom + 200.] {
                let clip = top..top + 48.;
                let expected: Vec<_> = all
                    .iter()
                    .copied()
                    .filter(|r| r.1 + r.3 >= clip.start && r.1 <= clip.end)
                    .collect();
                assert_eq!(geometry.highlight(start, end, Some(clip)), expected);
            }
        }
    }

    #[test]
    fn multiline_caret_reveals_scrolls_and_hits_the_visible_text() {
        let value = (1..=12)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let (mut p, id) = fixture("textarea", &value);
        assert_caret_in_field(&mut p, id);
        let end = p.scroll_of(id).1;
        assert!(end > 100.);
        p.wheel_at(20., 20., 0., -48.);
        p.frame();
        assert_eq!(
            p.scroll_of(id).1,
            end - 48.,
            "a wheel must not snap back to the caret"
        );
        p.press_field(id, 8., 8.);
        assert!(
            p.field_selection(id).start > 0,
            "hit testing must account for the internal scroll"
        );
        p.hold_modifier("ControlLeft", true);
        p.field_key(id, "Home", 1.);
        p.hold_modifier("ControlLeft", false);
        assert_caret_in_field(&mut p, id);
        assert_eq!(p.scroll_of(id), (0., 0.));
        p.hold_modifier("ControlLeft", true);
        p.field_key(id, "End", 2.);
        p.hold_modifier("ControlLeft", false);
        assert_caret_in_field(&mut p, id);
        p.field_key(id, "!", 3.);
        assert_caret_in_field(&mut p, id);
        assert!(p.field_text(id).ends_with('!'));
        assert_eq!(p.scroll_of(id).1, end);
    }

    #[test]
    fn horizontal_arrow_keeps_a_caret_visible_in_textarea_padding() {
        let value = "row text\n".repeat(16) + "final row";
        for padding in [16, 64] {
            let (mut p, id) = fixture_with_padding("textarea", &value, padding);
            p.frame();
            p.field_key(id, "Home", 1.);
            p.frame();
            p.wheel(id, 0., 10000.).unwrap();
            p.wheel(id, 0., -(padding as f32)).unwrap();
            p.frame();
            let before = p.scroll_of(id).1;
            let cursor = p.field_cursor(id).offset;
            assert_eq!(cursor, value.len() as u32 - 9);
            p.field_key(id, "ArrowRight", 2.);
            p.frame();
            assert_eq!(p.field_cursor(id).offset, cursor + 1);
            assert_eq!(p.scroll_of(id).1, before, "bottom padding {padding}");

            p.wheel(id, 0., -100.).unwrap();
            p.frame();
            assert!(p.caret_frame().is_none());
            p.field_key(id, "ArrowRight", 3.);
            p.frame();
            assert!(p.caret_frame().is_some());
            assert!(p.scroll_of(id).1 > before - 100.);
        }
    }

    #[test]
    fn single_line_caret_scrolls_horizontally_and_returns_home() {
        let (mut p, id) = fixture("input", &"abcdefghij ".repeat(12));
        assert_caret_in_field(&mut p, id);
        assert!(p.scroll_of(id).0 > 500.);
        p.field_key(id, "Home", 1.);
        assert_caret_in_field(&mut p, id);
        assert_eq!(p.scroll_of(id).0, 0.);
    }

    #[test]
    fn rtl_single_line_caret_scrolls_after_focus_typing_and_home() {
        let value = "אבגדהוזחטי ".repeat(12);
        let (mut p, id) = fixture("input direction=\"rtl\"", &value);
        assert_caret_in_field(&mut p, id);
        let end = p.caret_frame().expect("the end caret is visible");
        assert!(p.scroll_of(id).0 > 500.);
        p.field_key(id, "א", 1.);
        assert_caret_in_field(&mut p, id);
        assert_eq!(p.field_text(id), format!("{value}א"));
        let caret = p.caret_frame().unwrap();
        let pixels = p.frame();
        assert!(
            (caret.0 as u32 + 2..caret.0 as u32 + 20).any(|x| {
                (caret.1 as u32..(caret.1 + caret.3) as u32).any(|y| {
                    let pixel = pixels.pixel(x, y).unwrap();
                    pixel.red() < 128 && pixel.green() < 128 && pixel.blue() < 128
                })
            }),
            "the typed text is painted beside the caret"
        );
        p.field_key(id, "Home", 2.);
        assert_caret_in_field(&mut p, id);
        let home = p.caret_frame().expect("the start caret is visible");
        assert_eq!(p.field_selection(id).start, 0);
        assert_eq!(p.scroll_of(id), (0., 0.));
        assert!(home.0 > end.0 + 190., "Home is at the right edge");
        p.field_key(id, "End", 3.);
        assert_caret_in_field(&mut p, id);
        p.press_field(id, end.0, end.1 + end.3 / 2.);
        assert_eq!(
            p.field_selection(id).start,
            value.encode_utf16().count() as u32 + 1,
            "hit testing follows the scrolled text"
        );
    }

    #[test]
    fn rtl_single_line_with_latin_text_reveals_both_logical_edges() {
        let value = format!("{}z", "abcdefghij ".repeat(12));
        let (mut p, id) = fixture("input direction=\"rtl\"", &value);
        assert_caret_in_field(&mut p, id);
        let end = p.caret_frame().unwrap();
        assert_eq!(p.scroll_of(id), (0., 0.));
        p.field_key(id, "Home", 1.);
        assert_caret_in_field(&mut p, id);
        assert!(p.scroll_of(id).0 > 500.);
        let home = p.caret_frame().unwrap();
        assert!(end.0 > home.0 + 190., "Home follows the text's direction");
        p.field_key(id, "End", 2.);
        assert_caret_in_field(&mut p, id);
        assert_eq!(p.scroll_of(id), (0., 0.));
    }

    #[test]
    fn single_line_horizontal_wheel_moves_text_in_physical_direction() {
        horizontal_scroll_moves_text(|p, id, dx| {
            p.wheel(id, dx, 0.).unwrap();
        });
    }

    #[test]
    fn single_line_horizontal_scroll_by_moves_text_in_physical_direction() {
        horizontal_scroll_moves_text(|p, _, dx| {
            p.scroll_element_by(&[
                exact_plan::Value::str("editor"),
                exact_plan::Value::Number(dx as f64),
                exact_plan::Value::Number(0.),
            ]);
        });
    }

    #[test]
    fn single_line_horizontal_reader_wheel_moves_text_in_physical_direction() {
        horizontal_scroll_moves_text(|p, id, dx| {
            p.reader_wheel(id, dx, 0.).unwrap();
        });
    }

    fn horizontal_scroll_moves_text(scroll: impl Fn(&mut Presenter<()>, ViewId, f32)) {
        for (direction, word, sign) in [("ltr", "abcdefghij ", 1.), ("rtl", "אבגדהוזחטי ", -1.)]
        {
            let value = word.repeat(12);
            let (mut p, id) = fixture(
                &format!("input id=\"editor\" direction=\"{direction}\" overflow-x=\"auto\""),
                &value,
            );
            p.mark_field(id, &value, FieldSelection::caret(66), false);
            p.frame();
            let rect = p.rect_of(id).unwrap();
            p.press_field(id, rect.0 + 104., rect.1 + 32.);
            assert_caret_in_field(&mut p, id);
            let selection = p.field_selection(id);
            for dx in [40., -40.] {
                let before = p.caret_frame().unwrap();
                let offset = p.scroll_of(id).0;
                scroll(&mut p, id, dx);
                assert_caret_in_field(&mut p, id);
                assert_eq!(p.scroll_of(id).0, offset + sign * dx, "{direction}");
                let after = p.caret_frame().unwrap();
                assert!((after.0 - before.0 + dx).abs() < 0.01, "{direction}");
                assert_eq!(p.field_selection(id), selection);
            }
        }
    }

    #[test]
    fn rtl_single_line_wheel_chains_at_the_physical_edges() {
        let source = format!(
            r#"component App
  view
    column testId="outer" width=280 height=160 overflow-x="auto"
      box width=800 height=100
        input testId="editor" direction="rtl" overflow-x="auto" value="{}" margin-left=200 width=200 height=64 padding=4 appearance="none" font-size=16
"#,
            "אבגדהוזחטי ".repeat(12)
        );
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(&source),
            (),
            (300., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let k = p.host.kernel();
        let id = k.node_by_key(k.find_by_test_id("editor")[0]).unwrap().id;
        let outer = k.node_by_key(k.find_by_test_id("outer")[0]).unwrap().id;
        let max = p.brush.field_text[&id].scroll_max.0;
        assert!(max > 500.);
        for (start, dx, end, parent) in [
            (0., 40., 0., 140.),
            (0., -40., 40., 100.),
            (max, -40., max, 60.),
            (max, 40., max - 40., 100.),
        ] {
            assert_eq!(p.scroll_to(id, (start, 0.)), Some((start, 0.)));
            assert_eq!(p.scroll_to(outer, (100., 0.)), Some((100., 0.)));
            p.frame();
            let rect = p.rect_of(id).unwrap();
            p.wheel_at(rect.0 + 20., rect.1 + 20., dx, 0.);
            p.frame();
            assert_eq!(p.scroll_of(id), (end, 0.), "start={start}, dx={dx}");
            assert_eq!(p.scroll_of(outer), (parent, 0.), "start={start}, dx={dx}");
        }
    }

    #[test]
    fn blinking_changes_only_caret_pixels_and_preserves_the_editor() {
        let (mut p, id) = fixture("textarea", &"wrapped text ".repeat(30));
        let on = p.frame();
        let rect = p.caret_frame().unwrap();
        let selection = p.field_selection(id);
        let scroll = p.scroll_of(id);
        assert!(scroll.1 > 0.);
        p.set_caret_visible(false);
        let off = p.frame();
        let mut changed = 0;
        for (i, (a, b)) in on.pixels().iter().zip(off.pixels()).enumerate() {
            if a != b {
                let x = i as u32 % on.width();
                let y = i as u32 / on.width();
                assert!((x as f32) >= rect.0.floor() && (x as f32) < (rect.0 + rect.2).ceil());
                assert!((y as f32) >= rect.1.floor() && (y as f32) < (rect.1 + rect.3).ceil());
                changed += 1;
            }
        }
        assert!(changed > 0);
        assert_eq!(p.field_selection(id), selection);
        assert_eq!(p.scroll_of(id), scroll);
        assert_eq!(p.caret_frame(), Some(rect));
        p.set_caret_visible(true);
        assert_eq!(p.frame().data(), on.data());
        p.mark_field(
            id,
            &p.field_text(id),
            FieldSelection {
                start: 0,
                end: 4,
                ..FieldSelection::caret(0)
            },
            false,
        );
        assert_eq!(p.caret_frame(), None);
        p.set_focus(None, 1.);
        assert_eq!(p.caret_frame(), None);
    }

    #[test]
    fn multiline_textarea_paints_scrolling_text_through_vertical_padding() {
        let source = r##"component App
  view
    textarea testId="editor" value="VVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\nVVVVV\n" width=300 height=200 box-sizing="border-box" appearance="none" border-width=0 padding="10px 4px 64px" background-color="#ffffff" color="#000000" font-size=14 line-height="20px"
"##;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (320., 220.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let frame = p.frame();
        // Content box ends at y = 200 - 64 = 136; rows 8..10 paint inside the
        // bottom padding strip (y = 140..195) just as in Chrome.
        let dark_in_bottom_padding = (140..195).any(|y| {
            (4..80).any(|x| {
                let px = frame.pixel(x, y).unwrap();
                px.red() < 200 || px.green() < 200 || px.blue() < 200
            })
        });
        assert!(
            dark_in_bottom_padding,
            "expected textarea ink to paint into vertical padding below y=136"
        );
    }

    #[test]
    fn a_scrolled_textarea_paints_and_hits_its_first_glyph_inside_its_padding() {
        let source = r##"component App
  view
    textarea id="editor" testId="editor" value="M\n0123456789012345678901234567890123456789" width=200 height=90 box-sizing="border-box" appearance="none" border="none" padding="16px 28px" color="#000000" background-color="#ffffff" font-size=16 line-height=1.6 white-space="pre"
"##;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (240., 120.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let first_line = |p: &mut Presenter<()>| {
            let frame = p.frame();
            (0..180)
                .filter(|&x| (16..42).any(|y| frame.pixel(x, y).unwrap().red() < 128))
                .collect::<Vec<_>>()
        };
        let at_start = first_line(&mut p);
        assert!(at_start.first().is_some_and(|&x| x >= 28));
        for dx in [23., -23.] {
            p.scroll_element_by(&[
                exact_plan::Value::str("editor"),
                exact_plan::Value::Number(dx),
                exact_plan::Value::Number(0.),
            ]);
            let expected = if dx > 0. {
                at_start.iter().map(|x| x - 23).collect()
            } else {
                at_start.clone()
            };
            assert_eq!(first_line(&mut p), expected, "scroll by {dx}");
        }
        let k = p.host.kernel();
        let field = k.node_by_key(k.find_by_test_id("editor")[0]).unwrap().id;
        p.pointer_down(28., 28., 10.).unwrap();
        p.pointer_up(28., 28., 20.).unwrap();
        p.frame();
        assert_eq!(p.focus, Some(field));
        assert_eq!(p.field_selection(field), FieldSelection::caret(0));
        for left in [0., 23.] {
            p.scroll_to(field, (left, 0.));
            p.frame();
            p.pointer_down(6., 28., 30.).unwrap();
            p.frame();
            assert_eq!(p.scroll_of(field).0, left, "mouse down");
            assert_eq!(p.field_selection(field), FieldSelection::caret(0));
            p.pointer_up(6., 28., 40.).unwrap();
            p.frame();
            assert_eq!(p.scroll_of(field).0, left, "mouse up");
        }
        // The first line can also end to the left of the visible area.
        p.scroll_to(field, (95., 0.));
        p.frame();
        p.pointer_down(6., 28., 50.).unwrap();
        p.pointer_up(6., 28., 60.).unwrap();
        p.frame();
        assert_eq!(p.field_selection(field), FieldSelection::caret(1));
        assert_eq!(p.scroll_of(field).0, 95.);
    }

    #[test]
    fn first_click_on_horizontally_scrolled_textarea_hits_visible_text_not_old_caret() {
        let source = r##"component App
  state body = "LEFT EDGE | abcdefghijklmnopqrstuvwxyz | ABCDEFGHIJKLMNOPQRSTUVWXYZ | RIGHT EDGE"
  view
    column width=300 height=240 padding=12 gap=10 background-color="#ffffff"
      button "Park" id="park" testId="park" width=80 height=30
      textarea id="field" testId="field" value=body width=180 height=120 padding=8 white-space="pre" overflow-x="auto" overflow-y="auto" font-size=16
"##;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (300., 240.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let (park, field) = {
            let k = p.host.kernel();
            (
                k.node_by_key(k.find_by_test_id("park")[0]).unwrap().id,
                k.node_by_key(k.find_by_test_id("field")[0]).unwrap().id,
            )
        };
        let rect = p.rect_of(field).unwrap();
        let click = (rect.0 + 36., rect.1 + 16.);
        // First measure with caret near 0.
        p.set_focus(Some(park), 0.);
        p.mark_field(field, &p.field_text(field), FieldSelection::caret(0), false);
        p.scroll_to(field, (0., 0.));
        p.frame();
        p.pointer_down(click.0, click.1, 10.).unwrap();
        p.pointer_up(click.0, click.1, 15.).unwrap();
        let near_offset = p.field_selection(field).start;
        // Now place caret far right (offset 70), scroll back to left edge, blur
        // onto Park, and click the exact same visible point.
        p.set_focus(Some(park), 20.);
        p.mark_field(
            field,
            &p.field_text(field),
            FieldSelection::caret(70),
            false,
        );
        p.scroll_to(field, (0., 0.));
        p.frame();
        assert_eq!(p.scroll_of(field).0, 0.);
        p.pointer_down(click.0, click.1, 30.).unwrap();
        p.pointer_up(click.0, click.1, 35.).unwrap();
        let far_offset = p.field_selection(field).start;
        assert_eq!(
            far_offset, near_offset,
            "clicking visible text must not jump to old caret before hit-testing"
        );
        assert!(
            near_offset < 12,
            "expected offset near LEFT EDGE, got {near_offset}"
        );
    }

    #[test]
    fn unchanged_textarea_reuses_retained_field_geometry_across_redraws() {
        let source = r##"component App
  state clicks = 0
  state body = "line one\nline two\nline three\nline four\n"
  action inc
    clicks = clicks + 1
  action edit(v: string)
    body = v
  view
    column width=300 height=200 padding=8 gap=8
      button "Inc" testId="inc" press=inc width=60 height=24
      text `${clicks}`
      textarea testId="editor" value=body input=edit width=260 height=120 font-size=14
"##;
        let coloured = format!("decoration accent color=\"#db1141\"\n{source}").replace(
            "value=body input=edit",
            "value=body input=edit decorations=TextDecorations(value=body,spans=[TextDecorationSpan(name=\"accent\",start=0,end=5)])",
        );
        for source in [source, &coloured] {
            exercise_field_geometry(source);
        }
    }

    fn exercise_field_geometry(source: &str) {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (300., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let (inc, editor) = {
            let k = p.host.kernel();
            (
                k.node_by_key(k.find_by_test_id("inc")[0]).unwrap().id,
                k.node_by_key(k.find_by_test_id("editor")[0]).unwrap().id,
            )
        };
        let first = p.brush.field_text[&editor].geometry.clone();
        p.tap(inc).unwrap();
        p.frame();
        let second = p.brush.field_text[&editor].geometry.clone();
        assert!(
            std::rc::Rc::ptr_eq(&first, &second),
            "unchanged textarea must reuse its cached Geometry across unrelated redraws"
        );
        p.set_focus(Some(editor), 10.);
        p.mark_field(
            editor,
            &p.field_text(editor),
            FieldSelection::caret(0),
            false,
        );
        p.key(Some('x'), false, 11.);
        assert!(p.field_text(editor).starts_with("xline one"));
        p.frame();
        let third = p.brush.field_text[&editor].geometry.clone();
        assert!(
            !std::rc::Rc::ptr_eq(&first, &third),
            "the edited row changes the field geometry"
        );
        assert!(!third.shares_spans(0, &first, 0));
        for row in 1..4 {
            assert!(third.shares_spans(row, &first, row), "unchanged row {row}");
        }
    }

    #[test]
    fn caret_frame_respects_shape_clips_for_clip_path_and_rounded_overflow() {
        let caret_pixels = |p: &mut Presenter<()>| -> usize {
            let pixels = p.frame();
            pixels
                .pixels()
                .iter()
                .filter(|px| {
                    px.red().saturating_sub(px.green()) >= 64
                        && px.red().saturating_sub(px.blue()) >= 64
                })
                .count()
        };
        let cases = [
            (
                "rounded overflow corner",
                "",
                r#"border-radius=40"#,
                "",
                196_u32,
                true,
            ),
            (
                "scroller inset clip-path",
                "",
                r#"clip-path="inset(0 20px 0 0)""#,
                "",
                196,
                true,
            ),
            (
                "ancestor polygon clip-path",
                r#"clip-path="polygon(0 0, 180px 0, 180px 100%, 0 100%)""#,
                "",
                "",
                196,
                true,
            ),
            (
                "field inset clip-path",
                "",
                "",
                r#"clip-path="inset(0 0 0 20px)""#,
                10,
                false,
            ),
        ];
        for scale in [1.0_f32, 2.0] {
            for (label, outer_attr, scroll_attr, field_attr, left, scrolls_into_view) in cases {
                let source = format!(
                    r##"component App
  view
    box width=200 height=120 {outer_attr}
      scroll testId="sc" width=200 height=120 {scroll_attr}
        box position="relative" width=300 height=120
          input testId="ed" value="abcdef" appearance="none" outline="none" border-width=0 padding=0 font-size=16 line-height="18px" caret-color="#ff0000" position="absolute" left={left} top=2 width=90 height=18 {field_attr}
"##
                );
                let (mut p, error) = Presenter::boot_with_fixture_fonts(
                    &crate::test_plan(&source),
                    (),
                    (240., 160.),
                    scale,
                    PathBuf::new(),
                    PainterChoice::Cpu,
                )
                .unwrap();
                assert!(error.is_none(), "{error:?}");
                let (sc, ed) = {
                    let k = p.host.kernel();
                    (
                        k.node_by_key(k.find_by_test_id("sc")[0]).unwrap().id,
                        k.node_by_key(k.find_by_test_id("ed")[0]).unwrap().id,
                    )
                };
                p.set_focus(Some(ed), 0.);
                p.mark_field(ed, "abcdef", FieldSelection::caret(0), false);
                assert_eq!(caret_pixels(&mut p), 0, "{label} scale={scale}: clipped");
                assert_eq!(
                    p.caret_frame(),
                    None,
                    "{label} scale={scale}: caret_frame must be None when hidden by shape clip"
                );
                assert_eq!(
                    p.ime_cursor_area(),
                    None,
                    "{label} scale={scale}: ime_cursor_area must be None when hidden by shape clip"
                );
                if scrolls_into_view {
                    assert_eq!(p.scroll_to(sc, (40., 0.)), Some((40., 0.)));
                } else {
                    p.mark_field(ed, "abcdef", FieldSelection::caret(5), false);
                }
                assert!(
                    caret_pixels(&mut p) > 0,
                    "{label} scale={scale}: visible once clear of shape clip"
                );
                let caret = p.caret_frame().unwrap_or_else(|| {
                    panic!("{label} scale={scale}: caret_frame should be Some once visible")
                });
                assert_eq!(p.ime_cursor_area(), Some(caret));
            }
        }
    }
}
