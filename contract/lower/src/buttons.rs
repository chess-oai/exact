//! Buttons native by default, with one static admission rule (LLP 1104 D1, D2).
//! Reuse the explicit native check; a default refusal becomes a bare box.

use crate::{err, ButtonSite, LowerError, Lowerer};
use contract_syntax::{Attr, Expr, Node, Span};
use exact_kernel::StyleId;

/// Base and mapped `:active` style rows; `@media`, other `:state` blocks, and
/// unmapped `:active` rows stay for their own passes.
fn rows(a: &Attr) -> Vec<StyleId> {
    let n = a.name.as_str();
    if contract_syntax::state::state_of(n).is_some_and(|(s, _)| s != "active")
        || crate::states::row_name(n) != n
    {
        return Vec::new();
    }
    crate::tags::rows(a)
}

/// Rows that place, size or show a native button without changing its face,
/// and the layout transition that moves it between its places (LLP 1069.011
/// D6). `display` is here because admission (`check_native_button`) takes only
/// the button's own `flex` or `none`.
fn layout(id: StyleId) -> bool {
    use StyleId::*;
    matches!(
        id,
        Display
            | LayoutTransition
            | Width
            | Height
            | MinWidth
            | MinHeight
            | MaxWidth
            | MaxHeight
            | MarginTop
            | MarginRight
            | MarginBottom
            | MarginLeft
            | AlignSelf
            | FlexGrow
            | FlexShrink
            | FlexBasis
            | PositionType
            | Top
            | Right
            | Bottom
            | Left
            | AspectRatio
            | ZIndex
            | GridColumn
            | GridRow
    )
}

/// The control's tint, which the platform applies to its own button (LLP 1104
/// D3's table: `tintColor`), so it preserves no authored appearance.
fn tint(id: StyleId) -> bool {
    id == StyleId::AccentColor
}

/// Validate a `button`'s authored `appearance` attribute (`"auto"` or `"none"`).
pub(crate) fn explicit_appearance(attrs: &[Attr]) -> Result<Option<&str>, LowerError> {
    match attrs.iter().rev().find(|a| a.name == "appearance") {
        _ if crate::states::bare_appearance(attrs) => Ok(Some("none")),
        None => Ok(None),
        Some(a) => match crate::controls::without_ascriptions(&a.value) {
            Expr::Str(v, _) if v == "auto" || v == "none" => Ok(Some(v.as_str())),
            _ => err("lower-appearance", "a `button`'s `appearance` is a literal: `\"auto\"` (the platform's own button) or `\"none\"` (the bare box). To switch between them, write `if` with two buttons", a.span),
        },
    }
}

/// Whether `tag` with `attrs` puts its descendants in a navigation bar or
/// toolbar (allowing a native button's badge), shared by lowering and `scan`.
pub(crate) fn bar_context(tag: &str, attrs: &[Attr], parent: bool) -> bool {
    if tag == "header"
        || attrs
            .iter()
            .rev()
            .find(|a| a.name == "toolbarPlacement")
            .is_some_and(|a| {
                matches!(&a.value, Expr::Str(v, _) if matches!(v.as_str(), "bottom" | "window" | "navigation"))
            })
    {
        true
    } else if matches!(tag, "popover" | "dialog")
        || attrs.iter().any(|a| a.name == "popover")
        || attrs
            .iter()
            .rev()
            .find(|a| a.name == "role")
            .is_some_and(|a| matches!(&a.value, Expr::Str(v, _) if v == "menu"))
    {
        false
    } else {
        parent
    }
}

/// Caller mode for [`button_appearance`]: full lowering or design-server scan.
pub(crate) enum ButtonMode<'a, 'b, 's> {
    Lower(&'a Lowerer<'b>),
    Scan(
        &'a crate::controls::NativeButtonCtx<'b, 's>,
        &'a [(String, String)],
    ),
}

