//! A node's `:hover` and `:focus-visible` looks for the Swift presenter
//! (LLP 1121 D8, stage 8 B2): carried in its style dictionary, which the
//! presenter compares, and composes over the base on its own tracking.

use crate::style::{num, style_json_rows};
use exact_kernel::{ColorValue, Env, NodeRef, StyleId, StyleMask};

/// The pressed paint's rows (LLP 1061 D7), `:active`'s absolute opacity
/// (LLP 1121 D8) among them: a cleared one is no pressed look.
pub(crate) fn press_paint_rows() -> StyleMask {
    use StyleId::{
        PressBackgroundColor, PressColor, PressOpacity, PressOpacityTo, PressTranslate,
        PressTranslatePercent,
    };
    [
        PressTranslate,
        PressTranslatePercent,
        PressOpacity,
        PressOpacityTo,
        PressBackgroundColor,
        PressColor,
    ]
    .into_iter()
    .fold(StyleMask::EMPTY, |m, id| m.union(StyleMask::of(id)))
}

/// Whether the host may paint `property` over `node`'s own: a press's
/// paint, or a look naming it (set or cleared).
pub(crate) fn paints_over(node: &NodeRef<'_>, property: exact_motion::Property) -> bool {
    use exact_motion::Property as P;
    use StyleId::*;
    let (rows, row): (&[StyleId], _) = match property {
        P::Opacity => (&[PressOpacity, PressOpacityTo], Opacity),
        P::BackgroundColor => (&[PressBackgroundColor], BackgroundColor),
        P::Color => (&[PressColor], TextColor),
        _ => return false,
    };
    rows.iter().any(|r| node.style.mask.has(*r))
        || node
            .looks()
            .iter()
            .any(|(_, l)| l.mask.union(l.written).has(row))
}

/// Append `"looks":{…}` to `out` when `node` carries `:hover` or
/// `:focus-visible` looks, setting `*first = false` when written.
pub(crate) fn push_looks(
    out: &mut String,
    first: &mut bool,
    node: &NodeRef<'_>,
    env: &Env,
    current: ColorValue,
) {
    use StyleId::*;
    let node_looks = node.looks();
    if node_looks.is_empty() {
        return;
    }
    let font_size = node.computed_row(StyleId::FontSize, |s| s.font_size);
    let mut looks = serde_json::Map::new();
    for (state, look) in node_looks {
        let mut look = look.env_resolved(env).into_owned();
        look.rare.text_decoration_thickness =
            crate::style::thickness_of_font(look.rare.text_decoration_thickness, font_size);
        // A side it clears is CSS's initial `currentcolor`, the node's colour.
        for id in [
            BorderColorTop,
            BorderColorRight,
            BorderColorBottom,
            BorderColorLeft,
        ] {
            if look.written.has(id) && !look.mask.has(id) {
                look.mask.set(id);
            }
        }
        let mask = look.mask;
        let ink = if mask.has(TextColor) {
            look.text_color
        } else {
            current
        };
        let own = |id, c: Option<ColorValue>| {
            if mask.has(id) {
                Some(c.unwrap_or(ink))
            } else {
                c
            }
        };
        look.background_color = own(BackgroundColor, look.background_color);
        look.border_color_top = own(BorderColorTop, look.border_color_top);
        look.border_color_right = own(BorderColorRight, look.border_color_right);
        look.border_color_bottom = own(BorderColorBottom, look.border_color_bottom);
        look.border_color_left = own(BorderColorLeft, look.border_color_left);
        // Keep `outline_color: currentcolor` as `"currentcolor"` so Swift resolves it from
        // the presented `text_color` after composing `:hover`, `:focus-visible`, and `:active`.
        let (rows, _) = style_json_rows(&look, Some(env), StyleMask::EMPTY);
        let Ok(serde_json::Value::Object(mut rows)) = serde_json::from_str(&rows) else {
            continue;
        };
        rows.remove("written");
        for id in look.mask.union(look.written).iter() {
            let name = id.name();
            if id == Opacity {
                let opacity = if look.mask.has(Opacity) {
                    look.opacity
                } else {
                    1.0
                };
                rows.insert(
                    name.into(),
                    serde_json::from_str(&num(opacity)).unwrap_or_default(),
                );
            } else {
                rows.entry(name).or_insert(serde_json::Value::Null);
            }
        }
        if rows.is_empty() {
            continue;
        }
        let name = match *state {
            exact_kernel::LOOK_HOVER => "hover",
            _ => "focus_visible",
        };
        looks.insert(name.into(), rows.into());
    }
    if looks.is_empty() {
        return;
    }
    if !*first {
        out.push(',');
    }
    *first = false;
    let _ = std::fmt::Write::write_fmt(
        out,
        format_args!("\"looks\":{}", serde_json::Value::Object(looks)),
    );
}

