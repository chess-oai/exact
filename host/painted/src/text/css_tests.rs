//! @ref LLP 1053 §0 G4, G5 — CSS white space, `nowrap`, `pre-line`, `text-overflow`,
//! tabular figures and inline backgrounds, with the browser as the oracle.
use super::*;
use exact_kernel::{StyleProps, WhiteSpace};

fn engine(font: &'static [u8], family: &str) -> TextEngine {
    TextEngine::with_catalog(catalog::Catalog::from_bytes(&[font], family))
}
const INTER: &[u8] = include_bytes!("../../tests/fonts/Inter-Regular.ttf");
const DEJAVU: &[u8] = include_bytes!("../../../../scripts/fixtures/fonts/assets/DejaVuSans.ttf");

fn spec(text: &str, white_space: WhiteSpace) -> Spec {
    crate::paint::text_spec(
        &StyleProps::default().with_rows(|rows| {
            rows.font_size = 16.0;
            rows.white_space = white_space;
        }),
        text,
    )
}

#[test]
fn empty_text_has_no_line_box() {
    let mut e = engine(INTER, "Inter");
    for white_space in [WhiteSpace::Normal, WhiteSpace::PreWrap, WhiteSpace::Pre] {
        let s = spec("", white_space);
        for width in [
            AxisOffer::MinContent,
            AxisOffer::MaxContent,
            AxisOffer::Definite(0.0),
            AxisOffer::Definite(200.0),
        ] {
            assert_eq!(e.measure(&s, width), TextMetrics::default());
        }
    }
}

#[test]
fn normal_and_nowrap_collapse_as_the_browser_renders() {
    let mut e = engine(INTER, "Inter");
    let clean = e.measure(&spec("a b c", WhiteSpace::Normal), AxisOffer::MaxContent);
    for source in ["  a \n\t b\r\nc  ", "a  b   c", "a\tb\nc"] {
        for ws in [WhiteSpace::Normal, WhiteSpace::Nowrap] {
            let s = spec(source, ws);
            assert_eq!(s.runs[0].text, "a b c", "{source:?}");
            assert_eq!(
                e.measure(&s, AxisOffer::MaxContent),
                clean,
                "{source:?} {ws:?}"
            );
        }
    }
    // pre-wrap keeps every character; NBSP is never collapsible.
    assert_eq!(spec("  a \n", WhiteSpace::PreWrap).runs[0].text, "  a \n");
    assert_eq!(
        spec("a\u{a0}\u{a0}b", WhiteSpace::Normal).runs[0].text,
        "a\u{a0}\u{a0}b"
    );
    // Only white space is empty: no line box, as a `<div> </div>`.
    assert_eq!(
        e.measure(&spec(" \n\t ", WhiteSpace::Normal), AxisOffer::MaxContent),
        TextMetrics::default()
    );
    // Across runs the first space is kept in its own run.
    let mut s = spec("", WhiteSpace::Normal);
    s.runs = ["a ", " b", "  c"]
        .iter()
        .map(|t| {
            Run::from_style(
                t,
                exact_kernel::TextStyle::from_style(&StyleProps::default()),
            )
        })
        .collect();
    let s = s.collapse_white_space();
    assert_eq!(
        s.runs.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
        ["a ", "b", " c"]
    );
}

#[test]
fn nowrap_min_content_is_max_content_and_no_soft_break_is_taken() {
    let mut e = engine(INTER, "Inter");
    let text = "a nowrap label that is much wider than its box";
    let nowrap = spec(text, WhiteSpace::Nowrap);
    let min = e.measure(&nowrap, AxisOffer::MinContent);
    let max = e.measure(&nowrap, AxisOffer::MaxContent);
    assert_eq!(min, max);
    let narrow = e.measure(&nowrap, AxisOffer::Definite(60.0));
    assert_eq!(narrow.height, max.height, "one line at any width");
    assert!(narrow.width > 60.0, "the line overflows");
    let normal = spec(text, WhiteSpace::Normal);
    assert!(e.measure(&normal, AxisOffer::MinContent).width < min.width);
    assert!(e.measure(&normal, AxisOffer::Definite(60.0)).height > max.height);
}

#[test]
fn pre_line_keeps_line_feeds_wraps_and_sizes_by_forced_lines() {
    // Chrome 154's innerText for each source under `white-space: pre-line`.
    for (source, rendered) in [
        ("a    b", "a b"),
        ("a  \n  b", "a\nb"),
        ("a\n\nb", "a\n\nb"),
        ("\nfirst", "\nfirst"),
        ("  lead\n  mid  \ntrail  ", "lead\nmid\ntrail"),
        ("a\r\nb", "a\nb"),
        ("a\tb\t\nc", "a b\nc"),
    ] {
        assert_eq!(spec(source, WhiteSpace::PreLine).runs[0].text, rendered);
    }
    let mut e = engine(INTER, "Inter");
    let one = |e: &mut TextEngine, t: &str| {
        e.measure(&spec(t, WhiteSpace::Normal), AxisOffer::MaxContent)
    };
    let line = one(&mut e, "one two three");
    let s = spec("one two three  \n  four", WhiteSpace::PreLine);
    let max = e.measure(&s, AxisOffer::MaxContent);
    assert_eq!(
        max.width, line.width,
        "max-content is the longest forced line"
    );
    // Lines as the collapsed text's forced breaks, preserved, give them.
    let pre = |e: &mut TextEngine, t: &str, w| e.measure(&spec(t, WhiteSpace::PreWrap), w);
    assert_eq!(
        max,
        pre(&mut e, "one two three\nfour", AxisOffer::MaxContent)
    );
    let min = e.measure(&s, AxisOffer::MinContent);
    assert_eq!(
        min.width,
        one(&mut e, "three").width,
        "min-content the longest word"
    );
    let offer = one(&mut e, "one two").width + 1.0;
    let narrow = e.measure(&s, AxisOffer::Definite(offer));
    assert_eq!(
        narrow,
        pre(&mut e, "one two\nthree\nfour", AxisOffer::MaxContent),
        "and it wraps"
    );
    // A blank line keeps its line box, as in the browser.
    let blank = e.measure(&spec("a\n\nb", WhiteSpace::PreLine), AxisOffer::MaxContent);
    assert_eq!(blank, pre(&mut e, "a\n\nb", AxisOffer::MaxContent));
    assert!(blank.height > 2.5 * line.height);
}

#[test]
fn pre_keeps_spaces_and_tabs_and_breaks_only_at_line_feeds() {
    // @ref LLP 1053 G5 — Chrome 154's widths at 16px DejaVu Sans (the
    // pinned face, as a web font): kept spaces, trailing ones included,
    // tab stops every eight spaces from the line's start, and lines only
    // at line feeds.
    let mut e = engine(DEJAVU, "DejaVu Sans");
    for (text, chrome, lines) in [
        ("  lead   inner  ", 111.0_f64, 1),
        ("ab   ", 35.21875, 1),
        ("abcdefghij\tk", 131.328125, 1),
        ("a\tb", 50.84375, 1),
        ("\t\tx", 90.84375, 1),
        ("one\n\nthree  ", 52.5, 3),
    ] {
        let s = spec(text, WhiteSpace::Pre);
        assert_eq!(s.runs[0].text, text, "pre collapses nothing");
        let max = e.measure(&s, AxisOffer::MaxContent);
        // This engine holds a width in whole pixels, up (`text.rs`).
        assert_eq!(
            f64::from(max.width),
            chrome.ceil(),
            "{text:?} against Chrome's {chrome}"
        );
        // As many lines as `pre-wrap` takes at max-content: the line feeds'.
        let wrap = e.measure(&spec(text, WhiteSpace::PreWrap), AxisOffer::MaxContent);
        assert_eq!(max.height, wrap.height, "{text:?}, {lines} lines");
        assert_eq!(
            e.measure(&s, AxisOffer::MinContent),
            max,
            "min-content is max-content"
        );
        assert_eq!(
            e.measure(&s, AxisOffer::Definite(20.0)).height,
            max.height,
            "no width wraps it"
        );
    }
}