/// Decide a `button`'s appearance from authored class-then-own rows before any
/// grouped-list UA sheet; shared between lowering and `theme::scan` so buttons
/// rejected before lowering are left to the build.
pub(crate) fn button_appearance(
    mode: ButtonMode<'_, '_, '_>,
    tag: &str,
    class: &[Attr],
    own: &[Attr],
    children: &[Node],
    context: Option<&str>,
    span: Span,
) -> Result<Option<ButtonSite>, LowerError> {
    if tag != "button" {
        return Ok(None);
    }
    let attrs: Vec<_> = class.iter().chain(own).cloned().collect();
    let explicit = explicit_appearance(&attrs)?;
    if explicit == Some("none") {
        return Ok(Some(ButtonSite {
            native: false,
            bare_reason: None,
            migrate: false,
        }));
    }
    let face = crate::grouped::unsheet(children);
    let children = face.as_deref().unwrap_or(children);
    let lower_motion;
    let (lower, motion_tokens): (Option<&Lowerer<'_>>, &[(String, String)]) = match mode {
        ButtonMode::Lower(l) => {
            lower_motion = crate::theme::motion_tokens();
            (Some(l), &lower_motion)
        }
        ButtonMode::Scan(_, motion_tokens) => (None, motion_tokens),
    };
    let timed = crate::motion::attrs(&attrs, motion_tokens);
    let timed_ref = timed.as_deref().unwrap_or(&attrs);
    let composed = crate::svg::compose_animation(timed_ref)?;
    let checked = composed.as_deref().unwrap_or(timed_ref);
    let check_native = |checked: &[Attr]| match mode {
        ButtonMode::Lower(l) => {
            let styles = |name: &str| l.styles.get_key_value(name).map(|(_, v)| v.as_slice());
            let is_guarded = |e: &Expr| crate::controls::guarded(e, l.guards.iter());
            let has_icon = |r: &str| crate::icons::named(r).is_some();
            let check_animation = |a: &Attr| l.check_native_animation(a);
            crate::controls::check_native_button(
                checked,
                children,
                span,
                &crate::controls::NativeButtonCtx {
                    button_context: l.button_context,
                    bar_context: l.bar_context,
                    styles: &styles,
                    is_guarded: &is_guarded,
                    has_icon: &has_icon,
                    check_animation: &check_animation,
                },
            )
        }
        ButtonMode::Scan(ctx, _) => {
            crate::controls::check_native_button(checked, children, span, ctx)
        }
    };
    let disabled = attrs.iter().find_map(|a| {
        rows(a)
            .into_iter()
            .find(|id| crate::fields::disables(*id))
            .map(|id| {
                let longhand = crate::vocab::style_longhand(id)
                    .expect("a disabling row has a CSS longhand")
                    .to_string();
                // The reason names the longhand; the edit, what the author wrote.
                (longhand, a.name.clone())
            })
    });
    if explicit == Some("auto") {
        check_native(checked)?;
        return Ok(Some(ButtonSite {
            native: true,
            bare_reason: None,
            migrate: false,
        }));
    }
    let bare = if let Some(context) = context {
        Some((Bare::Place, context.to_owned()))
    } else if let Some((longhand, written)) = disabled {
        Some((Bare::Drops(written), longhand))
    } else {
        check_native(checked).err().map(|e| {
            let kind = match e.id {
                "lower-button-content" | "lower-button-style-attr" => Bare::Face,
                "lower-button-style" => Bare::Style,
                _ => Bare::Place,
            };
            (kind, e.message)
        })
    };
    if let Some((kind, reason)) = &bare {
        if let Some(style) = attrs.iter().find(|a| a.name == "buttonStyle") {
            return err(
                "lower-button-style",
                button_style_edit(kind, reason),
                style.span,
            );
        }
    }
    let bare_reason = bare.map(|(_, reason)| reason);
    let native = bare_reason.is_none();
    let migrate = match lower {
        Some(l) if native && l.sites.is_some() => {
            attrs
                .iter()
                .any(|a| rows(a).iter().any(|id| !layout(*id) && !tint(*id)))
                || l.styled_button_face(children)?
        }
        _ => false,
    };
    Ok(Some(ButtonSite {
        native,
        bare_reason,
        migrate,
    }))
}