#[cfg(test)]
mod tests {
    use crate::style::style_json_for;
    use exact_kernel::Env;
    use exact_kernel::{Kernel, MonospaceMeasurer, NodeType, Op, StyleId, StyleProps, StyleValue};
    use exact_kernel::{LOOK_FOCUS_VISIBLE, LOOK_HOVER};

    /// A node's looks cross in its style as one `looks` object by state,
    /// colours in their pair or role form, opacity a number; a node with
    /// none sends no key.
    #[test]
    fn a_nodes_looks_cross_in_its_style() {
        let mut kernel = Kernel::new(Box::new(MonospaceMeasurer::default()));
        let mut focus = StyleProps::default();
        let fill = StyleValue::Text("light-dark(#ffffff, #000000)".into());
        focus.set_dynamic(StyleId::BackgroundColor, &fill).unwrap();
        focus
            .set_dynamic(StyleId::Opacity, &StyleValue::Number(0.5))
            .unwrap();
        let mut hover = StyleProps::default();
        let red = StyleValue::Text("-exact-system-red".into());
        hover.set_dynamic(StyleId::BorderColorTop, &red).unwrap();
        let view = NodeType::View;
        let ops = vec![
            Op::CreateView {
                id: 1,
                node_type: view,
            },
            Op::CreateView {
                id: 2,
                node_type: view,
            },
            Op::SetLooks {
                id: 1,
                looks: vec![(LOOK_HOVER, hover), (LOOK_FOCUS_VISIBLE, focus)],
            },
            Op::SetChildren {
                id: 1,
                children: vec![2],
            },
        ];
        kernel.apply(0, 1, &ops).unwrap();
        let json = |id: u32| -> serde_json::Value {
            serde_json::from_str(&style_json_for(&kernel.node(id).unwrap(), &Env::default()).0)
                .unwrap()
        };
        let looks = &json(1)["looks"];
        let pair = serde_json::json!([[255, 255, 255, 255], [0, 0, 0, 255]]);
        assert_eq!(looks["focus_visible"]["background_color"], pair, "{looks}");
        assert_eq!(looks["focus_visible"]["opacity"], 0.5);
        assert_eq!(
            looks["hover"]["border_color_top"]["sys"], "systemRedColor",
            "{looks}"
        );
        assert!(json(2).get("looks").is_none());
    }

