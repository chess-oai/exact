//! Text, inline-run, backing-fill and native-button label observation for `check`.
use super::*;
use crate::paint::button::{face_layout, material_button, material_icon, MaterialButton};
use crate::paint::look::over;
use crate::paint::presented::presented_text_color;
use exact_kernel::{
    AxisOffer, ColorValue, Display, NodeRef, NodeType, PropId, StyleId, TextOverflow, ViewId,
};
use serde_json::{json, Value};
use std::collections::HashSet;

pub(super) struct Backing {
    pub(super) bg: [u8; 3],
    pub(super) by: Option<ViewId>,
    pub(super) solid: bool,
    pub(super) on_accent_fill: bool,
}

/// The solid background painted under `(b.midX, b.midY)` when deterministic from the
/// node tree (opaque solid fills with no intervening sibling/image/gradient/material).
/// Returns `None` when the capture's pixels should answer instead.
pub(super) fn backing<D: DataSource>(
    p: &Presenter<D>,
    ctx: &CheckCtx,
    id: ViewId,
    b: Rect4,
) -> Option<Backing> {
    let kernel = p.host.kernel();
    let px = b.0 + b.2 / 2.0;
    let py = b.1 + b.3 / 2.0;
    let mut layers: Vec<[u8; 4]> = Vec::new();
    let mut by: Option<ViewId> = None;
    let mut first = true;
    let mut on_accent_fill = false;
    let mut child_id: Option<ViewId> = None;
    let mut at = Some(id);
    while let Some(cid) = at {
        let node = kernel.node(cid)?;
        // An earlier sibling painting over `(px, py)` could obscure the ancestor fill.
        if let Some(ch) = child_id {
            for sib in node.children() {
                if sib == ch {
                    break;
                }
                if sibling_paints_at(p, ctx, sib, px, py) {
                    return None;
                }
            }
        }
        child_id = Some(cid);
        at = node.parent;
        if matches!(
            node.node_type,
            NodeType::Image | NodeType::Svg | NodeType::SvgViewport
        ) || node.style.background_image != Default::default()
            || node.props.str(PropId::BackgroundMaterial).is_some()
        {
            return None;
        }
        if cid != id {
            if let Some(&idx) = ctx.box_index.get(&cid) {
                if !contains_point(ctx.boxes[idx].rect, px, py) {
                    continue;
                }
            }
        }
        if node.style.background_clip == exact_kernel::BackgroundClip::Text {
            continue;
        }
        let dark = p.dark_at(cid);
        let _accent = crate::paint::accent_scope(&node);
        let mut fill = p.host.presented(cid).background(&node, kernel, dark);
        if fill[3] == 0 {
            continue;
        }
        let alpha = subtree_opacity(p, cid);
        fill[3] = ((f32::from(fill[3]) * alpha).round()).clamp(0.0, 255.0) as u8;
        if fill[3] == 0 {
            continue;
        }
        if first {
            by = Some(cid);
            on_accent_fill = follows_accent(node.style.background_color);
            first = false;
        }
        layers.push(fill);
        if fill[3] >= 254 {
            let solid = by.is_some() && layers.first().is_some_and(|c| c[3] >= 254);
            let mut bg = layers.pop().unwrap_or(ctx.frame_bg);
            while let Some(top) = layers.pop() {
                bg = over(top, bg);
            }
            return Some(Backing {
                bg: [bg[0], bg[1], bg[2]],
                by,
                solid,
                on_accent_fill,
            });
        }
    }
    let solid = by.is_some() && layers.first().is_some_and(|c| c[3] >= 254);
    let bg = layers
        .into_iter()
        .rev()
        .fold(ctx.frame_bg, |under, top| over(top, under));
    Some(Backing {
        bg: [bg[0], bg[1], bg[2]],
        by,
        solid,
        on_accent_fill,
    })
}