#[test]
fn content_ending_within_a_64th_of_a_pixel_past_the_width_fits() {
    // Blink decides fit in LayoutUnits (1/64 px), and content may end one
    // unit past the available width: Chrome keeps a message line it measures
    // at exactly 200.00 px on one line where the float advances sum a few
    // thousandths over (LLP 1085.000 host parity).
    let mut e = engine(INTER, "Inter");
    let s = spec("fits within a unit", WhiteSpace::Normal);
    let full = e
        .paragraph(&s, None)
        .layout_runs()
        .map(|r| r.line_w)
        .fold(0.0, f32::max);
    let mut lines = |w: f32| e.paragraph(&s, Some(w)).layout_runs().count();
    assert_eq!(lines(full), 1);
    assert_eq!(lines(full - 0.005), 1, "within one unit of {full}");
    assert_eq!(lines(full - 0.03), 2, "past one unit of {full}");
}

#[test]
fn pre_wrap_min_content_hangs_a_tab_that_ends_a_segment() {
    // Chrome hangs a preserved tab at a line's end under `pre-wrap`, as it
    // hangs a space: "\tend\t" is as narrow as "end" (28.77 px in Chrome's
    // Noto Sans at 16 px; LLP 1085.000 host parity).
    let mut e = engine(INTER, "Inter");
    let end = e.measure(&spec("end", WhiteSpace::PreWrap), AxisOffer::MaxContent);
    let tabs = spec("\tend\t", WhiteSpace::PreWrap);
    assert_eq!(e.measure(&tabs, AxisOffer::MinContent).width, end.width);
    // Max-content still takes the leading tab to its stop.
    let max = e.measure(&tabs, AxisOffer::MaxContent).width;
    assert!(max > end.width + 20.0, "{max}");
}

#[test]
fn ellipsis_ends_an_over_wide_nowrap_line_in_paint_only() {
    let mut e = engine(INTER, "Inter");
    let s = spec(
        "a nowrap label that is much wider than its box",
        WhiteSpace::Nowrap,
    );
    let p = e.paragraph(&s, Some(100.0));
    assert!(p.width > 100.0);
    let shown = p.ellipsized(100.0).expect("over-wide");
    assert!(shown.width <= 100.0 + 0.5, "{}", shown.width);
    assert_eq!(shown.height, p.height, "paint keeps the measured line box");
    assert!(
        Rc::ptr_eq(&shown, &p.ellipsized(100.0).unwrap()),
        "kept per width"
    );
    // A line that fits is painted as measured.
    assert!(e
        .paragraph(&spec("fits", WhiteSpace::Nowrap), Some(100.0))
        .ellipsized(100.0)
        .is_none());
    let visible: String = shown
        .layout_runs()
        .flat_map(|r| r.glyphs.iter().map(|g| g.glyph_id))
        .map(|g| g.to_string())
        .collect();
    let plain: String = p
        .layout_runs()
        .flat_map(|r| r.glyphs.iter().map(|g| g.glyph_id))
        .map(|g| g.to_string())
        .collect();
    assert_ne!(visible, plain);
}

/// The ellipsized line's text glyphs' extent and its "…" glyph.
fn cut_line(p: &Paragraph, line: usize) -> ((f32, f32), LayoutGlyph) {
    let run = p.layout_runs().nth(line).expect("line");
    let ellipsis = *run.glyphs.iter().find(|g| g.start == g.end).expect("…");
    let text = run
        .glyphs
        .iter()
        .filter(|g| g.start < g.end)
        .fold((f32::INFINITY, f32::NEG_INFINITY), |a, g| {
            (a.0.min(g.x), a.1.max(g.x + g.w))
        });
    (text, ellipsis)
}

#[test]
fn a_clamped_line_keeps_its_alignment_and_its_ellipsis_follows_it() {
    // Blink's line truncator, which Chrome's screenshots show: the line keeps
    // its alignment, text stays while it and "…" fit the width measured from
    // where the aligned line starts, and "…" follows what stays, past the
    // box's end edge if alignment put it there (Chrome clips it there).
    let mut e = engine(INTER, "Inter");
    let mut s = spec("first line here\nshort\nthird line", WhiteSpace::PreWrap);
    s.line_clamp = 2;
    s.align = TextAlign::Center;
    let ((left, right), ellipsis) = cut_line(&e.paragraph(&s, Some(200.0)), 1);
    assert!(
        ((left + right) / 2.0 - 100.0).abs() < 0.5,
        "centred: {left}..{right}"
    );
    assert!((ellipsis.x - right).abs() < 0.01, "follows: {}", ellipsis.x);
    s.align = TextAlign::Right;
    let ((_, right), ellipsis) = cut_line(&e.paragraph(&s, Some(200.0)), 1);
    assert!((right - 200.0).abs() < 0.5, "right-aligned: {right}");
    assert!(
        (ellipsis.x - right).abs() < 0.01,
        "past the edge: {}",
        ellipsis.x
    );
    // A soft-wrapped clamped line keeps the space it ends in before "…".
    let mut s = spec(
        "The quick brown fox jumps over the lazy dog",
        WhiteSpace::Normal,
    );
    s.line_clamp = 1;
    let p = e.paragraph(&s, Some(120.0));
    let run = p.layout_runs().next().unwrap();
    let ellipsis = run.glyphs.iter().find(|g| g.start == g.end).unwrap();
    let space = run
        .glyphs
        .iter()
        .filter(|g| &run.text[g.start as usize..g.end as usize] == " ")
        .map(|g| g.x + g.w)
        .fold(0.0f32, f32::max);
    assert!(
        (ellipsis.x - space).abs() < 0.01,
        "after the space: {}",
        ellipsis.x
    );
}

#[test]
fn an_ltr_line_of_rtl_text_is_cut_at_its_right_end() {
    // Under `ltr` the first strong character sets the bidi base (LLP 1001
    // §1), but "…" takes the line box's CSS end edge, as in Chrome: Hebrew
    // in an `ltr` box starts at the left with its logical end, and its
    // logical start is cut at the right.
    let mut e = engine(DEJAVU, "DejaVu Sans");
    let text = "\u{5d6}\u{5d4}\u{5d5} \u{5de}\u{5e9}\u{5e4}\u{5d8} \u{5d0}\u{5e8}\u{5d5}\u{5da} \u{5de}\u{5d0}\u{5d5}\u{5d3} \u{5d1}\u{5e2}\u{5d1}\u{5e8}\u{5d9}\u{5ea}";
    let s = spec(text, WhiteSpace::Nowrap);
    let shown = e
        .paragraph(&s, Some(100.0))
        .ellipsized(100.0)
        .expect("over-wide");
    let ((left, right), ellipsis) = cut_line(&shown, 0);
    assert!(left.abs() < 0.5, "the line starts at the left: {left}");
    assert!(
        (ellipsis.x - right).abs() < 0.01,
        "… at the right end: {}",
        ellipsis.x
    );
    assert!(ellipsis.x + ellipsis.w <= 100.0 + 0.01);
    let run = shown.layout_runs().next().unwrap();
    let last = (text.len() - "\u{5ea}".len()) as u32;
    assert!(
        run.glyphs.iter().any(|g| g.start == last),
        "the logical end stays"
    );
    assert!(
        !run.glyphs.iter().any(|g| g.start == 0 && g.end > 0),
        "the logical start is cut"
    );
}