    /// A look's `currentcolor` is the node's colour, and a row it clears
    /// crosses as null (an opacity as 1), so the base's goes.
    #[test]
    fn a_looks_current_colour_and_its_clears_cross() {
        let mut kernel = Kernel::new(Box::new(MonospaceMeasurer::default()));
        let mut base = StyleProps::default();
        base.set_dynamic(StyleId::TextColor, &StyleValue::Text("#ff0000".into()))
            .unwrap();
        let mut hover = StyleProps::default();
        let current = StyleValue::Text("currentcolor".into());
        hover
            .set_dynamic(StyleId::BackgroundColor, &current)
            .unwrap();
        hover
            .set_dynamic(StyleId::BoxShadow, &StyleValue::Text("none".into()))
            .unwrap();
        hover.written.set(StyleId::Opacity);
        hover.written.set(StyleId::BorderColorTop);
        let ops = vec![
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::SetStyle {
                id: 1,
                patch: Box::new(base),
            },
            Op::SetLooks {
                id: 1,
                looks: vec![(LOOK_HOVER, hover)],
            },
        ];
        kernel.apply(0, 1, &ops).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&style_json_for(&kernel.node(1).unwrap(), &Env::default()).0)
                .unwrap();
        let hover = &json["looks"]["hover"];
        assert_eq!(
            hover["background_color"],
            serde_json::json!([255, 0, 0, 255]),
            "{hover}"
        );
        assert!(
            hover.get("box_shadow").is_some_and(|v| v.is_null()),
            "{hover}"
        );
        assert_eq!(hover["opacity"], 1, "{hover}");
        assert_eq!(
            hover["border_color_top"],
            serde_json::json!([255, 0, 0, 255]),
            "a cleared side is currentcolor: {hover}"
        );
    }

    /// A look's `color` crosses as its `text_color`, a scheme pair as the
    /// style's own is, which the presenter lends the subtree.
    #[test]
    fn a_looks_colour_crosses_as_its_text_colour() {
        let mut kernel = Kernel::new(Box::new(MonospaceMeasurer::default()));
        let mut hover = StyleProps::default();
        let ink = StyleValue::Text("light-dark(#222222, #e2e2e2)".into());
        hover.set_dynamic(StyleId::TextColor, &ink).unwrap();
        let ops = vec![
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::SetLooks {
                id: 1,
                looks: vec![(LOOK_HOVER, hover)],
            },
        ];
        kernel.apply(0, 1, &ops).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&style_json_for(&kernel.node(1).unwrap(), &Env::default()).0)
                .unwrap();
        let pair = serde_json::json!([[34, 34, 34, 255], [226, 226, 226, 255]]);
        assert_eq!(json["looks"]["hover"]["text_color"], pair, "{json}");
    }

    #[test]
    fn decoration_and_focus_visible_outline_looks_cross_in_style_json() {
        let mut kernel = Kernel::new(Box::new(MonospaceMeasurer::default()));
        let mut base = StyleProps::default();
        base.set_dynamic(StyleId::TextColor, &StyleValue::Text("#112233".into()))
            .unwrap();
        let mut hover = StyleProps::default();
        for (id, text) in [
            (StyleId::TextDecorationLine, "underline"),
            (StyleId::TextDecorationStyle, "wavy"),
            (StyleId::TextDecorationColor, "#cc0000"),
            (StyleId::TextDecorationThickness, "2px"),
        ] {
            hover
                .set_dynamic(id, &StyleValue::Text(text.into()))
                .unwrap();
        }
        let mut focus = StyleProps::default();
        for (id, text) in [
            (StyleId::OutlineStyle, "solid"),
            (StyleId::OutlineWidth, "3px"),
            (StyleId::OutlineColor, "currentcolor"),
            (StyleId::OutlineOffset, "4px"),
        ] {
            focus
                .set_dynamic(id, &StyleValue::Text(text.into()))
                .unwrap();
        }
        let ops = vec![
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::SetStyle {
                id: 1,
                patch: Box::new(base),
            },
            Op::SetLooks {
                id: 1,
                looks: vec![(LOOK_HOVER, hover), (LOOK_FOCUS_VISIBLE, focus)],
            },
        ];
        kernel.apply(0, 1, &ops).unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&style_json_for(&kernel.node(1).unwrap(), &Env::default()).0)
                .unwrap();
        let hover = &json["looks"]["hover"];
        assert_eq!(hover["text_decoration_line"], "underline");
        assert_eq!(hover["text_decoration_style"], "wavy");
        assert_eq!(
            hover["text_decoration_color"],
            serde_json::json!([204, 0, 0, 255])
        );
        assert_eq!(hover["text_decoration_thickness"], 2);
        let focus = &json["looks"]["focus_visible"];
        assert_eq!(focus["outline_style"], "solid");
        assert_eq!(focus["outline_width"], 3);
        // `currentcolor` crosses as `"currentcolor"` so Swift resolves it against the live
        // composed `text_color` (including `:hover color`, rather than pre-baking the base color).
        assert_eq!(focus["outline_color"], "currentcolor");
        assert_eq!(focus["outline_offset"], 4);
    }

    #[test]
    fn focus_visible_outline_color_preserves_currentcolor_alongside_hover_text_color() {
        let mut kernel = Kernel::new(Box::new(MonospaceMeasurer::default()));
        let mut base = StyleProps::default();
        base.set_dynamic(StyleId::TextColor, &StyleValue::Text("#000000".into()))
            .unwrap();
        let mut hover = StyleProps::default();
        hover
            .set_dynamic(StyleId::TextColor, &StyleValue::Text("#ff0000".into()))
            .unwrap();
        let mut focus_current = StyleProps::default();
        for (id, text) in [
            (StyleId::OutlineStyle, "solid"),
            (StyleId::OutlineWidth, "2px"),
            (StyleId::OutlineColor, "currentcolor"),
        ] {
            focus_current
                .set_dynamic(id, &StyleValue::Text(text.into()))
                .unwrap();
        }
        let mut focus_explicit = StyleProps::default();
        for (id, text) in [
            (StyleId::OutlineStyle, "solid"),
            (StyleId::OutlineWidth, "2px"),
            (StyleId::OutlineColor, "#0066cc"),
        ] {
            focus_explicit
                .set_dynamic(id, &StyleValue::Text(text.into()))
                .unwrap();
        }
        let ops = vec![
            Op::CreateView {
                id: 1,
                node_type: NodeType::View,
            },
            Op::CreateView {
                id: 2,
                node_type: NodeType::View,
            },
            Op::SetStyle {
                id: 1,
                patch: Box::new(base.clone()),
            },
            Op::SetStyle {
                id: 2,
                patch: Box::new(base),
            },
            Op::SetLooks {
                id: 1,
                looks: vec![(LOOK_HOVER, hover), (LOOK_FOCUS_VISIBLE, focus_current)],
            },
            Op::SetLooks {
                id: 2,
                looks: vec![(LOOK_FOCUS_VISIBLE, focus_explicit)],
            },
        ];
        kernel.apply(0, 1, &ops).unwrap();
        let json1: serde_json::Value =
            serde_json::from_str(&style_json_for(&kernel.node(1).unwrap(), &Env::default()).0)
                .unwrap();
        assert_eq!(
            json1["looks"]["hover"]["text_color"],
            serde_json::json!([255, 0, 0, 255])
        );
        assert_eq!(
            json1["looks"]["focus_visible"]["outline_color"],
            "currentcolor"
        );
        let json2: serde_json::Value =
            serde_json::from_str(&style_json_for(&kernel.node(2).unwrap(), &Env::default()).0)
                .unwrap();
        assert_eq!(
            json2["looks"]["focus_visible"]["outline_color"],
            serde_json::json!([0, 102, 204, 255])
        );
    }

    #[test]
    fn host_resize_resends_viewport_relative_look_outline_width() {
        struct Empty;
        impl exact_runner::DataSource for Empty {
            fn query(
                &mut self,
                name: &str,
                _: &[exact_plan::Value],
            ) -> Result<exact_plan::Value, exact_runner::DataError> {
                Err(exact_runner::DataError::UnknownSource(name.into()))
            }
        }
        let plan = contract::compile(
            r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=300 height=200
      view press=go role="button" tabindex=0 width=120 height=40 testId="btn"
        :hover
          text-decoration = "underline 2vw"
        :focus-visible
          outline = "2vw solid #ff0000"
          outline-offset = "1vw"
        text "Go"
"##,
        )
        .unwrap()
        .encode();
        let (mut host, boot_json) = crate::Host::boot(
            &plan,
            Empty,
            Box::new(MonospaceMeasurer::default()),
            400.0,
            300.0,
        )
        .unwrap();
        let boot: serde_json::Value = serde_json::from_str(&boot_json).unwrap();
        let btn_id = boot["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "create" && op["props"]["testId"] == "btn")
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        let resize_json = host.resize(800.0, 300.0);
        let resize: serde_json::Value = serde_json::from_str(&resize_json).unwrap();
        let style_op = resize["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "style" && op["id"] == btn_id)
            .unwrap_or_else(|| {
                panic!("expected style op for btn {btn_id} in resize batch: {resize}")
            });
        assert_eq!(
            style_op["style"]["looks"]["focus_visible"]["outline_width"],
            16
        );
        assert_eq!(
            style_op["style"]["looks"]["focus_visible"]["outline_offset"],
            8
        );
        assert_eq!(
            style_op["style"]["looks"]["hover"]["text_decoration_thickness"],
            16
        );
    }

    #[test]
    fn host_boot_and_resize_send_viewport_relative_base_checked_and_disabled_decorations() {
        struct Empty;
        impl exact_runner::DataSource for Empty {
            fn query(
                &mut self,
                name: &str,
                _: &[exact_plan::Value],
            ) -> Result<exact_plan::Value, exact_runner::DataError> {
                Err(exact_runner::DataError::UnknownSource(name.into()))
            }
        }
        let plan = contract::compile(
            r##"component App
  state selected = true
  action flip
    selected = not selected
  view
    column width=300 height=200
      view press=flip role="option" aria-selected=selected width=120 height=40 testId="checked"
        :checked
          text-decoration = "underline 2vw"
        text "Checked"
      view press=flip role="button" disabled=true width=120 height=40 testId="disabled"
        :disabled
          text-decoration = "underline 2vw"
        text "Disabled"
      view width=120 height=40 text-decoration="underline 2vw" testId="base"
        text "Base"
"##,
        )
        .unwrap()
        .encode();
        let (mut host, boot_json) = crate::Host::boot(
            &plan,
            Empty,
            Box::new(MonospaceMeasurer::default()),
            400.0,
            300.0,
        )
        .unwrap();
        let boot: serde_json::Value = serde_json::from_str(&boot_json).unwrap();
        let boot_ops = boot["ops"].as_array().unwrap();
        let last_thickness = |ops: &[serde_json::Value], id: u64| -> Option<serde_json::Value> {
            ops.iter()
                .filter(|op| {
                    (op["op"] == "create" || op["op"] == "style") && op["id"].as_u64() == Some(id)
                })
                .filter_map(|op| op["style"].get("text_decoration_thickness").cloned())
                .next_back()
        };
        let mut ids = Vec::new();
        for name in ["checked", "disabled", "base"] {
            let id = boot_ops
                .iter()
                .find(|op| op["op"] == "create" && op["props"]["testId"] == name)
                .unwrap()["id"]
                .as_u64()
                .unwrap();
            assert_eq!(
                last_thickness(boot_ops, id),
                Some(serde_json::json!(8)),
                "{name} boot thickness at 400pt: {boot}"
            );
            ids.push((name, id));
        }
        let resize_json = host.resize(800.0, 300.0);
        let resize: serde_json::Value = serde_json::from_str(&resize_json).unwrap();
        let resize_ops = resize["ops"].as_array().unwrap();
        for (name, id) in ids {
            assert_eq!(
                last_thickness(resize_ops, id),
                Some(serde_json::json!(16)),
                "{name} resize thickness at 800pt: {resize}"
            );
        }
    }

    /// A percentage thickness is of the decorating box's own font (CSS Text
    /// Decoration 4 §2.4), which a box does not send: its base and its look
    /// cross resolved, and again when that font changes.
    #[test]
    fn a_percentage_thickness_crosses_resolved_against_the_decorating_boxs_font() {
        struct Empty;
        impl exact_runner::DataSource for Empty {
            fn query(
                &mut self,
                name: &str,
                _: &[exact_plan::Value],
            ) -> Result<exact_plan::Value, exact_runner::DataError> {
                Err(exact_runner::DataError::UnknownSource(name.into()))
            }
        }
        let plan = contract::compile(
            r##"component App
  state big = false
  action grow
    big = not big
  view
    column font-size=(big ? "80px" : "40px")
      view testId="decorating" text-decoration="underline red 20%"
        :hover
          text-decoration = "line-through red 10%"
        input testId="field" font-size="10px" value="Docs"
      view press=grow role="button" testId="grow" width=20 height=20
"##,
        )
        .unwrap()
        .encode();
        let (mut host, boot_json) = crate::Host::boot(
            &plan,
            Empty,
            Box::new(MonospaceMeasurer::default()),
            400.0,
            300.0,
        )
        .unwrap();
        let id_of = |ops: &[serde_json::Value], name: &str| {
            ops.iter()
                .find(|op| op["op"] == "create" && op["props"]["testId"] == name)
                .unwrap()["id"]
                .as_u64()
                .unwrap()
        };
        let last_style = |ops: &[serde_json::Value], id: u64| -> serde_json::Value {
            ops.iter()
                .filter(|op| {
                    (op["op"] == "create" || op["op"] == "style") && op["id"].as_u64() == Some(id)
                })
                .filter_map(|op| op.get("style").cloned())
                .next_back()
                .unwrap_or_default()
        };
        let boot: serde_json::Value = serde_json::from_str(&boot_json).unwrap();
        let ops = boot["ops"].as_array().unwrap();
        let (decorating, grow) = (id_of(ops, "decorating"), id_of(ops, "grow"));
        let style = last_style(ops, decorating);
        assert_eq!(style["text_decoration_thickness"], 8, "{style}");
        assert_eq!(
            style["looks"]["hover"]["text_decoration_thickness"], 4,
            "{style}"
        );
        let grown: serde_json::Value =
            serde_json::from_str(&host.dispatch(grow as u32, exact_runner::Event::Press)).unwrap();
        let style = last_style(grown["ops"].as_array().unwrap(), decorating);
        assert_eq!(style["text_decoration_thickness"], 16, "{grown}");
        assert_eq!(
            style["looks"]["hover"]["text_decoration_thickness"], 8,
            "{grown}"
        );
    }
}