fn sibling_paints_at<D: DataSource>(
    p: &Presenter<D>,
    ctx: &CheckCtx,
    id: ViewId,
    px: f32,
    py: f32,
) -> bool {
    let kernel = p.host.kernel();
    let Some(node) = kernel.node(id) else {
        return false;
    };
    if node.style.display == Display::None || p.host.presented(id).opacity <= 0.01 {
        return false;
    }
    if let Some(&idx) = ctx.box_index.get(&id) {
        let pb = &ctx.boxes[idx];
        if !pb.visible || !contains_point(pb.rect, px, py) {
            return false;
        }
        if matches!(
            node.node_type,
            NodeType::Image | NodeType::Svg | NodeType::SvgViewport
        ) || node.style.background_image != Default::default()
            || node.props.str(PropId::BackgroundMaterial).is_some()
        {
            return true;
        }
        let dark = p.dark_at(id);
        let _accent = crate::paint::accent_scope(&node);
        if p.host.presented(id).background(&node, kernel, dark)[3] > 0 {
            return true;
        }
    }
    node.children()
        .into_iter()
        .any(|c| sibling_paints_at(p, ctx, c, px, py))
}

fn subtree_opacity<D: DataSource>(p: &Presenter<D>, id: ViewId) -> f32 {
    let kernel = p.host.kernel();
    let mut o = 1.0_f32;
    let mut at = Some(id);
    while let Some(cid) = at {
        o *= p.host.presented(cid).opacity;
        at = kernel.node(cid).and_then(|n| n.parent);
    }
    o
}

fn follows_accent(c: Option<ColorValue>) -> bool {
    c.and_then(color_role_name)
        .is_some_and(|name| name == "AccentColor")
}

fn excerpt(s: &str) -> String {
    let joined: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.chars().count() > 40 {
        let cut: String = joined.chars().take(39).collect();
        format!("{cut}…")
    } else {
        joined
    }
}