fn digits(e: &mut TextEngine, text: &str, numeric: u8) -> f32 {
    let mut s = spec(text, WhiteSpace::Normal);
    s.runs[0].font_variant_numeric = numeric;
    e.measure(&s, AxisOffer::MaxContent).width
}

#[test]
fn tabular_nums_is_the_faces_tnum_feature() {
    // Inter: proportional figures by default, `tnum` present.
    let mut e = engine(INTER, "Inter");
    assert!(digits(&mut e, "111", 0) < digits(&mut e, "888", 0));
    assert_eq!(digits(&mut e, "111", 1), digits(&mut e, "888", 1));
    // DejaVu Sans: already tabular figures and no `tnum`: nothing changes.
    let mut e = engine(DEJAVU, "DejaVu Sans");
    assert_eq!(digits(&mut e, "111", 0), digits(&mut e, "111", 1));
    assert_eq!(digits(&mut e, "111", 1), digits(&mut e, "888", 1));
}

fn glyphs(e: &mut TextEngine, text: &str, ligatures: &str) -> usize {
    let mut s = spec(text, WhiteSpace::Normal);
    s.runs[0].font_variant_ligatures = exact_kernel::FontVariantLigatures::bits(ligatures).unwrap();
    let p = e.paragraph(&s, None);
    p.layout_runs().map(|r| r.glyphs.len()).sum()
}

#[test]
fn font_variant_ligatures_turns_the_faces_ligatures_off() {
    // DejaVu Sans joins "fi" and "fl" by its `liga` feature.
    let mut e = engine(DEJAVU, "DejaVu Sans");
    let joined = glyphs(&mut e, "fifl", "normal");
    assert!(joined < 4, "the fixture must join fi and fl: {joined}");
    assert_eq!(glyphs(&mut e, "fifl", "none"), 4);
    assert_eq!(glyphs(&mut e, "fifl", "no-common-ligatures"), 4);
    assert_eq!(glyphs(&mut e, "fifl", "common-ligatures"), joined);
    assert_eq!(glyphs(&mut e, "fifl", "no-contextual"), joined);
    // A distinct shape identity: the cache never answers one with the other.
    let a = spec("fifl", WhiteSpace::Normal);
    let mut b = a.clone();
    b.runs[0].font_variant_ligatures = exact_kernel::FontVariantLigatures::bits("none").unwrap();
    assert!(!Rc::ptr_eq(&e.paragraph(&a, None), &e.paragraph(&b, None)));
}

fn featured(
    e: &mut TextEngine,
    text: &str,
    numeric: u8,
    ligatures: &str,
    settings: &str,
) -> Vec<u32> {
    let mut s = spec(text, WhiteSpace::Normal);
    s.runs[0].font_variant_numeric = numeric;
    s.runs[0].font_variant_ligatures = exact_kernel::FontVariantLigatures::bits(ligatures).unwrap();
    s.runs[0].font_features = exact_kernel::style::FontFeatures::parse(settings).unwrap();
    let p = e.paragraph(&s, None);
    p.layout_runs()
        .flat_map(|r| r.glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>())
        .collect()
}