impl Lowerer<'_> {
    fn styled_button_face(&self, nodes: &[Node]) -> Result<bool, LowerError> {
        for node in nodes {
            let styled = match node {
                // A tab or bar button's badge is the author's own box, drawn as written.
                node if crate::controls::is_badge(&self.styles, node) => false,
                Node::Element { attrs, .. } => {
                    let class = self
                        .class_rows(attrs)?
                        .map(|(_, rows)| rows)
                        .unwrap_or_default();
                    class.iter().chain(attrs).any(|a| !rows(a).is_empty())
                }
                Node::When {
                    then, otherwise, ..
                } => self.styled_button_face(then)? || self.styled_button_face(otherwise)?,
                Node::Match { some, none, .. } => {
                    self.styled_button_face(&some.1)? || self.styled_button_face(none)?
                }
                _ => false,
            };
            if styled {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// The literal value of `name` among `attrs`, the last written.
fn literal<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a str> {
    match &attrs.iter().rev().find(|a| a.name == name)?.value {
        Expr::Str(v, _) => Some(v),
        _ => None,
    }
}

impl Lowerer<'_> {
    /// The `appearance: none` a `role="radiogroup"` takes when one of its
    /// radios paints itself, decided here once, as LLP 1104 D2 decides a
    /// button: a radio whose class or own rows write a background, border
    /// or radius on any arm (CSS UI 4 §7.2.1's disabling rows) makes the
    /// group the author's drawn control on every host, never the
    /// platform's segmented one (LLP 1115: what the author writes wins).
    /// None when the group says its own `appearance` or no radio paints.
    pub(crate) fn painted_radio_group(
        &self,
        attrs: &[Attr],
        class: &[Attr],
        children: &[Node],
        span: Span,
    ) -> Result<Option<Attr>, LowerError> {
        let all = || class.iter().chain(attrs);
        if literal(attrs, "role") != Some("radiogroup") || all().any(|a| a.name == "appearance") {
            return Ok(None);
        }
        if !self.paints_a_radio(children)? {
            return Ok(None);
        }
        // Written, as the author's paint is what asked for it: every host
        // keeps a group whose `appearance: none` is written as authored.
        Ok(Some(Attr {
            name: "appearance".into(),
            value: Expr::Str("none".into(), span),
            span,
            written: true,
        }))
    }

    /// Whether a `button role="radio"` among `nodes` (through `if`, `for`
    /// and `match`, the children a group's control is made of) writes a
    /// disabling row.
    fn paints_a_radio(&self, nodes: &[Node]) -> Result<bool, LowerError> {
        for node in nodes {
            let paints = match node {
                Node::Element { tag, attrs, .. }
                    if tag == "button" && literal(attrs, "role") == Some("radio") =>
                {
                    let class = self.class_rows(attrs)?.map(|(_, r)| r).unwrap_or_default();
                    class
                        .iter()
                        .chain(attrs)
                        .any(|a| rows(a).into_iter().any(crate::fields::disables))
                }
                Node::Element { .. } | Node::Use { .. } | Node::Children { .. } => false,
                node => {
                    let [first, second] = node.child_lists();
                    self.paints_a_radio(first)? || self.paints_a_radio(second)?
                }
            };
            if paints {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Why a default button is bare (LLP 1116.014 D1): the edit that fixes it
/// depends on which.
enum Bare {
    /// The face or an attribute on it: a native button's own.
    Face,
    /// An attribute of the button, as written, that CSS UI 4 §7.2.1 says
    /// drops the platform's appearance.
    Drops(String),
    /// Where it stands, or an attribute a native button lacks.
    Place,
    /// `buttonStyle` itself, which names its fix.
    Style,
}

/// A `buttonStyle` on a bare button: the edit that keeps the native button,
/// when there is one, then the edit that makes the custom face knowingly
/// custom, then why it is bare.
fn button_style_edit(kind: &Bare, reason: &str) -> String {
    let custom =
        "for a custom face, remove `buttonStyle` (or write `appearance=\"none\"` without it)";
    match kind {
        // The reason leads: for the face it names the edit that keeps what
        // the attribute was for (LLP 1116.018).
        Bare::Face => format!(
            "{reason}. A native button's face is `text`s and a symbol `image`, the symbol sized by `font-size` on the `image` (`font-size=\"-exact-title3\"`); {custom}"
        ),
        Bare::Drops(written) => format!(
            "to keep the native button, remove `{written}` (it drops the platform's appearance); {custom}"
        ),
        Bare::Place => format!("{custom}. This button is bare: {reason}"),
        Bare::Style => reason.to_owned(),
    }
}
