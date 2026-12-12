//! Text fields default to the platform's control (LLP 1104 r8 D1, D2).
//! Appearance is decided once from the merged, expanded bindings: any
//! background, border or radius row makes a default field the bare box.

use crate::{err, LowerError, Lowerer};
use contract_syntax::{Attr, Expr, Span};
use exact_kernel::StyleId;
use exact_plan::{BindingKind, BindingsRow};

/// The surface a plan is lowered for. Field appearance is the same on
/// every surface; the compiler driver checks what the terminal and the
/// watch admit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    /// The web and native GUI hosts.
    #[default]
    Web,
    /// The terminal host (LLP 1101).
    Terminal,
    /// An app's watchOS entry (LLP 1126.002 D4): a GUI plan that the watch's
    /// driver alone draws, whatever other targets the app ships.
    Watch,
}

const TYPES: &[&str] = &[
    "text", "email", "password", "search", "tel", "url", "number",
];

/// Whether `kind` is one of HTML's single-line text-field input types.
pub(crate) fn is_text_type(kind: &str) -> bool {
    TYPES.iter().any(|k| kind.eq_ignore_ascii_case(k))
}

/// Whether an `input`'s merged attributes resolve to a native text-field type
/// (absent `type`, a text-field literal, or a choice whose reachable arms are
/// all text-field literals).
pub(crate) fn is_text_input<'a>(attrs: impl IntoIterator<Item = &'a Attr>) -> bool {
    crate::controls::resolve_input_type(attrs) == crate::controls::ResolvedInputType::TextField
}

fn field(tag: &str, attrs: &[Attr]) -> bool {
    let last = |name: &str| attrs.iter().rev().find(|a| a.name == name);
    match tag {
        "textarea" => {
            last("markup").is_none_or(|a| matches!(&a.value, Expr::Str(m, _) if m == "none"))
        }
        "input" => is_text_input(attrs),
        _ => false,
    }
}

fn always_none(value: &Expr) -> bool {
    match value {
        Expr::Str(v, _) => v == "none",
        Expr::Ternary(_, yes, no, _)
        | Expr::Match {
            some: yes,
            none: no,
            ..
        } => always_none(yes) && always_none(no),
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => always_none(body),
        _ => false,
    }
}

/// A part on an element that has none: `::placeholder`'s `color` (LLP 1104
/// D3) colours a text field's placeholder, and only a text field has one;
/// `::backdrop` (LLP 1035.001 D11) is what lies beneath a modal `dialog`.
pub(crate) fn part_refusal(name: &str, tag: &str, control: Option<&str>) -> Option<String> {
    if name.starts_with("::backdrop ") && tag != "dialog" {
        return Some(format!(
            "`::backdrop` is what lies beneath a modal `dialog`; `{tag}` has none"
        ));
    }
    let field = control == Some("field") || tag == "textarea";
    (name.starts_with("::placeholder ") && !field).then(|| {
        let what = control.filter(|_| tag == "input").map_or(format!("`{tag}`"), |c| format!("an `input` of type `{c}`"));
        format!("`::placeholder` colours a text field's placeholder (an `input` of a text type, a `textarea`); {what} has none")
    })
}

/// What an author may write in a part, and how to write a placeholder's
/// colour (LLP 1104 D3): CSS's `::placeholder` block, and `color` alone in
/// it; a backdrop's `background-color` and `backdrop-filter` (LLP 1035.001 D11).
pub(crate) fn part_hint(name: &str) -> Option<String> {
    const BLOCK: &str = "`::placeholder` on its own line under the field (or in a `style`), then `color=\"#6b7280\"` indented beneath it, CSS's `::placeholder { color }`";
    if let Some(property) = name.strip_prefix("::placeholder ") {
        return Some(format!(
            "; `::placeholder` admits only `color` for now, not `{property}`"
        ));
    }
    if let Some(property) = name.strip_prefix("::backdrop ") {
        let form = if property == "opacity" {
            "; the colour's alpha is the opacity (for example `background-color=\"rgba(0, 0, 0, 0.4)\"`)"
        } else {
            ""
        };
        return Some(format!(
            "; `::backdrop` admits only `background-color` and `backdrop-filter`, not `{property}`{form}"
        ));
    }
    matches!(
        name,
        "placeholder-color"
            | "-exact-placeholder-color"
            | "placeholderColor"
            | "placeholderTextColor"
    )
    .then(|| format!("; a placeholder's colour is {BLOCK}"))
}