/// CSS Fonts 4 §6.12: `font-feature-settings` turns the face's features on
/// by tag, after `font-variant-numeric` and `font-variant-ligatures`, and
/// wins for a feature either names (§7.2).
#[test]
fn font_feature_settings_set_the_faces_features_and_win() {
    let mut e = engine(INTER, "Inter");
    // Inter's `cv05` gives `l` a tail, `cv08` gives `I` serifs, `zero` slashes 0.
    let plain = featured(&mut e, "Il1 0", 0, "normal", "normal");
    let set = featured(
        &mut e,
        "Il1 0",
        0,
        "normal",
        r#""cv05", "cv08" 1, "zero" on"#,
    );
    assert_eq!(plain.len(), set.len());
    assert_ne!(set[0], plain[0], "I takes cv08's form");
    assert_ne!(set[1], plain[1], "l takes cv05's form");
    assert_eq!(set[2], plain[2], "1 has no form in these features");
    assert_ne!(set[4], plain[4], "0 is slashed");
    assert_eq!(featured(&mut e, "Il1 0", 0, "normal", r#""cv05" 0"#), plain);
    // `tnum` set by `tabular-nums` and turned off by the settings: the
    // settings win, so the figures are proportional again.
    let width = |e: &mut TextEngine, text: &str, settings: &str| {
        let mut s = spec(text, WhiteSpace::Normal);
        s.runs[0].font_variant_numeric = 1;
        s.runs[0].font_features = exact_kernel::style::FontFeatures::parse(settings).unwrap();
        e.measure(&s, AxisOffer::MaxContent).width
    };
    assert_eq!(
        width(&mut e, "111", "normal"),
        width(&mut e, "888", "normal")
    );
    assert!(width(&mut e, "111", r#""tnum" 0"#) < width(&mut e, "888", r#""tnum" 0"#));
    // `common-ligatures` turned off by `"liga" 0`, on DejaVu, which joins fi.
    let mut e = engine(DEJAVU, "DejaVu Sans");
    assert!(featured(&mut e, "fi", 0, "common-ligatures", "normal").len() < 2);
    assert_eq!(
        featured(&mut e, "fi", 0, "common-ligatures", r#""liga" 0, "clig" 0"#).len(),
        2
    );
    // A distinct shape identity: the cache never answers one with the other.
    let a = spec("Il1", WhiteSpace::Normal);
    let mut b = a.clone();
    b.runs[0].font_features = exact_kernel::style::FontFeatures::parse(r#""cv05""#).unwrap();
    assert!(!Rc::ptr_eq(&e.paragraph(&a, None), &e.paragraph(&b, None)));
}

#[test]
fn tabular_nums_is_a_distinct_shape_identity() {
    let mut e = engine(INTER, "Inter");
    let a = spec("1111", WhiteSpace::Normal);
    let mut b = a.clone();
    b.runs[0].font_variant_numeric = 1;
    let pa = e.paragraph(&a, None);
    let pb = e.paragraph(&b, None);
    assert!(!Rc::ptr_eq(&pa, &pb));
    assert_ne!(pa.width, pb.width);
}

#[test]
fn an_inline_background_covers_each_line_fragment_of_its_run() {
    let mut e = engine(INTER, "Inter");
    let mut s = spec("", WhiteSpace::Normal);
    let style = exact_kernel::TextStyle::from_style(&StyleProps::default());
    s.runs = ["plain ", "list_viewport code run", " after"]
        .iter()
        .map(|t| Run::from_style(t, style))
        .collect();
    let p = e.paragraph(&s, Some(150.0));
    assert!(p.layout_runs().count() > 1, "the code run wraps");
    let gray = [242, 242, 247, 255];
    let rects = p.run_backgrounds(&[None, Some(gray), None]);
    assert_eq!(rects.len(), 2, "one rectangle per line fragment: {rects:?}");
    let (ascent, descent, _) = p.source.data.run_metrics[1];
    for ((x, y, w, h), color) in &rects {
        assert_eq!(*color, gray);
        assert!(*w > 0.0 && *x >= 0.0 && x + w <= 150.5);
        assert!(
            (h - (ascent + descent)).abs() < 0.01,
            "the run font's content area"
        );
        assert!(*y >= -0.01);
    }
    assert!(
        rects[1].0 .1 > rects[0].0 .1,
        "second fragment on the next line"
    );
    assert!(rects[0].0 .0 > 1.0, "starts after the plain run");
    assert!(p.run_backgrounds(&[None, None, None]).is_empty());
}

#[test]
fn document_language_replaces_the_shaping_catalog_and_cached_paragraphs() {
    use exact_kernel::TextMeasurer;
    let shared = crate::text::fixtures::shared();
    let mut measurer = super::Measurer(shared.clone());
    let old = shared.borrow().catalog.clone();
    measurer.set_language("ar");
    let engine = shared.borrow();
    assert_eq!(engine.catalog.borrow().locale, "ar");
    assert!(!std::rc::Rc::ptr_eq(&old, &engine.catalog));
    drop(engine);
    measurer.set_language("en");
    assert_eq!(shared.borrow().catalog.borrow().locale, "en");
}

/// The reader diary: a line broken at a soft hyphen shows one (the face's
/// own `-`, its advance part of the line), as Chrome does, and breaks there
/// only if the hyphen fits too; one not chosen stays invisible.
#[test]
fn a_line_broken_at_a_soft_hyphen_shows_the_faces_hyphen() {
    let mut e = engine(INTER, "Inter");
    let dash = e.paragraph(&spec("-", WhiteSpace::Normal), None);
    let dash = dash.layout_runs().next().unwrap().glyphs[0];
    let fits = e
        .paragraph(&spec("an incom-", WhiteSpace::Normal), None)
        .layout_runs()
        .next()
        .unwrap()
        .line_w;
    let s = spec(
        "an extra\u{ad}ordinary incom\u{ad}prehensibly",
        WhiteSpace::Normal,
    );
    let shy = |l: &LayoutRun<'_>, g: &LayoutGlyph| &l.text[g.range()] == "\u{ad}";
    let wide = |e: &mut TextEngine, width: f32| {
        let s = spec("an incom\u{ad}prehensibly", WhiteSpace::Normal);
        let p = e.paragraph(&s, Some(width));
        let first = p.layout_runs().next().unwrap();
        (
            first
                .glyphs
                .last()
                .map(|g| (shy(&first, g), g.glyph_id, g.w)),
            first.line_w,
        )
    };
    let (last, line_w) = wide(&mut e, fits + 0.5);
    assert_eq!(
        last.map(|l| (l.0, l.1)),
        Some((true, dash.glyph_id)),
        "breaks at the soft hyphen and shows `-`"
    );
    assert!(
        (last.unwrap().2 - dash.w).abs() < 1e-3 && (line_w - fits).abs() < 0.01,
        "its advance is the line's"
    );
    let (last, _) = wide(&mut e, fits - 0.5);
    assert_eq!(
        last.map(|l| l.0),
        Some(false),
        "where the hyphen would not fit the word moves whole"
    );
    let p = e.paragraph(&s, Some(1000.0));
    for line in p.layout_runs() {
        for g in line.glyphs.iter().filter(|g| shy(&line, g)) {
            assert_eq!(g.w, 0.0, "an unchosen soft hyphen stays invisible");
        }
    }
    // `hyphens: none` reaches the runs as U+034F (the kernel's): no break there.
    let none = spec("an incom\u{34f}prehensibly", WhiteSpace::Normal);
    let p = e.paragraph(&none, Some(fits + 0.5));
    let first = p.layout_runs().next().unwrap();
    assert!(
        first.glyphs.iter().all(|g| &first.text[g.range()] != "p"),
        "the word moves whole"
    );
}

/// CSS `text-indent`: the first line starts that far in and has that much
/// less room; it counts in max-content and in the first word's min-content.
#[test]
fn text_indent_insets_the_first_line_only() {
    let mut e = engine(INTER, "Inter");
    let mut s = spec("aaa bbb ccc ddd eee fff", WhiteSpace::Normal);
    let plain = e.measure(&s, AxisOffer::MaxContent);
    let word = e.measure(&s, AxisOffer::MinContent);
    s.text_indent = 24.0;
    let indented = e.measure(&s, AxisOffer::MaxContent);
    assert_eq!(indented.width, (plain.width + 24.0).ceil());
    // The widest piece is now the first word with the indent before it.
    let first = e.measure(&spec("aaa", WhiteSpace::Normal), AxisOffer::MaxContent);
    let min = e.measure(&s, AxisOffer::MinContent);
    assert!(
        min.width > word.width && min.width >= first.width - 1.0 + 24.0,
        "{min:?}"
    );
    let p = e.paragraph(&s, Some(100.0));
    let lines: Vec<_> = p.layout_runs().collect();
    assert!(lines.len() >= 2);
    assert_eq!(lines[0].glyphs[0].x, 24.0, "the first line is inset");
    assert_eq!(lines[1].glyphs[0].x, 0.0, "the second is not");
    assert!(
        lines[0].line_w <= 100.0,
        "the indent took room from the line"
    );
    // Under `rtl` the start edge is the right.
    s.direction = exact_kernel::Direction::Rtl;
    s.align = TextAlign::Right;
    let p = e.paragraph(&s, Some(100.0));
    let first = p.layout_runs().next().unwrap();
    let right = first.glyphs.iter().map(|g| g.x + g.w).fold(0.0, f32::max);
    assert!(
        (right - 76.0).abs() < 0.5,
        "rtl first line ends 24 in from the right: {right}"
    );
}

/// LLP 1045 D4: a Markdown list item's lines all start at its level's
/// indent (the browser's `padding-inline-start: 40px` per `<ul>`/`<ol>`),
/// its marker hung before the first, ending at the indent, so ordered
/// numbers right-align as the browser's outside markers do; the measured
/// width is the painted one.
#[test]
fn a_markdown_list_items_lines_start_at_its_indent() {
    let mut e = engine(DEJAVU, "DejaVu Sans");
    let source = "Top\n\n- one two three four five six seven eight\n  - nested\n\n9. nine\n10. ten";
    let s = spec(source, WhiteSpace::PreWrap).markdown(exact_kernel::LineHeight::Normal);
    let p = e.paragraph(&s, Some(200.0));
    // Each visual line: its first glyph's run, where it starts, and where
    // the marker (a hung run) ends.
    let lines: Vec<(String, f32, Option<f32>)> = p
        .layout_runs()
        .filter(|line| !line.glyphs.is_empty())
        .map(|line| {
            let text = |g: &LayoutGlyph| &s.runs[g.run(line.run_base)];
            let marker = line
                .glyphs
                .iter()
                .filter(|g| text(g).hang)
                .map(|g| g.x + g.w)
                .reduce(f32::max);
            let first = line
                .glyphs
                .iter()
                .find(|g| !text(g).hang)
                .map_or(0.0, |g| g.x);
            let from = line
                .glyphs
                .iter()
                .find(|g| !text(g).hang)
                .map_or(0, |g| g.start as usize);
            (line.text[from..].trim().to_string(), first, marker)
        })
        .collect();
    let at = |prefix: &str| {
        lines
            .iter()
            .find(|l| l.0.starts_with(prefix))
            .unwrap_or_else(|| panic!("{prefix}: {lines:?}"))
    };
    assert_eq!(at("Top").1, 0.0);
    let (one, wrapped) = (
        at("one"),
        lines
            .iter()
            .find(|l| l.2.is_none() && l.1 > 0.0 && !l.0.starts_with("one"))
            .unwrap(),
    );
    assert!(
        (one.1 - 40.0).abs() < 0.01 && (one.2.unwrap() - 40.0).abs() < 0.01,
        "{lines:?}"
    );
    assert!(
        (wrapped.1 - 40.0).abs() < 0.01,
        "a wrapped line starts at the indent: {lines:?}"
    );
    let nested = at("nested");
    assert!(
        (nested.1 - 80.0).abs() < 0.01 && (nested.2.unwrap() - 80.0).abs() < 0.01,
        "{lines:?}"
    );
    for number in ["nine", "ten"] {
        let l = at(number);
        assert!(
            (l.1 - 40.0).abs() < 0.01 && (l.2.unwrap() - 40.0).abs() < 0.01,
            "{number}: {lines:?}"
        );
    }
    // Measure answers what paint lays out.
    let measured = e.measure(&s, AxisOffer::Definite(200.0));
    assert_eq!((measured.height, measured.width), (p.height, p.width));
    assert!(p.width <= 200.0, "{}", p.width);
}

#[test]
fn a_wrapped_markdown_heading_resolves_leading_at_its_own_size() {
    use exact_kernel::text::{Markup, Paragraph};
    use exact_kernel::{LineHeight, TextRun, TextStyle};

    let mut engine = engine(DEJAVU, "DejaVu Sans");
    for (line_height, expected) in [
        (LineHeight::Number(1.5), 38.4),
        (LineHeight::Length(24.0), 24.0),
    ] {
        let rows = StyleProps::default().with_rows(|rows| {
            rows.font_size = 16.0;
            rows.line_height = line_height;
        });
        let runs = [TextRun {
            text: "# Heading words that wrap".into(),
            style: TextStyle::from_style(&rows),
            inline: None,
            edges: Default::default(),
            clone_edges: Default::default(),
        }];
        let mut paragraph = Paragraph::from_style(&rows);
        paragraph.markup = Markup::Markdown;
        let spec = Spec::from_request(&TextMeasureRequest {
            atoms: Default::default(),
            runs: &runs,
            paragraph,
            width: AxisOffer::Definite(120.0),
            height: AxisOffer::MaxContent,
            exclusions: &[],
        });
        assert_eq!(spec.runs[0].size, 25.6);
        if matches!(line_height, LineHeight::Length(_)) {
            assert_eq!(spec.runs[0].line_height, Some(expected));
            continue;
        }
        let paragraph = engine.paragraph(&spec, Some(120.0));
        let lines: Vec<_> = paragraph.layout_runs().map(|line| line.line_y).collect();
        assert!(lines.len() > 1);
        let advance = lines[1] - lines[0];
        assert!(
            (advance - expected).abs() < 0.001,
            "{line_height:?}: {advance}"
        );
    }
}

#[test]
fn a_common_character_after_a_cjk_bracket_is_shaped_in_the_brackets_run() {
    // Chrome itemizes a Common character by its Script_Extensions: `「`
    // (Han, Kana, …) after Latin starts a run that `“` joins, so `“` is not
    // kerned with the Latin letter after it (LLP 1085.000 host parity: the
    // mixed paragraph's max-content was 0.97 px narrow). Inter kerns `“A`.
    let mut e = engine(INTER, "Inter");
    let quote = |e: &mut TextEngine, t: &str| {
        let p = e.paragraph(&spec(t, WhiteSpace::Normal), None);
        let run = p.layout_runs().next().unwrap();
        let at = t.find('\u{201c}').unwrap() as u32;
        run.glyphs.iter().find(|g| g.start == at).unwrap().w
    };
    let alone = quote(&mut e, "\u{201c}");
    let kerned = quote(&mut e, "x \u{201c}A");
    assert!(
        kerned < alone - 1.0,
        "Latin keeps its kerning: {kerned} {alone}"
    );
    assert_eq!(quote(&mut e, "x \u{300c}\u{201c}A"), alone);
}

#[test]
fn platform_advances_reach_truncation_and_editing_geometry() {
    let mut engine = engine(INTER, "Inter");
    engine
        .catalog
        .borrow_mut()
        .layout
        .set_advance_measure(Some(Arc::new(|run| {
            Some(parley::RunAdvances {
                glyphs: run
                    .positions
                    .iter()
                    .map(|p| parley::GlyphAdvance {
                        advance: 19.,
                        x_offset: p.x_offset as f32 * run.size / run.units_per_em,
                    })
                    .collect(),
                reattach: Vec::new(),
                space: None,
                hyphen: None,
            })
        })));
    let value = "AAAAA";
    let mut s = spec(value, WhiteSpace::Nowrap);
    let paragraph = engine.paragraph(&s, None);
    let geometry = field::Geometry::new(&paragraph, value, false, 0., 0., None);
    let cursor = field::Cursor {
        offset: 2,
        upstream: false,
    };
    assert_eq!(geometry.caret(cursor).0, 38.);
    assert_eq!(geometry.hit(39., 1.).offset, 2);
    assert_eq!(geometry.highlight(1, 3, None)[0].2, 38.);
    assert_eq!(geometry.underlines(1, 3, 1.)[0].2, 38.);
    let shown = paragraph.ellipsized(58.).unwrap();
    let (_, mark) = cut_line(&shown, 0);
    assert_eq!((mark.x, mark.w), (38., 19.));
    s = spec("AA AA AA", WhiteSpace::Normal);
    s.line_clamp = 1;
    let shown = engine.paragraph(&s, Some(58.));
    let (_, mark) = cut_line(&shown, 0);
    assert_eq!((mark.x, mark.w), (38., 19.));
}

/// A min-content layout that broke no line keeps the max-content answer, as
/// a max-content measure gives it; one that wrapped keeps none.
#[test]
fn a_word_s_min_content_layout_answers_max_content() {
    for (text, white_space, held) in [
        ("word", WhiteSpace::Normal, Some(true)),
        ("two words", WhiteSpace::Normal, Some(false)),
        ("two words", WhiteSpace::Nowrap, Some(true)),
        ("word ", WhiteSpace::PreWrap, None),
    ] {
        let s = spec(text, white_space);
        let mut e = engine(INTER, "Inter");
        e.measure(&s, AxisOffer::MinContent);
        let key = e.paragraphs.identity(&s);
        let answer = e.paragraphs.intrinsic(key, false);
        let max = engine(INTER, "Inter").measure(&s, AxisOffer::MaxContent);
        if let Some(held) = held {
            assert_eq!(answer.is_some(), held, "{text:?}");
        }
        assert!(
            answer.is_none_or(|a| a == max),
            "{text:?}: {answer:?} {max:?}"
        );
    }
}

/// A letter-spacing of -8 runs "iiii" back over the line: the text is wider at min-content
/// than at max-content, and breaks at widths its one max-content line fits. Centred in a
/// column between its two widths it takes its min-content width (CSS Sizing 3 §5.1), and
/// in a row as wide as its max-content line and its first word it is measured there.
#[test]
fn a_line_negative_letter_spacing_runs_back_is_measured_at_each_width() {
    use exact_kernel::{Kernel, NodeType, Offer, Op, PropId, StyleId, StyleValue};
    let text = "WWWW WWWW iiiiiiiiiiiiiiii";
    let spacing = StyleProps::default().with_rows(|rows| {
        rows.font_size = 16.0;
        rows.letter_spacing = -8.0;
    });
    let s = crate::paint::text_spec(&spacing, text);
    let mut e = engine(INTER, "Inter");
    let (min, max) = (
        e.measure(&s, AxisOffer::MinContent),
        e.measure(&s, AxisOffer::MaxContent),
    );
    let first = e.measure(
        &crate::paint::text_spec(&spacing, "WWWW"),
        AxisOffer::MaxContent,
    );
    let width = max.width.max(first.width) + 1.0;
    let wrapped = e.measure(&s, AxisOffer::Definite(width));
    assert!(min.width > max.width && wrapped.height > max.height);
    let lay_out = |box_rows: &[(StyleId, StyleValue)], item: &[(StyleId, StyleValue)]| {
        let style = |id, rows: &[(StyleId, StyleValue)]| {
            let mut patch = StyleProps::default();
            for (row, value) in rows {
                patch.set_dynamic(*row, value).unwrap();
            }
            Op::SetStyle {
                id,
                patch: Box::new(patch),
            }
        };
        let engine = std::rc::Rc::new(RefCell::new(engine(INTER, "Inter")));
        let mut k = Kernel::new(Box::new(Measurer(engine)));
        let ops = [
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: 2,
                node_type: NodeType::Text,
            },
            style(1, box_rows),
            style(2, &[(StyleId::FontSize, StyleValue::Number(16.0))]),
            style(2, &[(StyleId::LetterSpacing, StyleValue::Number(-8.0))]),
            style(2, item),
            Op::SetProp {
                id: 2,
                prop: PropId::Text,
                value: text.into(),
            },
            Op::SetChildren {
                id: 1,
                children: vec![2],
            },
            Op::AttachRoot { id: 1 },
        ];
        k.apply(0, 1, &ops).unwrap();
        k.compute_layout(1, Offer::definite(400.0, 400.0)).unwrap();
        k.node(2).unwrap().frame
    };
    let flex = (StyleId::Display, StyleValue::Text("flex".into()));
    let column = [
        flex.clone(),
        (StyleId::FlexDirection, StyleValue::Text("column".into())),
        (StyleId::AlignItems, StyleValue::Text("center".into())),
        (
            StyleId::Width,
            StyleValue::Number(f64::from(min.width + max.width) / 2.0),
        ),
    ];
    assert_eq!(lay_out(&column, &[]).width, min.width);
    let row = [
        flex,
        (StyleId::AlignItems, StyleValue::Text("flex-start".into())),
        (StyleId::Width, StyleValue::Number(f64::from(width))),
    ];
    let grows = [(StyleId::FlexGrow, StyleValue::Number(1.0))];
    assert_eq!(lay_out(&row, &grows).height, wrapped.height);
}

/// Patch a TrueType font's vertical line gap (`hhea.lineGap`, `OS/2.sTypoLineGap`,
/// and `OS/2.fsSelection` bit 7 `USE_TYPO_METRICS`) with valid table and head checksums.
fn with_line_gap(font: &[u8], hhea_gap: i16, os2_gap: i16, use_typo: bool) -> Vec<u8> {
    fn checksum(buf: &[u8]) -> u32 {
        let mut sum = 0u32;
        for chunk in buf.chunks(4) {
            let mut word = [0u8; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            sum = sum.wrapping_add(u32::from_be_bytes(word));
        }
        sum
    }
    let mut data = font.to_vec();
    let count = u16::from_be_bytes([data[4], data[5]]) as usize;
    let table = |data: &[u8], tag: &[u8; 4]| -> (usize, usize, usize) {
        let rec = (0..count)
            .map(|i| 12 + i * 16)
            .find(|&i| &data[i..i + 4] == tag)
            .unwrap();
        let off = u32::from_be_bytes(data[rec + 8..rec + 12].try_into().unwrap()) as usize;
        let len = u32::from_be_bytes(data[rec + 12..rec + 16].try_into().unwrap()) as usize;
        (rec, off, len)
    };
    let (rec, off, len) = table(&data, b"hhea");
    data[off + 8..off + 10].copy_from_slice(&hhea_gap.to_be_bytes());
    let sum = checksum(&data[off..off + len]);
    data[rec + 4..rec + 8].copy_from_slice(&sum.to_be_bytes());

    let (rec, off, len) = table(&data, b"OS/2");
    let mut fs = u16::from_be_bytes([data[off + 62], data[off + 63]]);
    if use_typo {
        fs |= 1 << 7;
    } else {
        fs &= !(1 << 7);
    }
    data[off + 62..off + 64].copy_from_slice(&fs.to_be_bytes());
    data[off + 72..off + 74].copy_from_slice(&os2_gap.to_be_bytes());
    let sum = checksum(&data[off..off + len]);
    data[rec + 4..rec + 8].copy_from_slice(&sum.to_be_bytes());

    let (rec, off, len) = table(&data, b"head");
    data[off + 8..off + 12].copy_from_slice(&0u32.to_be_bytes());
    let sum = checksum(&data[off..off + len]);
    data[rec + 4..rec + 8].copy_from_slice(&sum.to_be_bytes());
    let adjust = 0xB1B0_AFBAu32.wrapping_sub(checksum(&data));
    data[off + 8..off + 12].copy_from_slice(&adjust.to_be_bytes());
    data
}

/// CSS 2.1 §10.8.1 and CSS Inline 3 §5 (#3701): an explicit `line-height`
/// computes half-leading from `ascent + descent` alone, never the font's
/// `hhea`/`OS/2` line gap. Normal line height includes the gap.
#[test]
fn line_gap_is_excluded_from_explicit_line_height_and_split_in_normal() {
    use exact_kernel::{LineHeight, TextBoxEdge, TextBoxTrim};

    struct GapCase<'a> {
        family: &'a str,
        zero: &'a [u8],
        with_gap: &'a [u8],
        ascent: f32,
        descent: f32,
        gap: f32,
    }
    // DejaVu Sans (`USE_TYPO_METRICS=false`, `hhea.lineGap=450/2048 ≈ 0.22 em`)
    // and Inter (`USE_TYPO_METRICS=true`, `OS/2.sTypoLineGap=620/2816 ≈ 0.22 em`).
    let dejavu_gap = with_line_gap(DEJAVU, 450, 450, false);
    let inter_gap = with_line_gap(INTER, 0, 620, true);
    let cases = [
        GapCase {
            family: "DejaVu Sans",
            zero: DEJAVU,
            with_gap: &dejavu_gap,
            ascent: 100.0 * 1901.0 / 2048.0,
            descent: 100.0 * 483.0 / 2048.0,
            gap: 100.0 * 450.0 / 2048.0,
        },
        GapCase {
            family: "Inter",
            zero: INTER,
            with_gap: &inter_gap,
            ascent: 100.0 * 2728.0 / 2816.0,
            descent: 100.0 * 680.0 / 2816.0,
            gap: 100.0 * 620.0 / 2816.0,
        },
    ];

    for GapCase {
        family,
        zero: zero_bytes,
        with_gap: gap_bytes,
        ascent,
        descent,
        gap,
    } in cases
    {
        let mut zero = TextEngine::from_font_bytes(&[zero_bytes], family);
        let mut with_gap = TextEngine::from_font_bytes(&[gap_bytes], family);

        // Explicit line-heights (positive, negative, and zero half-leading):
        // the gap font matches the zero-gap font bit-for-bit in metrics and pixels.
        for lh in [
            LineHeight::Number(1.2),
            LineHeight::Length(200.0),
            LineHeight::Length(80.0),
            LineHeight::Length(0.0),
        ] {
            let style = StyleProps::default().with_rows(|rows| {
                rows.font_size = 100.0;
                rows.line_height = lh;
            });
            let s = crate::paint::text_spec(&style, "Hxg");
            let p_zero = zero.paragraph(&s, Some(600.0));
            let p_gap = with_gap.paragraph(&s, Some(600.0));
            assert_eq!(
                p_gap.first_baseline.to_bits(),
                p_zero.first_baseline.to_bits(),
                "{family} {lh:?}: baseline {} vs {}",
                p_gap.first_baseline,
                p_zero.first_baseline
            );
            assert_eq!(p_gap.height.to_bits(), p_zero.height.to_bits());
            assert_eq!(p_gap.baselines(), p_zero.baselines());
            assert_eq!(p_gap.line_bottoms(), p_zero.line_bottoms());

            let expected_h = match lh {
                LineHeight::Number(n) => 100.0 * n as f32,
                LineHeight::Length(px) => px,
                LineHeight::Normal => unreachable!(),
            };
            let expected_baseline = ascent + (expected_h - (ascent + descent)) / 2.0;
            assert!(
                (p_gap.first_baseline - expected_baseline).abs() < 1e-3,
                "{family} {lh:?}: {} vs {expected_baseline}",
                p_gap.first_baseline
            );

            // Rendered pixels under `line-height: 1.2` match byte-for-bit.
            if matches!(lh, LineHeight::Number(_)) {
                let palette = [RunPaint {
                    color: [0, 0, 0, 255],
                    source: 0,
                }];
                let mut a = Pixmap::new(300, 160).unwrap();
                let mut b = Pixmap::new(300, 160).unwrap();
                zero.paint(
                    &mut a,
                    &p_zero,
                    &palette,
                    (0.0, 0.0),
                    1.0,
                    Transform::identity(),
                    None,
                );
                with_gap.paint(
                    &mut b,
                    &p_gap,
                    &palette,
                    (0.0, 0.0),
                    1.0,
                    Transform::identity(),
                    None,
                );
                assert!(a.data().iter().any(|&byte| byte != 0));
                assert_eq!(
                    a.data(),
                    b.data(),
                    "{family}: ink position must ignore line gap"
                );
            }
        }

        // Mixed font sizes under one fixed `line-height` keep identical height and baseline.
        let fixed = StyleProps::default().with_rows(|rows| {
            rows.font_size = 20.0;
            rows.line_height = LineHeight::Length(20.0);
        });
        let mut mixed = crate::paint::text_spec(&fixed, "Larger");
        mixed.runs[0].size = 40.0;
        let m_zero = zero.measure(&mixed, AxisOffer::MaxContent);
        let m_gap = with_gap.measure(&mixed, AxisOffer::MaxContent);
        assert_eq!(
            m_gap.height.to_bits(),
            m_zero.height.to_bits(),
            "{family} mixed height"
        );
        assert_eq!(
            m_gap.first_baseline.map(f32::to_bits),
            m_zero.first_baseline.map(f32::to_bits),
            "{family} mixed baseline"
        );

        // Both normal gaps round to 22px, with 11px above the ascent.
        let normal_style = StyleProps::default().with_rows(|rows| {
            rows.font_size = 100.0;
            rows.line_height = LineHeight::Normal;
        });
        let normal_spec = crate::paint::text_spec(&normal_style, "Hxg");
        let p_normal = with_gap.paragraph(&normal_spec, Some(600.0));
        let normal_h = ascent + descent + gap;
        let top_gap = 11.0;
        assert_eq!(p_normal.height, normal_h.ceil(), "{family} normal height");
        assert!(
            (p_normal.first_baseline - (ascent + top_gap)).abs() < 1e-3,
            "{family} normal baseline: {} vs {}",
            p_normal.first_baseline,
            ascent + top_gap
        );
        // The inline background starts below the leading and covers the font's content area.
        let bg = p_normal.run_backgrounds(&[Some([200, 200, 200, 255])]);
        assert_eq!(bg.len(), 1);
        assert!(
            (bg[0].0 .1 - top_gap).abs() < 1e-3,
            "{family} normal bg top: {:?}",
            bg[0].0
        );
        assert!(
            (bg[0].0 .3 - (ascent + descent)).abs() < 1e-3,
            "{family} normal bg height: {:?}",
            bg[0].0
        );

        // Start trim cuts the leading above the ascent.
        let mut trim_start = normal_spec.clone();
        trim_start.text_box_trim = TextBoxTrim::TrimStart;
        trim_start.text_box_edge = TextBoxEdge::Text;
        let m_start = with_gap.measure(&trim_start, AxisOffer::Definite(600.0));
        assert!(
            (m_start.first_baseline.unwrap() - ascent).abs() < 1e-3,
            "{family} trim-start baseline: {m_start:?}"
        );
        assert!(
            (p_normal.height - m_start.height - top_gap).abs() < 1e-3,
            "{family} trim-start cut: {} -> {}",
            p_normal.height,
            m_start.height
        );

        // `strut_font()` returns the font's ascent and descent without the line gap.
        let (sa, sd) = p_normal.strut_font();
        assert!((sa - ascent).abs() < 1e-3 && (sd - descent).abs() < 1e-3);

        // Text flowed around shapes uses the same line box.
        let flow_style = StyleProps::default().with_rows(|rows| {
            rows.font_size = 100.0;
            rows.line_height = LineHeight::Number(1.2);
        });
        let flow_spec = crate::paint::text_spec(&flow_style, "Hxg");
        let shapes = [exact_textflow::FlowShape::Circle {
            cx: 550.0,
            cy: 60.0,
            r: 20.0,
        }];
        let f_zero = zero.paragraph_flow(&flow_spec, 600.0, &shapes, None);
        let f_gap = with_gap.paragraph_flow(&flow_spec, 600.0, &shapes, None);
        assert_eq!(
            f_gap.first_baseline.to_bits(),
            f_zero.first_baseline.to_bits()
        );
        assert_eq!(
            f_gap.flow_line_height().to_bits(),
            f_zero.flow_line_height().to_bits()
        );
    }

    // Only normal line height uses the fallback glyph's own font metrics.
    const ARABIC: &[u8] = include_bytes!("../../tests/fonts/NotoSansArabic.ttf");
    let arabic_gap = with_line_gap(ARABIC, 250, 250, false);
    let mut fb_zero = TextEngine::from_font_bytes(&[INTER, ARABIC], "Inter");
    let mut fb_gap = TextEngine::from_font_bytes(&[INTER, &arabic_gap], "Inter");
    let explicit = StyleProps::default().with_rows(|rows| {
        rows.font_size = 100.0;
        rows.line_height = LineHeight::Number(1.2);
    });
    let explicit_spec = crate::paint::text_spec(&explicit, "A بيت");
    assert_eq!(
        fb_gap.measure(&explicit_spec, AxisOffer::MaxContent),
        fb_zero.measure(&explicit_spec, AxisOffer::MaxContent)
    );
    let normal = StyleProps::default().with_rows(|rows| {
        rows.font_size = 100.0;
        rows.line_height = LineHeight::Normal;
    });
    let normal_spec = crate::paint::text_spec(&normal, "A بيت");
    let fb_normal = fb_gap.paragraph(&normal_spec, Some(600.0));
    // Noto Sans Arabic has a 25px gap. 12px go above ascent and 13px below descent.
    let expected_above = 100.0 * 1374.0 / 1000.0 + 12.0;
    let expected_height = (100.0 * (1374.0 + 738.0 + 250.0) / 1000.0_f32).ceil();
    assert!(
        (fb_normal.first_baseline - expected_above).abs() < 1e-3,
        "fallback normal baseline: {} vs {expected_above}",
        fb_normal.first_baseline
    );
    assert_eq!(fb_normal.height, expected_height, "fallback normal height");

    // Negative `hhea.lineGap` is clamped to zero, matching Chrome.
    let dejavu_neg = with_line_gap(DEJAVU, -200, -200, false);
    let mut zero = TextEngine::from_font_bytes(&[DEJAVU], "DejaVu Sans");
    let mut neg = TextEngine::from_font_bytes(&[&dejavu_neg], "DejaVu Sans");
    let style = StyleProps::default().with_rows(|rows| {
        rows.font_size = 100.0;
        rows.line_height = LineHeight::Normal;
    });
    let s = crate::paint::text_spec(&style, "Hxg");
    assert_eq!(
        neg.measure(&s, AxisOffer::MaxContent),
        zero.measure(&s, AxisOffer::MaxContent)
    );
}

#[test]
fn normal_line_gap_keeps_the_odd_pixel_below_the_baseline() {
    let gap = with_line_gap(DEJAVU, 371, 371, false);
    let mut engine = TextEngine::from_font_bytes(&[&gap], "DejaVu Sans");
    let style = StyleProps::default().with_rows(|rows| rows.font_size = 8.0);
    let p = engine.paragraph(&crate::paint::text_spec(&style, "Hxg"), None);
    // Chromium 159 places this 1.45px gap below the baseline at row 7.
    assert_eq!(p.first_baseline.floor(), 7.0);
}

#[test]
fn short_line_height_can_cancel_large_font_extents() {
    use exact_kernel::LineHeight;

    let mut dejavu = TextEngine::from_font_bytes(&[DEJAVU], "DejaVu Sans");
    for (font_size, lh) in [(8192.0, 0.12), (6000.0, 0.11), (20_000.0, 1.2)] {
        let style = StyleProps::default().with_rows(|rows| {
            rows.font_size = font_size;
            rows.line_height = LineHeight::Length(lh);
        });
        let p = dejavu.paragraph(&crate::paint::text_spec(&style, "Hxg"), None);
        assert!(p.first_baseline.is_finite(), "{font_size}/{lh}: baseline");
        assert!(
            (p.height - lh).abs() <= f32::EPSILON * font_size,
            "{font_size}/{lh}: height {}",
            p.height
        );
    }
}

#[test]
fn overflowing_line_height_uses_the_font_content_area() {
    use exact_kernel::LineHeight;

    let gap = with_line_gap(DEJAVU, 450, 450, false);
    let mut engine = TextEngine::from_font_bytes(&[&gap], "DejaVu Sans");
    let style = StyleProps::default().with_rows(|rows| {
        rows.font_size = 16.0;
        rows.line_height = LineHeight::Number(f64::from(1e38_f32));
    });
    assert!(style.line_height.is_valid());
    let s = crate::paint::text_spec(&style, "Hxg");
    assert_eq!(s.strut.line_height, Some(f32::INFINITY));
    let p = engine.paragraph(&s, None);
    let ascent = 16.0 * 1901.0 / 2048.0;
    let descent = 16.0 * 483.0 / 2048.0;
    assert_eq!(p.first_baseline, ascent);
    assert_eq!(p.height, ascent + descent);
    assert_eq!(p.line_bottoms(), &[p.height]);

    let style = style.with_rows(|rows| rows.line_height = LineHeight::Length(f32::MAX));
    let p = engine.paragraph(&crate::paint::text_spec(&style, "Hxg"), None);
    assert!(p.first_baseline.is_finite());
    assert_eq!(p.height, f32::MAX);
}

#[test]
fn plain_paragraph_control_characters_match_chrome_and_textflow() {
    let mut e = engine(DEJAVU, "DejaVu Sans");
    let line_count = |e: &mut TextEngine, text: &str, ws: WhiteSpace, width: Option<f32>| {
        e.paragraph(&spec(text, ws), width).lines().lines.len()
    };
    let plain_w = e
        .paragraph(&spec("aaabbb", WhiteSpace::PreWrap), None)
        .width;
    let plain_glyphs = e
        .paragraph(&spec("aaabbb", WhiteSpace::PreWrap), None)
        .lines()
        .glyphs
        .len();

    // 1. Preserved CR and FF have zero advance, zero glyphs, and open no break.
    for control in ['\r', '\u{c}'] {
        let joined = format!("aaa{control}bbb");
        for ws in [WhiteSpace::PreWrap, WhiteSpace::Pre] {
            let p = e.paragraph(&spec(&joined, ws), Some(0.0));
            assert_eq!(p.lines().lines.len(), 1, "{ws:?} {control:?}");
            assert!(
                (p.width - plain_w).abs() < 0.01,
                "{ws:?} {control:?}: {} vs {plain_w}",
                p.width
            );
            assert_eq!(
                p.lines().glyphs.len(),
                plain_glyphs,
                "{ws:?} {control:?} must emit no glyph"
            );
            let min = e.measure(&spec(&joined, ws), AxisOffer::MinContent);
            let max = e.measure(&spec(&joined, ws), AxisOffer::MaxContent);
            assert!((min.width - plain_w).abs() < 0.01, "{ws:?} {control:?}");
            assert!((max.width - plain_w).abs() < 0.01, "{ws:?} {control:?}");
        }
        // Beside preserved spaces, trailing ignored controls hang with spaces.
        assert_eq!(
            line_count(
                &mut e,
                &format!("aaa {control}bbb"),
                WhiteSpace::PreWrap,
                Some(0.0)
            ),
            2
        );
        assert_eq!(
            line_count(
                &mut e,
                &format!("aaa {control} bbb"),
                WhiteSpace::PreWrap,
                Some(0.0)
            ),
            2
        );
        assert_eq!(
            line_count(
                &mut e,
                &format!("aaa {control}"),
                WhiteSpace::PreWrap,
                Some(0.0)
            ),
            1
        );
        let spaced = e.paragraph(
            &spec(&format!("aaa {control} bbb"), WhiteSpace::PreWrap),
            Some(0.0),
        );
        let aaa_w = e
            .paragraph(&spec("aaa", WhiteSpace::PreWrap), None)
            .lines()
            .lines[0]
            .w;
        assert!(
            (spaced.lines().lines[0].w - aaa_w).abs() < 0.01,
            "hanging spaces around preserved {control:?} do not add to line width: got {} vs {aaa_w}",
            spaced.lines().lines[0].w,
        );
    }

    // 2. Collapsed CR acts as a space; collapsed FF and VT in any mode open no break.
    for ws in [WhiteSpace::Normal, WhiteSpace::PreLine] {
        assert_eq!(line_count(&mut e, "aaa\rbbb", ws, Some(0.0)), 2, "{ws:?}");
        assert_eq!(
            line_count(&mut e, "aaa\u{c}bbb", ws, Some(0.0)),
            1,
            "{ws:?}"
        );
        assert_eq!(
            line_count(&mut e, "aaa\u{b}bbb", ws, Some(0.0)),
            1,
            "{ws:?}"
        );
    }
    assert_eq!(
        line_count(&mut e, "aaa\u{b}bbb", WhiteSpace::PreWrap, Some(0.0)),
        1
    );

    // 3. NEL, U+2028, and U+2029 are soft-break opportunities, never forced breaks.
    for sep in ['\u{85}', '\u{2028}', '\u{2029}'] {
        let text = format!("aaa{sep}bbb");
        assert_eq!(
            line_count(&mut e, &text, WhiteSpace::Pre, Some(0.0)),
            1,
            "Pre must not break at {sep:?}"
        );
        for ws in [WhiteSpace::Normal, WhiteSpace::PreLine, WhiteSpace::PreWrap] {
            assert_eq!(
                line_count(&mut e, &text, ws, Some(500.0)),
                1,
                "{ws:?} wide must not force break at {sep:?}"
            );
            assert_eq!(
                line_count(&mut e, &text, ws, Some(0.0)),
                2,
                "{ws:?} narrow wraps after {sep:?}"
            );
        }
    }

    // 4. U+001C..=U+001E are not paragraph breaks.
    for sep in ['\u{1c}', '\u{1d}', '\u{1e}'] {
        let text = format!("aaa{sep}bbb");
        for ws in [WhiteSpace::Normal, WhiteSpace::Pre, WhiteSpace::PreWrap] {
            assert_eq!(
                line_count(&mut e, &text, ws, Some(500.0)),
                1,
                "{ws:?} must not force break at {sep:?}"
            );
        }
    }
}
