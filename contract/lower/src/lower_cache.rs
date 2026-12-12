//! Intra-compile memoization for pure lowering checks that repeat across many
//! uses of the same component or `style` class (such as literal CSS grammar
//! validation via `StyleProps::set_dynamic`).
//!
//! Scoped by RAII [`Scope`] to a single `lower_body` invocation after theme,
//! color-profile, and font declarations are fixed, so entries can never leak
//! across compilations or observe stale theme/profile state.

use crate::{controls, Origin};
use contract_syntax::{Attr, Expr};
use exact_kernel::{StyleId, StyleProps, StyleValue, StyleValueError};
use exact_plan::{BindingKind, BindingsRow};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Hash, PartialEq, Eq)]
pub(crate) enum LiteralVal {
    Num(u64),
    Bool(bool),
    Str(Box<str>),
}

#[derive(Hash, PartialEq, Eq)]
pub(crate) struct AttrKey {
    tag: Box<str>,
    control: Option<Box<str>>,
    name: Box<str>,
    val: LiteralVal,
    written: bool,
    whole: bool,
    authored_whole: bool,
    in_svg: bool,
}

#[derive(Default)]
struct State {
    active: bool,
    nums: HashSet<(StyleId, u64)>,
    texts: HashMap<StyleId, HashSet<Box<str>>>,
    attrs: HashMap<AttrKey, Vec<BindingsRow>>,
}

thread_local! {
    static CACHE: RefCell<State> = RefCell::new(State::default());
}

/// Active guard for a single lowering pass; restores prior state on drop.
pub(crate) struct Scope {
    prev: State,
}

impl Drop for Scope {
    fn drop(&mut self) {
        CACHE.with(|c| {
            *c.borrow_mut() = std::mem::take(&mut self.prev);
        });
    }
}

/// Enter a fresh per-lowering validation cache scope.
pub(crate) fn scope() -> Scope {
    let prev = CACHE.with(|c| {
        std::mem::replace(
            &mut *c.borrow_mut(),
            State {
                active: true,
                nums: HashSet::new(),
                texts: HashMap::new(),
                attrs: HashMap::new(),
            },
        )
    });
    Scope { prev }
}

/// Validate `v` for style row `row` through `StyleProps::set_dynamic`,
/// memoizing accepted literal values for the active lowering pass.
/// Refusals are never cached so diagnostics remain exact at every call site.
pub(crate) fn check_style(row: StyleId, v: &StyleValue<'_>) -> Result<(), StyleValueError> {
    let hit = CACHE.with(|c| {
        let state = c.borrow();
        if !state.active {
            return false;
        }
        match v {
            StyleValue::Number(n) => state.nums.contains(&(row, n.to_bits())),
            StyleValue::Text(t) => state
                .texts
                .get(&row)
                .is_some_and(|s| s.contains(t.as_ref())),
            _ => false,
        }
    });
    if hit {
        return Ok(());
    }
    let mut probe = StyleProps::default();
    probe.set_dynamic(row, v)?;
    CACHE.with(|c| {
        let mut state = c.borrow_mut();
        if !state.active {
            return;
        }
        match v {
            StyleValue::Number(n) => {
                state.nums.insert((row, n.to_bits()));
            }
            StyleValue::Text(t) => {
                state
                    .texts
                    .entry(row)
                    .or_default()
                    .insert(Box::from(t.as_ref()));
            }
            _ => {}
        }
    });
    Ok(())
}

/// Build a memoization key for a pure literal CSS style attribute lowered with
/// no custom font context. Returns `None` for any attribute that may emit
/// handlers, props, surfaces, theme/var token diagnostics, or font/asset side
/// effects.
pub(crate) fn attr_key(
    tag: &str,
    control: Option<&str>,
    a: &Attr,
    font: &[crate::FontUse],
    whole: bool,
    authored_whole: bool,
    in_svg: bool,
) -> Option<AttrKey> {
    if !font.is_empty() {
        return None;
    }
    if matches!(
        a.name.as_str(),
        "decorations"
            | "atoms"
            | "atomFaces"
            | "keep-mounted"
            | "font"
            | "font-family"
            | "animation"
            | "animation-name"
            | "exit-animation"
            | "background-image"
            | "content"
            | "transform"
            | "backdrop-filter"
            | "-exact-backdrop-filter"
            | "color-scheme"
            | "class"
            | "id"
            | "testId"
            | "surface"
            | "mask"
            | "clip-path"
            | "title"
            | "-exact-menu"
    ) {
        return None;
    }
    let val = match &a.value {
        Expr::Number(n, _) => LiteralVal::Num(n.to_bits()),
        Expr::Bool(b, _) => LiteralVal::Bool(*b),
        Expr::Str(s, _) if !s.contains("var(") => LiteralVal::Str(Box::from(s.as_str())),
        _ => return None,
    };
    if !matches!(
        crate::tags::attr_valued(&a.name, &a.value),
        Some(
            crate::tags::AttrTarget::Styles(_)
                | crate::tags::AttrTarget::Shorthand
                | crate::tags::AttrTarget::Flex
        )
    ) {
        return None;
    }
    Some(AttrKey {
        tag: Box::from(tag),
        control: control.map(Box::from),
        name: Box::from(a.name.as_str()),
        val,
        written: a.written,
        whole,
        authored_whole,
        in_svg,
    })
}