pub(super) fn observe_paragraph<D: DataSource>(
    p: &Presenter<D>,
    ctx: &CheckCtx,
    id: ViewId,
    pbox: &PaintedBox,
    alpha: f32,
    item: &mut JsonObj,
) {
    let kernel = p.host.kernel();
    let Some(node) = kernel.node(id) else { return };
    let para = p.paragraph(id);
    let raw = paragraph_raw_text(kernel, &node, para);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    item.insert("text".into(), Value::String(excerpt(trimmed)));
    let b = pbox.rect;
    let dark = p.dark_at(id);
    let _accent = crate::paint::accent_scope(&node);
    let shown = p.host.presented(id);
    let presented = |v: ViewId| p.host.presented(v);
    let base_fg = presented_text_color(kernel, &node, &shown, Some(&presented), dark);
    let base_color_val = node.computed_row(StyleId::TextColor, |s| s.text_color);
    let base_role = color_role_name(base_color_val);
    let base_fixed = matches!(base_color_val, ColorValue::Fixed(_));
    let para_size = node.computed_row(StyleId::FontSize, |s| s.font_size);
    let para_weight = f32::from(node.computed_row(StyleId::FontWeight, |s| s.font_weight));

    if let Some(fg) = rgba_json(base_fg, alpha) {
        item.insert("fg".into(), fg);
    }
    if let Some(role) = base_role {
        item.insert("fgRole".into(), Value::String(role.into()));
    } else if base_fixed {
        item.insert("fgFixed".into(), Value::Bool(true));
    }
    item.insert("size".into(), json!(r2(para_size)));
    item.insert("weight".into(), json!(para_weight));

    if let Some(para) = para {
        let mut palette = Vec::new();
        crate::paint::inline::text_palette(kernel, &node, dark, None, &mut palette);
        if palette.len() > 1 {
            let mut fg_runs = Vec::new();
            let mut seen = HashSet::new();
            for (run, paint) in para.runs().iter().zip(palette.iter()) {
                let rtxt = run.text.trim();
                if rtxt.is_empty() {
                    continue;
                }
                let src = kernel.node(paint.source);
                let src_alpha = src.map_or(alpha, |n| subtree_opacity(p, n.id));
                let Some(fg_val) = rgba_json(paint.color, src_alpha) else {
                    continue;
                };
                let src_color = src.map(|n| n.computed_row(StyleId::TextColor, |s| s.text_color));
                let run_role = src_color.and_then(color_role_name);
                let run_fixed = run_role.is_none()
                    && src_color.is_some_and(|c| matches!(c, ColorValue::Fixed(_)));
                let run_bg = src.and_then(|n| {
                    if n.id == id {
                        return None;
                    }
                    let _a = crate::paint::accent_scope(&n);
                    let c = p.host.presented(n.id).background(&n, kernel, dark);
                    rgba_json(c, 1.0)
                });
                let key = format!(
                    "{fg_val}|{:?}|{}|{}|{:?}|{}",
                    run_bg,
                    r2(run.size),
                    run.weight,
                    run_role,
                    run_fixed
                );
                if !seen.insert(key) {
                    continue;
                }
                let mut entry = JsonObj::new();
                entry.insert("fg".into(), fg_val);
                entry.insert("size".into(), json!(r2(run.size)));
                entry.insert("weight".into(), json!(f32::from(run.weight)));
                entry.insert("text".into(), Value::String(excerpt(rtxt)));
                if let Some(r) = run_role {
                    entry.insert("role".into(), Value::String(r.into()));
                }
                if run_fixed {
                    entry.insert("fixed".into(), Value::Bool(true));
                }
                if let Some(bg) = run_bg {
                    entry.insert("bg".into(), bg);
                }
                fg_runs.push(Value::Object(entry));
            }
            if fg_runs.len() > 1 {
                item.insert("fgRuns".into(), Value::Array(fg_runs));
            }
        }
    }

    if let Some(under) = backing(p, ctx, id, b) {
        item.insert("bg".into(), json!(under.bg));
        item.insert(
            "on".into(),
            match under.by {
                Some(by) if by == id => Value::String("own".into()),
                Some(by) => json!(by),
                None => Value::String("page".into()),
            },
        );
        if under.solid {
            item.insert("solid".into(), Value::Bool(true));
        }
        if under.on_accent_fill {
            item.insert("onAccentFill".into(), Value::Bool(true));
        }
    }

    let clamp = node.style.line_clamp > 0;
    let ellipsis = node.style.text_overflow == TextOverflow::Ellipsis;
    if clamp || ellipsis {
        item.insert("clamp".into(), Value::Bool(true));
    }
    if ellipsis {
        item.insert("ellipsis".into(), Value::Bool(true));
    }

    // Nearest pressable control within three ancestors owns this label.
    let mut up = node.parent;
    let mut hops = 0;
    while let Some(pid) = up {
        hops += 1;
        if hops > 3 {
            break;
        }
        let Some(anc) = kernel.node(pid) else { break };
        let is_ctrl = p.takes_press(pid)
            || (anc.node_type == NodeType::Control
                && anc.props.str(PropId::Type) != Some("progress"));
        if is_ctrl {
            item.insert("of".into(), json!(pid));
            let adark = p.dark_at(pid);
            let _a = crate::paint::accent_scope(&anc);
            if p.host.presented(pid).background(&anc, kernel, adark)[3] > 0 {
                item.insert("label".into(), Value::Bool(true));
            }
            if p.node_disabled(pid) {
                item.insert("inactive".into(), Value::Bool(true));
            }
            break;
        }
        up = anc.parent;
    }

    // Measure text overflow against the node's content box and where its lines are drawn.
    if let Some(para) = para {
        let (pl, pt, pr, pb) = kernel.resolved_padding(node.key).unwrap_or_default();
        let bw = node.style.border_widths();
        let content_w = (b.2 - pl - pr - bw[1] - bw[3]).max(0.0);
        let content_h = (b.3 - pt - pb - bw[0] - bw[2]).max(0.0);
        let lines = para.lines();
        let max_line_w = lines.lines.iter().map(|l| l.w).fold(0.0_f32, f32::max);
        let dx = max_line_w - content_w;
        let dy = para.height - content_h;
        let (ox, oy) = effective_overflow(&node);
        let clips = clips_axis(ox) || clips_axis(oy);
        if dx > 1.0 || dy > 1.0 {
            item.insert("over".into(), json!([r2(dx.max(0.0)), r2(dy.max(0.0))]));
            if clips {
                item.insert("clips".into(), Value::Bool(true));
            }
        }
        let origin_x = b.0 + bw[3] + pl;
        let origin_y = b.1 + bw[0] + pt;
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        for line in &lines.lines {
            if line.w > 0.0 {
                min_x = min_x.min(origin_x + line.x);
                max_x = max_x.max(origin_x + line.x + line.w);
            }
        }
        if min_x.is_finite() && max_x > min_x {
            let mut drawn: Rect4 = (min_x, origin_y, max_x - min_x, para.height);
            if clips {
                if let Some(clipped) = intersect(drawn, b) {
                    drawn = clipped;
                }
            }
            if rect_differs(drawn, b) {
                item.insert("ink".into(), rect_json(drawn));
            }
        }
    }

    // First non-scrolling clipping ancestor cutting this text.
    let mut above = node.parent;
    while let Some(aid) = above {
        let Some(anc) = kernel.node(aid) else { break };
        let (aox, aoy) = effective_overflow(&anc);
        if matches!(anc.node_type, NodeType::ScrollView | NodeType::List)
            || is_scroll_overflow(aox)
            || is_scroll_overflow(aoy)
        {
            break;
        }
        if clips_axis(aox) || clips_axis(aoy) {
            if let Some(&aidx) = ctx.box_index.get(&aid) {
                let clip = ctx.boxes[aidx].rect;
                if !intersects(clip, b) {
                    break;
                }
                let dx = if clips_axis(aox) {
                    (clip.0 - b.0).max(0.0) + (b.0 + b.2 - (clip.0 + clip.2)).max(0.0)
                } else {
                    0.0
                };
                let dy = if clips_axis(aoy) {
                    (clip.1 - b.1).max(0.0) + (b.1 + b.3 - (clip.1 + clip.3)).max(0.0)
                } else {
                    0.0
                };
                if dx >= 2.0 || dy >= 2.0 {
                    item.insert(
                        "cut".into(),
                        json!({ "by": aid, "dx": r2(dx), "dy": r2(dy) }),
                    );
                    break;
                }
            }
        }
        above = anc.parent;
    }

    // Viewport edge cutting text when nothing scrolls it in.
    if !item.contains_key("cut") && intersects(b, ctx.port) {
        if b.1 + b.3 - (ctx.port.1 + ctx.port.3) >= 2.0
            && !p.reachable_by_scroll(ctx, id, None, false, 0.0, false)
        {
            item.insert(
                "cut".into(),
                json!({
                    "edge": "bottom",
                    "dx": 0.0,
                    "dy": r2(b.1 + b.3 - (ctx.port.1 + ctx.port.3)),
                }),
            );
        } else if ctx.port.1 - b.1 >= 2.0 && !p.reachable_by_scroll(ctx, id, None, true, 0.0, false)
        {
            item.insert(
                "cut".into(),
                json!({
                    "edge": "top",
                    "dx": 0.0,
                    "dy": r2(ctx.port.1 - b.1),
                }),
            );
        }
    }
}

