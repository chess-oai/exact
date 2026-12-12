//! A handler attribute: its action named, its arity and payload types
//! checked against the event (LLP 1006 §8, LLP 1017 P1b), its bound
//! arguments lowered.
use crate::{err, LowerError, Lowerer};
use contract_syntax::{Attr, Expr};
use contract_types::{Scope, Ty};
use exact_plan::{ActionsId, Code, EventKind};
pub(crate) mod swipe;

/// `toggle` written on an element with no `popover`. HTML fires `toggle` at
/// a popover as it opens or closes, never at the button that opens it, and
/// every host dispatches it only to an element with `popover`, so here the
/// handler would never run. On a `button` it would also cost the button
/// its native face: a native button takes no `toggle` (LLP 1069.011 D5).
pub(crate) fn unheard_toggle(tag: &str, attrs: &[Attr], a: &Attr) -> Option<LowerError> {
    if a.name != "toggle" || attrs.iter().any(|a| a.name == "popover") {
        return None;
    }
    let instead = if tag == "dialog" {
        "a `dialog` says it closed with `close`"
    } else {
        "to act when it is pressed, use `press`"
    };
    Some(LowerError {
        id: "lower-handler-tag",
        message: format!("`toggle` fires at a popover as it opens or closes (HTML's `ToggleEvent`), never at the button that opens it, and this `{tag}` has no `popover`, so its `toggle` would never run. Write `toggle=` on the element with `popover` (its `newState` says which way it went); {instead}"),
        span: a.span,
    })
}

pub(crate) fn check_composition_type(attrs: &[Attr], value: &Expr) -> Result<(), LowerError> {
    if let Some(handler) = attrs.iter().find(|attr| {
        matches!(attr.name.as_str(), "compositionstart" | "compositionend")
            && !composition_input_type(value)
    }) {
        return err(
            "lower-attr-tag",
            format!(
                "`{}` requires a text, search, email, url or tel input",
                handler.name
            ),
            handler.span,
        );
    }
    Ok(())
}

fn composition_input_type(value: &Expr) -> bool {
    match value {
        Expr::Str(kind, _) => matches!(
            kind.as_str(),
            "" | "text" | "search" | "email" | "url" | "tel"
        ),
        Expr::Ternary(_, yes, no, _)
        | Expr::Match {
            some: yes,
            none: no,
            ..
        } => composition_input_type(yes) && composition_input_type(no),
        Expr::Let { body, .. } => composition_input_type(body),
        _ => false,
    }
}