/// Look up cached bindings for a pure literal style attribute in the active scope.
pub(crate) fn attr_get(key: &AttrKey, into: &mut Vec<BindingsRow>) -> bool {
    CACHE.with(|c| {
        let state = c.borrow();
        if !state.active {
            return false;
        }
        let Some(rows) = state.attrs.get(key) else {
            return false;
        };
        into.extend_from_slice(rows);
        true
    })
}

/// Store lowered bindings for a pure literal style attribute in the active scope.
pub(crate) fn attr_put(key: AttrKey, rows: &[BindingsRow]) {
    CACHE.with(|c| {
        let mut state = c.borrow_mut();
        if state.active {
            state.attrs.insert(key, rows.to_vec());
        }
    });
}

/// Deduplicate a node's bindings in cascade order (last write wins while
/// preserving first occurrence slot and conditional-class fallback layering).
/// Uses linear slot lookup to avoid per-node BTreeMap heap allocations.
pub(crate) fn dedup_bindings(
    bindings: &mut Vec<BindingsRow>,
    origins: &mut Option<Vec<Origin>>,
    fallbacks: &[bool],
    control_sizes: &mut Vec<Option<controls::ControlRowBinding>>,
) {
    if bindings.len() <= 1 {
        return;
    }
    let n = bindings.len();
    let mut out: Vec<BindingsRow> = Vec::with_capacity(n);
    let mut out_origins: Option<Vec<Origin>> =
        origins.as_ref().map(|o| Vec::with_capacity(o.len()));
    let mut out_cs: Vec<Option<controls::ControlRowBinding>> = Vec::with_capacity(n);
    let mut alive: Vec<bool> = Vec::with_capacity(n);
    type CascadeSlot = ((u8, u16), Option<usize>, Option<usize>);
    let mut slots: Vec<CascadeSlot> = Vec::with_capacity(n);
    let mut orig_iter = origins.take().map(Vec::into_iter);
    for (index, b) in std::mem::take(bindings).into_iter().enumerate() {
        let origin = orig_iter.as_mut().and_then(Iterator::next);
        let cs = control_sizes[index];
        let key = (b.kind as u8, crate::anchor_inset::cascade_row(&b));
        let pos = match slots.iter().position(|(k, ..)| *k == key) {
            Some(p) => p,
            None => {
                slots.push((key, None, None));
                slots.len() - 1
            }
        };
        let (_, implied_slot, written_slot) = &mut slots[pos];
        let target = if b.kind == BindingKind::Style && b.written && fallbacks[index] {
            match *written_slot {
                Some(slot) => Some(slot),
                None => {
                    *written_slot = Some(out.len());
                    None
                }
            }
        } else {
            let reuse = match (implied_slot.take(), written_slot.take()) {
                (Some(a), Some(c)) => {
                    alive[c] = false;
                    Some(a)
                }
                (Some(a), None) | (None, Some(a)) => Some(a),
                (None, None) => None,
            };
            let slot = reuse.unwrap_or(out.len());
            if b.kind == BindingKind::Style && !b.written {
                *implied_slot = Some(slot);
            } else {
                *written_slot = Some(slot);
            }
            reuse
        };
        match target {
            Some(slot) => {
                out[slot] = b;
                out_cs[slot] = cs;
                if let (Some(o), Some(orig)) = (&mut out_origins, origin) {
                    o[slot] = orig;
                }
            }
            None => {
                out.push(b);
                out_cs.push(cs);
                alive.push(true);
                if let (Some(o), Some(orig)) = (&mut out_origins, origin) {
                    o.push(orig);
                }
            }
        }
    }
    fn keep<T>(v: &mut Vec<T>, alive: &[bool]) {
        let mut i = alive.iter();
        v.retain(|_| *i.next().unwrap());
    }
    keep(&mut out, &alive);
    keep(&mut out_cs, &alive);
    if let Some(o) = &mut out_origins {
        keep(o, &alive);
    }
    *bindings = out;
    *origins = out_origins;
    *control_sizes = out_cs;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_caches_accepted_literals_and_drops_cleanly() {
        exact_kernel::style::link_all();
        {
            let _guard = scope();
            assert!(check_style(StyleId::PaddingTop, &StyleValue::Number(8.0)).is_ok());
            assert!(check_style(StyleId::PaddingTop, &StyleValue::Number(8.0)).is_ok());
            assert!(check_style(
                StyleId::BackgroundColor,
                &StyleValue::Text("#2563eb".into())
            )
            .is_ok());
            assert!(check_style(
                StyleId::BackgroundColor,
                &StyleValue::Text("#2563eb".into())
            )
            .is_ok());
            // Invalid values are refused every time and never cached.
            assert!(
                check_style(StyleId::PaddingTop, &StyleValue::Text("not-a-len".into())).is_err()
            );
            assert!(
                check_style(StyleId::PaddingTop, &StyleValue::Text("not-a-len".into())).is_err()
            );
            CACHE.with(|c| {
                let s = c.borrow();
                assert!(s.active);
                assert!(s.nums.contains(&(StyleId::PaddingTop, 8.0_f64.to_bits())));
                assert!(s
                    .texts
                    .get(&StyleId::BackgroundColor)
                    .is_some_and(|set| set.contains("#2563eb")));
            });
        }
        CACHE.with(|c| {
            let s = c.borrow();
            assert!(!s.active);
            assert!(s.nums.is_empty());
            assert!(s.texts.is_empty());
            assert!(s.attrs.is_empty());
        });
    }

    #[test]
    fn attr_cache_isolates_authored_whole_and_skips_var_tokens() {
        let span = contract_syntax::Span::default();
        let plain = Attr {
            name: "padding".into(),
            value: Expr::Number(8.0, span),
            span,
            written: true,
        };
        let var_attr = Attr {
            name: "color".into(),
            value: Expr::Str("var(--ink)".into(), span),
            span,
            written: true,
        };
        assert!(attr_key("button", None, &var_attr, &[], true, true, false).is_none());

        let _guard = scope();
        let k_whole = attr_key("button", None, &plain, &[], true, true, false).unwrap();
        let k_prop = attr_key("button", None, &plain, &[], true, false, false).unwrap();
        let mut b = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let code0 = b.constant(&exact_plan::Value::Number(8.0));
        let row = BindingsRow {
            kind: BindingKind::Style,
            id: StyleId::PaddingTop as u16,
            expr: code0,
            written: true,
        };
        attr_put(k_whole, &[row]);
        let mut hit = Vec::new();
        assert!(attr_get(
            &attr_key("button", None, &plain, &[], true, true, false).unwrap(),
            &mut hit
        ));
        assert_eq!(hit.len(), 1);
        assert!(!attr_get(&k_prop, &mut hit));
    }

    #[test]
    fn dedup_bindings_preserves_first_slot_and_fallback_layering() {
        let mut b = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let c1 = b.constant(&exact_plan::Value::Number(1.0));
        let c2 = b.constant(&exact_plan::Value::Number(2.0));
        let c3 = b.constant(&exact_plan::Value::Number(3.0));
        let c4 = b.constant(&exact_plan::Value::Number(4.0));
        let row = |id: StyleId, expr: exact_plan::Code, written: bool| BindingsRow {
            kind: BindingKind::Style,
            id: id as u16,
            expr,
            written,
        };
        let mut bindings = vec![
            row(StyleId::PaddingTop, c1, false),
            row(StyleId::TextColor, c2, true),
            row(StyleId::PaddingTop, c3, true),
            row(StyleId::PaddingTop, c4, true),
        ];
        let mut origins: Option<Vec<Origin>> = None;
        let fallbacks = vec![false, false, true, false];
        let mut cs = vec![None; bindings.len()];
        dedup_bindings(&mut bindings, &mut origins, &fallbacks, &mut cs);
        // Final non-fallback write replaces the implied slot and drops the fallback layer.
        assert_eq!(bindings.len(), 2);
        assert_eq!(bindings[0].id, StyleId::PaddingTop as u16);
        assert_eq!(bindings[0].expr, c4);
        assert_eq!(bindings[1].id, StyleId::TextColor as u16);
    }
}