fn paragraph_raw_text(
    kernel: &exact_kernel::Kernel,
    node: &NodeRef<'_>,
    para: Option<&crate::text::Paragraph>,
) -> String {
    if let Some(t) = node.props.str(PropId::Text) {
        return t.to_owned();
    }
    if let Some(para) = para {
        let mut s = String::new();
        for run in para.runs() {
            s.push_str(&run.text);
        }
        if !s.trim().is_empty() {
            return s;
        }
    }
    let mut s = String::new();
    for child in node.children() {
        if let Some(cn) = kernel.node(child) {
            if cn.node_type == NodeType::Text {
                if let Some(t) = cn.props.str(PropId::Text) {
                    s.push_str(t);
                }
            }
        }
    }
    s
}

/// Observe a native `<button>` control's title label, since `paint/lift.rs` paints
/// the button face directly instead of walking child `Text` boxes.
pub(super) fn observe_native_button_label<D: DataSource>(
    p: &mut Presenter<D>,
    ctx: &CheckCtx,
    id: ViewId,
    pbox: &PaintedBox,
    alpha: f32,
    layer: Option<ViewId>,
    items: &mut Vec<JsonObj>,
) {
    let kernel = p.host.kernel();
    let Some(node) = kernel.node(id) else { return };
    let face = kernel.press_face(id).unwrap_or_default();
    let Some(title_raw) = face.title.as_deref().filter(|s| !s.trim().is_empty()) else {
        return;
    };
    let Some(rows) = kernel.button_face_style(id) else {
        return;
    };
    let style_name = node.props.str(PropId::ButtonStyle);
    let icon = material_icon(style_name, &face, &rows).is_some();
    let material = material_button(style_name, &rows).filter(|_| !icon);
    let b = pbox.rect;
    let layout = face_layout(
        &mut p.text.borrow_mut(),
        &face,
        &rows,
        AxisOffer::Definite(b.2),
        material,
        style_name.unwrap_or("bordered") == "bordered",
        icon,
    );
    let [pt, pr, pb, pl] = layout.padding;
    let avail_w = (b.2 - pl - pr).max(0.0);
    let avail_h = (b.3 - pt - pb).max(0.0);
    let mut item = JsonObj::new();
    let label_box: Rect4 = (
        b.0 + pl + ((avail_w - layout.text.0) / 2.0).max(0.0),
        b.1 + pt + ((avail_h - layout.text.1) / 2.0).max(0.0),
        layout.text.0.min(avail_w).max(1.0),
        layout.text.1.min(avail_h).max(1.0),
    );
    insert_rect(&mut item, label_box);
    item.insert("of".into(), json!(id));
    item.insert("text".into(), Value::String(excerpt(title_raw)));
    item.insert("label".into(), Value::Bool(true));
    item.insert("clamp".into(), Value::Bool(true));
    if let Some(layer) = layer {
        item.insert("layer".into(), json!(layer));
    }
    let dark = p.dark_at(id);
    let disabled = p.node_disabled(id);
    if disabled {
        item.insert("inactive".into(), Value::Bool(true));
    }
    let _accent = crate::paint::accent_scope(&node);
    let authored_color = layout.title_style.mask.has(StyleId::TextColor);
    let fg = if authored_color {
        crate::paint::rgba(layout.title_style.text_color.resolve(dark))
    } else {
        let authored_accent = crate::paint::control::accent(&node, dark);
        let accents = crate::paint::control::accents(authored_accent, dark);
        match material {
            Some(MaterialButton::Filled) => accents.ink(|| ctx.frame_bg),
            Some(MaterialButton::Tonal) => crate::paint::look::role("-exact-label", dark),
            Some(MaterialButton::Text) => accents.color,
            Some(MaterialButton::Outlined) => {
                crate::paint::look::role("-exact-secondary-label", dark)
            }
            None => match crate::paint::button::look(style_name.unwrap_or("bordered")) {
                "fill" | "glass-fill" => accents.ink(|| ctx.frame_bg),
                "text" | "soft" => accents.color,
                _ => crate::paint::look::role("-exact-label", dark),
            },
        }
    };
    if let Some(fg_json) = rgba_json(fg, alpha) {
        item.insert("fg".into(), fg_json);
    }
    if authored_color {
        if let Some(role) = color_role_name(layout.title_style.text_color) {
            item.insert("fgRole".into(), Value::String(role.into()));
        } else if matches!(layout.title_style.text_color, ColorValue::Fixed(_)) {
            item.insert("fgFixed".into(), Value::Bool(true));
        }
    } else {
        item.insert("platformInk".into(), Value::Bool(true));
        if material == Some(MaterialButton::Filled)
            || matches!(
                crate::paint::button::look(style_name.unwrap_or("bordered")),
                "fill" | "glass-fill"
            )
        {
            item.insert("onAccent".into(), Value::Bool(true));
        }
        if material == Some(MaterialButton::Tonal)
            || crate::paint::button::look(style_name.unwrap_or("bordered")) == "soft"
        {
            item.insert("tinted".into(), Value::Bool(true));
        }
    }
    item.insert("size".into(), json!(r2(layout.title_style.font_size)));
    item.insert(
        "weight".into(),
        json!(f32::from(layout.title_style.font_weight)),
    );
    if let Some(title_para) = layout.title.as_ref() {
        let max_w = title_para
            .lines()
            .lines
            .iter()
            .map(|l| l.w)
            .fold(0.0_f32, f32::max);
        let dx = max_w - avail_w;
        let dy = title_para.height - avail_h;
        if dx > 1.5 || dy > 1.5 {
            item.insert("over".into(), json!([r2(dx.max(0.0)), r2(dy.max(0.0))]));
            item.insert("clips".into(), Value::Bool(true));
            item.remove("clamp");
        }
    }
    p.insert_presented(ctx, id, pbox, &mut item);
    p.insert_place(ctx, id, pbox, &mut item);
    items.push(item);
}

