//! The metric table's switch (LLP 1115.002 D6), thrown: a binary of its
//! own, because the column is the process's and every other test of the
//! kernel reads a metric in the web's. One test, so nothing here reads a
//! metric while the switch is moving.
use exact_kernel::style::metrics::{self, Column};
use exact_kernel::style::relative::{text_style, text_style_size};
use exact_kernel::style::{roles, Color, StyleValue};
use exact_kernel::{Appearance, ColorValue, Dimension, StyleId, StyleProps};

/// One sheet, read on each platform: a row given a metric's name holds the
/// value of the column its host said, and a metric with no row on a
/// platform leaves the row unset there.
#[test]
fn a_host_that_says_its_platform_reads_that_platforms_column() {
    let sheet = [
        (StyleId::MinHeight, "row-min-height"),
        (StyleId::PaddingTop, "row-padding-block"),
        (StyleId::MaxWidth, "section-max-width"),
        (StyleId::BackgroundColor, "card-fill"),
        (StyleId::BorderColorBottom, "separator"),
        (StyleId::TextColor, "destructive-color"),
        (StyleId::Appearance, "button-appearance"),
        (StyleId::TextAlign, "field-align"),
    ];
    let read = || {
        let mut style = StyleProps::default();
        for (row, name) in sheet {
            let name = StyleValue::Text(format!("-exact-grouped-{name}").into());
            style.set_dynamic(row, &name).unwrap();
        }
        style
    };
    let role = |name: &str| ColorValue::Role(roles::role(name).unwrap());
    let pair = |light, dark| ColorValue::LightDark(Color(light), Color(dark));

    assert_eq!(
        metrics::column(),
        Column::Web,
        "a process starts on the web's"
    );
    let web = read();
    assert_eq!(web.min_height, Dimension::Points(52.0));
    assert_eq!(
        web.padding_top,
        Dimension::Points(15.0),
        "a list cell's content margins, where the row's author writes none"
    );
    assert!(!web.mask.has(StyleId::MaxWidth));
    assert!(!web.mask.has(StyleId::TextAlign));
    assert_eq!(web.background_color, Some(pair(0xffff_ffff, 0x1c1c_1eff)));
    assert_eq!(web.text_color, role("-exact-system-red"));
    assert_eq!(web.appearance, Appearance::None);

    metrics::set_column(Column::Mac);
    assert_eq!(metrics::column(), Column::Mac);
    let mac = read();
    assert_eq!(mac.min_height, Dimension::Points(36.0));
    assert_eq!(mac.padding_top, Dimension::Points(10.0));
    assert_eq!(mac.max_width, Dimension::Points(744.0));
    let card = mac.background_color.unwrap();
    assert_eq!(card.fallback(), pair(0xf9f9_f9ff, 0x2727_27ff));
    let ColorValue::Platform(id) = card else {
        panic!("the host needs the card surface identity")
    };
    assert_eq!(
        roles::platform(id).unwrap().macos.as_deref(),
        Some("exactGroupedCardColor")
    );
    assert_eq!(
        mac.border_color_bottom,
        Some(pair(0xefef_efff, 0x3333_33ff))
    );
    assert_eq!(mac.text_color, role("-exact-label"));
    assert_eq!(mac.appearance, Appearance::Auto);
    assert!(mac.mask.has(StyleId::TextAlign));
    assert!(
        mac.relative.is_empty(),
        "each is a value, read once: nothing to resolve again"
    );

    let card = roles::role("-exact-secondary-grouped-background").unwrap();
    let separator = roles::role("-exact-separator").unwrap();
    let card_theme = pair(0xffe0_b0ff, 0x4422_00ff);
    let separator_theme = pair(0xff00_00ff, 0xff55_55ff);
    roles::set_overrides(vec![(card, card_theme)]);
    let card_only = read();
    assert_eq!(
        card_only.background_color.map(ColorValue::themed),
        Some(card_theme)
    );
    assert_eq!(card_only.border_color_bottom, mac.border_color_bottom);
    roles::set_overrides(vec![(separator, separator_theme)]);
    let separator_only = read();
    assert_eq!(separator_only.background_color, mac.background_color);
    assert_eq!(
        separator_only.border_color_bottom.map(ColorValue::themed),
        Some(separator_theme)
    );
    roles::set_overrides(vec![(card, card_theme), (separator, separator_theme)]);
    let mut themed = read();
    assert_eq!(
        (
            themed.background_color.map(ColorValue::themed),
            themed.border_color_bottom.map(ColorValue::themed)
        ),
        (Some(card_theme), Some(separator_theme)),
        "the Mac's compiler-owned surfaces follow the replaced roles"
    );
    themed
        .set_dynamic(
            StyleId::BackgroundColor,
            &StyleValue::Text("#123456".into()),
        )
        .unwrap();
    assert_eq!(
        themed.background_color,
        Some(ColorValue::Fixed(Color(0x1234_56ff)))
    );
    roles::set_overrides(Vec::new());
    let restored = read();
    assert_eq!(restored.background_color, mac.background_color);
    assert_eq!(restored.border_color_bottom, mac.border_color_bottom);

    // On `Column::Mac`, switching an unsized checkbox under a 30pt parent to
    // `-exact-control-size="medium"` changes its computed font from 30pt to
    // AppKit's 13pt regular control font (so `mark_key` changes even though
    // `control_size` stays `Medium` and AppKit's size stays 19x19). Re-reporting
    // `(19, 19)` migrates `mark_reports` so a second `medium` checkbox lays out
    // at 19x19 instead of falling back to 13x13.
    {
        use exact_kernel::{
            ButtonFonts, ControlFont, ControlTextStyles, Env, FontStyle, Kernel, NodeType, Offer,
            Op, PropId, PropValue,
        };
        let font = |size: f32| ControlFont {
            family: "SF".into(),
            family_id: 1,
            size,
            weight: 400,
            style: FontStyle::Normal,
        };
        let mut kernel = Kernel::with_monospace();
        kernel
            .set_env(Env {
                control_text_styles: Some(ControlTextStyles {
                    field: font(13.0),
                    textarea: font(13.0),
                    button: font(13.0),
                }),
                field_fonts: Some(ButtonFonts {
                    mini: Some(font(9.0)),
                    small: Some(font(11.0)),
                    medium: Some(font(13.0)),
                    large: Some(font(13.0)),
                }),
                ..Env::default()
            })
            .unwrap();
        let mut root_style = StyleProps::default();
        root_style
            .set_dynamic(StyleId::Display, &StyleValue::Text("flex".into()))
            .unwrap();
        root_style
            .set_dynamic(StyleId::AlignItems, &StyleValue::Text("flex-start".into()))
            .unwrap();
        root_style
            .set_dynamic(StyleId::Width, &StyleValue::Text("400px".into()))
            .unwrap();
        root_style
            .set_dynamic(StyleId::FontSize, &StyleValue::Number(30.0))
            .unwrap();
        let mut medium_style = StyleProps::default();
        medium_style
            .set_dynamic(StyleId::ControlSize, &StyleValue::Text("medium".into()))
            .unwrap();
        let offer = Offer::definite(400.0, 600.0);
        kernel
            .apply(
                0,
                1,
                &[
                    Op::CreateView {
                        id: 1,
                        node_type: NodeType::View,
                    },
                    Op::SetStyle {
                        id: 1,
                        patch: Box::new(root_style),
                    },
                    Op::CreateView {
                        id: 2,
                        node_type: NodeType::Control,
                    },
                    Op::SetProp {
                        id: 2,
                        prop: PropId::Type,
                        value: PropValue::Str("checkbox".into()),
                    },
                    Op::SetChildren {
                        id: 1,
                        children: vec![2],
                    },
                    Op::AttachRoot { id: 1 },
                ],
            )
            .unwrap();
        kernel.compute_layout(1, offer).unwrap();
        kernel.set_intrinsic_size(2, Some((19.0, 19.0))).unwrap();
        kernel.compute_layout(1, offer).unwrap();
        kernel
            .apply(
                1,
                2,
                &[Op::SetStyle {
                    id: 2,
                    patch: Box::new(medium_style.clone()),
                }],
            )
            .unwrap();
        assert!(
            kernel.set_intrinsic_size(2, Some((19.0, 19.0))).unwrap(),
            "re-reporting after computed font-size change migrates macOS mark key"
        );
        kernel
            .apply(
                2,
                3,
                &[
                    Op::CreateView {
                        id: 3,
                        node_type: NodeType::Control,
                    },
                    Op::SetProp {
                        id: 3,
                        prop: PropId::Type,
                        value: PropValue::Str("checkbox".into()),
                    },
                    Op::SetStyle {
                        id: 3,
                        patch: Box::new(medium_style),
                    },
                    Op::SetChildren {
                        id: 1,
                        children: vec![2, 3],
                    },
                ],
            )
            .unwrap();
        kernel.compute_layout(1, offer).unwrap();
        let f3 = kernel.node(3).unwrap().frame;
        assert_eq!(
            (f3.width, f3.height),
            (19.0, 19.0),
            "second medium macOS checkbox shares migrated 19x19 mark measurement on first layout"
        );
    }

    // iOS matches the web except for `grouped-row-min-height`, which follows
    // UIKit's Dynamic Type minimum height ramp (LLP 1084 §2).
    metrics::set_column(Column::Ios);
    let ios = read();
    assert_eq!(
        ios.relative.get(StyleId::MinHeight),
        exact_kernel::style::relative::parse("-exact-list-row-min-height")
    );
    assert_eq!(ios.background_color, web.background_color);
    assert_eq!(ios.text_color, web.text_color);
    assert_eq!(ios.appearance, web.appearance);
    assert_eq!(ios.mask, web.mask);

    // UIKit marks (`checkbox`, `radio`, `switch`) ignore `-exact-control-size`
    // (LLP 1069.011.001 D8), so all sizes share one mark-measurement key on
    // `Column::Ios`: changing a measured checkbox from `small` to `large`
    // without re-reporting its unchanged 22x22 size keeps `(22, 22)` for newly
    // mounted `large` and unsized checkboxes on their first layout.
    {
        use exact_kernel::{Kernel, NodeType, Offer, Op, PropId, PropValue};
        let cs_style = |size: &str| {
            let mut s = StyleProps::default();
            s.set_dynamic(StyleId::ControlSize, &StyleValue::Text(size.into()))
                .unwrap();
            s
        };
        let mut root_style = StyleProps::default();
        root_style
            .set_dynamic(StyleId::Display, &StyleValue::Text("flex".into()))
            .unwrap();
        root_style
            .set_dynamic(StyleId::AlignItems, &StyleValue::Text("flex-start".into()))
            .unwrap();
        root_style
            .set_dynamic(StyleId::Width, &StyleValue::Text("400px".into()))
            .unwrap();
        let mut kernel = Kernel::with_monospace();
        let offer = Offer::definite(400.0, 600.0);
        kernel
            .apply(
                0,
                1,
                &[
                    Op::CreateView {
                        id: 1,
                        node_type: NodeType::View,
                    },
                    Op::SetStyle {
                        id: 1,
                        patch: Box::new(root_style),
                    },
                    Op::CreateView {
                        id: 2,
                        node_type: NodeType::Control,
                    },
                    Op::SetProp {
                        id: 2,
                        prop: PropId::Type,
                        value: PropValue::Str("checkbox".into()),
                    },
                    Op::SetStyle {
                        id: 2,
                        patch: Box::new(cs_style("small")),
                    },
                    Op::SetChildren {
                        id: 1,
                        children: vec![2],
                    },
                    Op::AttachRoot { id: 1 },
                ],
            )
            .unwrap();
        kernel.compute_layout(1, offer).unwrap();
        kernel.set_intrinsic_size(2, Some((22.0, 22.0))).unwrap();
        kernel.compute_layout(1, offer).unwrap();
        // Switch checkbox 2 from small to large (UIKit keeps 22x22, so no new report),
        // then add checkbox 3 (`large`) and checkbox 4 (unsized).
        kernel
            .apply(
                1,
                2,
                &[
                    Op::SetStyle {
                        id: 2,
                        patch: Box::new(cs_style("large")),
                    },
                    Op::CreateView {
                        id: 3,
                        node_type: NodeType::Control,
                    },
                    Op::SetProp {
                        id: 3,
                        prop: PropId::Type,
                        value: PropValue::Str("checkbox".into()),
                    },
                    Op::SetStyle {
                        id: 3,
                        patch: Box::new(cs_style("large")),
                    },
                    Op::CreateView {
                        id: 4,
                        node_type: NodeType::Control,
                    },
                    Op::SetProp {
                        id: 4,
                        prop: PropId::Type,
                        value: PropValue::Str("checkbox".into()),
                    },
                    Op::SetChildren {
                        id: 1,
                        children: vec![2, 3, 4],
                    },
                ],
            )
            .unwrap();
        kernel.compute_layout(1, offer).unwrap();
        let f3 = kernel.node(3).unwrap().frame;
        let f4 = kernel.node(4).unwrap().frame;
        assert_eq!(
            (f3.width, f3.height),
            (22.0, 22.0),
            "new large checkbox on iOS must share the measured 22x22 mark size on first layout"
        );
        assert_eq!(
            (f4.width, f4.height),
            (22.0, 22.0),
            "new unsized checkbox on iOS must share the measured 22x22 mark size on first layout"
        );
    }

    roles::set_overrides(vec![(card, card_theme), (separator, separator_theme)]);
    for column in [Column::Ios, Column::Web] {
        metrics::set_column(column);
        let unchanged = read();
        assert_eq!(unchanged.background_color, web.background_color);
        assert_eq!(unchanged.border_color_bottom, web.border_color_bottom);
    }
    // The neutral look's card is the page's own ground, edged (LLP 1115.000
    // D4.16), whatever a theme does to the grouped card's role.
    metrics::set_column(Column::Neutral);
    let neutral = read();
    assert_eq!(neutral.background_color, Some(role("-exact-background")));
    assert_eq!(neutral.border_color_bottom, web.border_color_bottom);
    roles::set_overrides(Vec::new());

    metrics::set_column(Column::Material);
    let body = text_style("-exact-body").unwrap();
    let root = 3e37;
    assert_eq!(text_style_size(body, root), root);

    metrics::set_column(Column::Web);
}