impl Lowerer<'_> {
    /// A panel link has one default action across hosts. Keeping its destination in
    /// that action also prevents a browser from following it before hydration.
    pub(crate) fn panel_link(
        &mut self,
        tag: &str,
        kind: &Attr,
        attrs: &[Attr],
        scope: &Scope,
        locals: u16,
    ) -> Result<(ActionsId, Vec<Code>), LowerError> {
        let attr = |name| attrs.iter().rev().find(|a| a.name == name);
        let (Some(href), Some(target)) = (attr("href"), attr("target")) else {
            return err(
                "lower-attr-value",
                "`windowKind` requires a link with an href and a named target",
                kind.span,
            );
        };
        if tag != "link"
            || !matches!(&kind.value, Expr::Str(s, _) if s == "panel")
            || attr("press").is_some()
        {
            return err(
                "lower-attr-value",
                "`windowKind=\"panel\"` belongs on a link whose press opens the panel",
                kind.span,
            );
        }
        if matches!(&target.value, Expr::Str(s, _) if s.is_empty() || s == "main" || s.starts_with('_'))
        {
            return err(
                "lower-attr-value",
                "a panel target must name a secondary window",
                target.span,
            );
        }
        let mut args = Vec::new();
        for (a, prop) in [
            (href, exact_kernel::PropId::Href),
            (target, exact_kernel::PropId::Target),
        ] {
            let (code, ty) = self.typed_code(&a.value, scope, locals)?;
            crate::values::check_prop_value(&a.name, &a.value, a.span, prop, &ty)?;
            args.push(code);
        }
        let action = if let Some(action) = self.panel_action {
            action
        } else {
            let mut asm = exact_plan::asm::Asm::new();
            asm.load_param(0)
                .load_param(1)
                .command(self.b.str("panel"), 2);
            let body = self.b.code(asm);
            let string = self.ty_id(&Ty::String)?;
            let action =
                self.b
                    .action("#panel", &[("href", string), ("target", string)], &[], body);
            self.panel_action = Some(action);
            action
        };
        Ok((action, args))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handler(
        &mut self,
        tag: &str,
        event: &str,
        control: Option<&str>,
        a: &Attr,
        scope: &Scope,
        locals: u16,
        handlers: &mut Vec<(EventKind, ActionsId, Vec<Code>)>,
    ) -> Result<(), LowerError> {
        // HTML submits implicitly from a single-line input, never a
        // textarea, whose Enter breaks the line: one behaviour on
        // every host (kanban F21, chat F2 in the x2apps diaries).
        if event == "submit" && tag == "textarea" {
            return err(
                "lower-handler-tag",
                "a `textarea` has no `submit`: its Enter breaks the line, as HTML's does; for Enter to send, take the key's event (`key=compose` with `action compose(k: string, e: KeyboardEvent)`) and, when `k == \"Enter\" and not e.shiftKey`, send and call `preventDefault()`",
                a.span,
            );
        }
        if matches!(event, "compositionstart" | "compositionend")
            && !matches!(control, Some("field" | "atoms"))
        {
            return err(
                "lower-attr-tag",
                format!("`{event}` requires a plain text input or textarea"),
                a.span,
            );
        }
        if (event == "beforeinput" || event == "selectionchange" && tag != "text")
            && !contract_syntax::edits_text(control)
        {
            return err(
                "lower-attr-tag",
                format!("`{event}` requires a plain text input or textarea"),
                a.span,
            );
        }
        let (name, args): (&str, &[Expr]) = match &a.value {
            Expr::Ident(n, _) => (n, &[]),
            Expr::Call(n, args, _) => (n, args),
            _ => {
                return err(
                    "lower-handler",
                    "a handler is an action name or `action(args)`",
                    a.span,
                )
            }
        };
        let Some(ai) = self.action_names.get(name).copied() else {
            return err(
                "lower-unknown-action",
                format!("`{name}` is not an action of the root"),
                a.span,
            );
        };
        // The view is inlined, so a handler behind a child's `action`
        // prop names the real action here: its arity is checked now,
        // not at dispatch (LLP 1006 §8's circle-back; LLP 1017 P1b).
        let valid = contract_analyze::handler_accepts(
            contract_syntax::typed_event(event, control),
            args.len(),
            &self.types.components[0].actions[ai],
        );
        if !valid {
            let params: Vec<(String, Ty)> = (self.root.actions[ai].params.iter())
                .map(|p| p.name.clone())
                .zip(self.types.components[0].actions[ai].iter().cloned())
                .collect();
            let arg_types: Vec<Option<Ty>> = args
                .iter()
                .map(|a| contract_types::infer(a, scope, &self.types.shapes).ok())
                .collect();
            return err(
                "lower-handler-arity",
                contract_analyze::handler_arity_message(
                    event, control, name, args, &params, &arg_types,
                ),
                a.span,
            );
        }
        // Then optionally its `ReorderEvent` (LLP 1094 D2), which the
        // arity rule holds to its type.
        if event == "reorderdrop"
            && self.types.components[0].actions[ai][args.len()..]
                .get(..2)
                .is_none_or(|p| p != [Ty::String, Ty::Option(Box::new(Ty::String))])
        {
            return err(
                "lower-handler-type",
                "`reorderdrop` supplies string and option<string>, then optionally a `ReorderEvent`",
                a.span,
            );
        }
        if matches!(
            event,
            "pan"
                | "panrelease"
                | "pinch"
                | "pinchrelease"
                | "heightrelease"
                | "transformgeometry"
                | "transformrelease"
                | "visiblerangechange"
        ) && self.types.components[0].actions[ai][args.len()..]
            .iter()
            .any(|ty| *ty != Ty::Number)
        {
            return err(
                "lower-handler-type",
                format!("`{event}` supplies only numeric payload parameters"),
                a.span,
            );
        }
        let mut codes = Vec::new();
        for arg in args {
            codes.push(self.expr_code(arg, scope, locals)?);
        }
        let kind = EventKind::from_name(event).expect("tag table admitted an unknown handler");
        handlers.push((kind, self.actions[ai], codes));
        Ok(())
    }
}