/// Observe pressable inline runs inside a paragraph (e.g. inline links).
pub(super) fn observe_inline_pressables<D: DataSource>(
    p: &mut Presenter<D>,
    ctx: &CheckCtx,
    para_id: ViewId,
    pbox: &PaintedBox,
    _alpha: f32,
    layer: Option<ViewId>,
    items: &mut Vec<JsonObj>,
) {
    let Some(inline) = p.brush.inline_text.get(&para_id).cloned() else {
        return;
    };
    let kernel = p.host.kernel();
    let Some(pnode) = kernel.node(para_id) else {
        return;
    };
    let mut runs = Vec::new();
    collect_pressable_inlines(p, kernel, pnode.children(), &mut runs);
    for run_id in runs {
        let frags = inline.local_fragments(run_id);
        if frags.is_empty() {
            continue;
        }
        let Some(mapping) = pbox.scroll_mapping() else {
            continue;
        };
        let mapped: Vec<Rect4> = frags
            .into_iter()
            .filter_map(|(r, _)| pbox.scroll_bounds_of(&mapping, r))
            .filter(|r| r.2 > 0.0 && r.3 > 0.0)
            .collect();
        if mapped.is_empty() {
            continue;
        }
        let x0 = mapped.iter().map(|r| r.0).fold(f32::INFINITY, f32::min);
        let y0 = mapped.iter().map(|r| r.1).fold(f32::INFINITY, f32::min);
        let x1 = mapped
            .iter()
            .map(|r| r.0 + r.2)
            .fold(f32::NEG_INFINITY, f32::max);
        let y1 = mapped
            .iter()
            .map(|r| r.1 + r.3)
            .fold(f32::NEG_INFINITY, f32::max);
        let b: Rect4 = (x0, y0, x1 - x0, y1 - y0);
        if !intersects(b, ctx.port) {
            continue;
        }
        let mut item = JsonObj::new();
        insert_rect(&mut item, b);
        item.insert("id".into(), json!(run_id));
        item.insert("control".into(), Value::String("link".into()));
        item.insert("sized".into(), Value::String("author".into()));
        item.insert("inline".into(), Value::Bool(true));
        if mapped.len() > 1 {
            item.insert(
                "lines".into(),
                Value::Array(mapped.into_iter().map(rect_json).collect()),
            );
        }
        if let Some(layer) = layer {
            item.insert("layer".into(), json!(layer));
        }
        p.insert_presented(ctx, para_id, pbox, &mut item);
        p.insert_place(ctx, para_id, pbox, &mut item);
        items.push(item);
    }
}

fn collect_pressable_inlines<D: DataSource>(
    p: &Presenter<D>,
    kernel: &exact_kernel::Kernel,
    children: Vec<ViewId>,
    out: &mut Vec<ViewId>,
) {
    for cid in children {
        let Some(node) = kernel.node(cid) else {
            continue;
        };
        if node.node_type == NodeType::Text && node.is_shown_run() {
            if p.takes_press(cid) {
                out.push(cid);
            }
            collect_pressable_inlines(p, kernel, node.children(), out);
        }
    }
}