/// CSS UI 4 §7.2.1's appearance-disabling longhands that Contract has.
pub(crate) fn disables(id: StyleId) -> bool {
    use StyleId::*;
    matches!(
        id,
        BackgroundColor
            | BackgroundImage
            | BorderWidthTop
            | BorderWidthRight
            | BorderWidthBottom
            | BorderWidthLeft
            | BorderStyleTop
            | BorderStyleRight
            | BorderStyleBottom
            | BorderStyleLeft
            | BorderColorTop
            | BorderColorRight
            | BorderColorBottom
            | BorderColorLeft
            | BorderRadiusTopLeft
            | BorderRadiusTopRight
            | BorderRadiusBottomRight
            | BorderRadiusBottomLeft
    )
}

impl Lowerer<'_> {
    /// Called only for a final TextInput, after class merge and shorthand
    /// expansion. Excluded types and the Markdown editor always get `none`;
    /// an admitted default field gets no appearance binding unless devolved.
    /// Returns whether the resulting field uses the platform control font.
    pub(crate) fn field_appearance(
        &mut self,
        tag: &str,
        attrs: &[Attr],
        span: Span,
        bindings: &mut Vec<BindingsRow>,
    ) -> Result<bool, LowerError> {
        let appearance = attrs.iter().rev().find(|a| a.name == "appearance");
        let native = field(tag, attrs);
        let explicit = if native {
            match appearance {
                None => None,
                Some(a) => match &a.value {
                    Expr::Str(v, _) if matches!(v.as_str(), "auto" | "none" | "textfield") => {
                        Some(v.as_str())
                    }
                    _ => return err(
                        "lower-appearance",
                        "a text field's `appearance` is a literal: `\"auto\"` (the platform's own field), `\"textfield\"` (the same, without a number field's stepper) or `\"none\"` (the bare box). To switch between them, write `if` with two fields",
                        a.span,
                    ),
                },
            }
        } else {
            None
        };
        let rows: std::collections::BTreeSet<_> = bindings
            .iter()
            .filter(|b| b.kind == BindingKind::Style)
            .filter_map(|b| StyleId::from_bit(u32::from(b.id)))
            .filter(|&id| disables(id))
            .collect();
        if matches!(explicit, Some("auto" | "textfield")) {
            for row in &rows {
                let name =
                    crate::vocab::style_longhand(*row).expect("a disabling row has a CSS longhand");
                self.errors.push(LowerError {
                    id: "lower-appearance",
                    message: format!("`{}`: a native field draws its own background, border and corners; to draw your own, write `appearance=\"none\"`", name),
                    span: attrs.iter().find(|a| {
                        match crate::tags::attr(&a.name) {
                            Some(crate::tags::AttrTarget::Styles(ids)) => ids.contains(row),
                            Some(crate::tags::AttrTarget::Shorthand) => crate::shorthands::rows(&a.name).contains(row),
                            _ => false,
                        }
                    }).map_or(span, |a| a.span),
                });
            }
        }
        // A non-native field's authored `none`, in every branch, already
        // supplies its appearance. An implied row after it would replace
        // the author's bit (LLP 1115.000 D2).
        let said = !native && appearance.is_some_and(|a| a.written && always_none(&a.value));
        if (!native && !said) || (native && explicit.is_none() && !rows.is_empty()) {
            let none = self.fixed(true, "none");
            bindings.push(crate::style_row(StyleId::Appearance, none, crate::IMPLIED));
        }
        Ok(native && explicit != Some("none") && (explicit.is_some() || rows.is_empty()))
    }
}
