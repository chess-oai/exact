//! Missing-token rewording on authored style rows, shorthands, CSS math,
//! grid tracks and branch/prop leaves (#3272).
//!
//! When an authored length, colour or shorthand literal (directly on an
//! element, in a style, across `?:`/`match`/`let` arms, or substituted from a
//! component argument) fails grammar validation and names an unknown declarable
//! Forma token, reword the refusal as `forma-unknown-token` at the literal's
//! span while preserving malformed-side and non-grammar refusals.

use super::{packages, role_named, scan, RESERVED};
use crate::{LowerError, Lowerer};
use contract_syntax::{Attr, Expr, File, Span};
use exact_forma as forma;
use exact_kernel::{style, StyleId, StyleValue};
use std::collections::{BTreeSet, HashMap, HashSet};

thread_local! {
    /// Design-presence state, pre-fold token/icon/dial/param names (`None` if
    /// `app.forma` failed to parse), unparsed package namespaces, and loaded
    /// library namespaces for the last design lowered on this thread.
    static KNOWN: std::cell::RefCell<KnownTokens> = std::cell::RefCell::new(KnownTokens {
        state: DesignState::NotLoaded,
        declared: None,
        unparsed_package_namespaces: HashSet::new(),
        library_namespaces: HashSet::new(),
    });
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum DesignState {
    /// The app supplied `app.forma` or an inline `theme`.
    Present,
    /// Default discovery searched for `app.forma` (`app.contract`) and found none.
    MissingAppForma,
    /// This build loaded no app design (non-`app.contract` entry or in-memory text).
    #[default]
    NotLoaded,
}

#[derive(Default)]
pub(super) struct KnownTokens {
    pub(super) state: DesignState,
    pub(super) declared: Option<HashSet<String>>,
    pub(super) unparsed_package_namespaces: HashSet<String>,
    pub(super) library_namespaces: HashSet<String>,
}

pub(super) fn record_known(
    file: &File,
    params: &[crate::params::ParamToken],
    designed: Option<&forma::Design>,
) {
    let state = if file.design.is_some() || file.theme.is_some() {
        DesignState::Present
    } else if file.design_searched {
        DesignState::MissingAppForma
    } else {
        DesignState::NotLoaded
    };
    let mut library_namespaces = HashSet::new();
    let mut unparsed_package_namespaces = HashSet::new();
    let mut pre_declared: HashSet<String> = params.iter().map(|p| p.token.clone()).collect();
    if let Some(theme) = &file.theme {
        pre_declared.extend(theme.entries.iter().map(|e| e.name.clone()));
    }
    let mut app_unparsed = false;
    for source in &file.package_designs {
        let ns = source.package.as_deref().map(packages::namespace);
        if let (Some(pkg), Some(ns)) = (source.package.as_deref(), ns) {
            if file.library_packages.iter().any(|p| p == pkg) {
                library_namespaces.insert(ns.to_string());
            }
        }
        match forma::parse(&source.text) {
            Ok(pkg_design) => note_design_names(&mut pre_declared, &pkg_design),
            Err(_) => match ns {
                Some(ns) => {
                    unparsed_package_namespaces.insert(ns.to_string());
                }
                None => app_unparsed = true,
            },
        }
    }
    if designed.is_none() && file.design.is_some() {
        app_unparsed = true;
    }
    if let Some(design) = designed {
        note_design_names(&mut pre_declared, design);
    }
    set_known(KnownTokens {
        state,
        declared: (!app_unparsed).then_some(pre_declared),
        unparsed_package_namespaces,
        library_namespaces,
    });
}

pub(super) fn set_known(known: KnownTokens) {
    KNOWN.with(|k| *k.borrow_mut() = known);
}

pub(super) fn take_known() -> KnownTokens {
    KNOWN.with(|k| std::mem::take(&mut *k.borrow_mut()))
}

#[cfg(test)]
pub(super) fn with_known<R>(f: impl FnOnce(&KnownTokens) -> R) -> R {
    KNOWN.with(|k| f(&k.borrow()))
}

pub(super) fn note_design_names(out: &mut HashSet<String>, design: &forma::Design) {
    out.extend(design.tokens.iter().map(|t| t.name.value.clone()));
    out.extend(design.icons.iter().map(|i| i.name.value.clone()));
    out.extend(design.dials.iter().map(|d| d.name.value.clone()));
}

fn under_namespace(text: &str, namespaces: &HashSet<String>) -> bool {
    namespaces.iter().any(|ns| {
        text.strip_prefix(ns.as_str())
            .is_some_and(|rest| rest.starts_with('.'))
    })
}

/// Pre-inline authored string literals across `file`'s styles, functions,
/// derives, elements, component arguments and `match` subjects (including
/// `:state` rows and excluding `::part` rows, `var(...)`-rewritten literals
/// and template-folded strings), indexed by `(val_span, raw)` for O(1) lookup
/// without string clones.
pub(crate) struct WholeLiterals<'a> {
    entries: HashSet<(Span, &'a str)>,
}

impl<'a> WholeLiterals<'a> {
    pub(crate) fn collect_file(file: &'a File) -> Self {
        fn drain_exprs<'a>(
            out: &mut HashSet<(Span, &'a str)>,
            work: &mut Vec<&'a Expr>,
            rewritten: &BTreeSet<Span>,
        ) {
            while let Some(expr) = work.pop() {
                match expr {
                    Expr::Str(raw, val_span) => {
                        if !rewritten.contains(val_span) {
                            out.insert((*val_span, raw.as_str()));
                        }
                    }
                    Expr::Ternary(_, yes, no, _) => work.extend([no.as_ref(), yes.as_ref()]),
                    Expr::Match {
                        subject,
                        some,
                        none,
                        ..
                    } => work.extend([none.as_ref(), some.as_ref(), subject.as_ref()]),
                    Expr::Let { value, body, .. } => work.extend([body.as_ref(), value.as_ref()]),
                    Expr::Typed(inner, ..)
                    | Expr::Some(inner, _)
                    | Expr::NamedArg(_, inner, _)
                    | Expr::Unary(_, inner, _) => work.extend([inner.as_ref()]),
                    Expr::Call(_, items, _) | Expr::List(items, _) => work.extend(items),
                    Expr::Binary(_, left, right, _) => work.extend([right.as_ref(), left.as_ref()]),
                    Expr::Member(base, _, _) => work.extend([base.as_ref()]),
                    Expr::Arrow { body, .. } => work.extend([body.as_ref()]),
                    // Template-folded strings are never authored literals.
                    Expr::Template(..)
                    | Expr::Number(..)
                    | Expr::Bool(..)
                    | Expr::None(_)
                    | Expr::Ident(..) => {}
                }
            }
        }
        fn collect_authored_attrs<'a>(
            out: &mut HashSet<(Span, &'a str)>,
            rows: &'a [Attr],
            rewritten: &BTreeSet<Span>,
        ) {
            let mut work = Vec::from_iter([]);
            for a in rows {
                if a.written && !a.name.starts_with("::") && !rewritten.contains(&a.span) {
                    work.extend([&a.value]);
                }
            }
            drain_exprs(out, &mut work, rewritten);
        }
        fn collect_authored_use_args<'a>(
            out: &mut HashSet<(Span, &'a str)>,
            rows: &'a [Attr],
            rewritten: &BTreeSet<Span>,
        ) {
            let mut work = Vec::from_iter([]);
            for a in rows {
                if !rewritten.contains(&a.span) {
                    work.extend([&a.value]);
                }
            }
            drain_exprs(out, &mut work, rewritten);
        }
        fn collect_authored_expr<'a>(
            out: &mut HashSet<(Span, &'a str)>,
            expr: &'a Expr,
            rewritten: &BTreeSet<Span>,
        ) {
            let mut work = vec![expr];
            drain_exprs(out, &mut work, rewritten);
        }
        // Avoid calling or passing bare names shared with other compiler functions
        // (`new`, `chain`, `attrs`, `push`): `contract-checking`'s walk census matches
        // call targets and bare identifier arguments by name across the crate.
        let mut whole_set = HashSet::from_iter([]);
        let rewritten = &file.names.var_rewritten;
        for s in &file.styles {
            collect_authored_attrs(&mut whole_set, &s.attrs, rewritten);
        }
        for f in &file.fns {
            collect_authored_expr(&mut whole_set, &f.body, rewritten);
        }
        for c in &file.components {
            for d in &c.derives {
                collect_authored_expr(&mut whole_set, &d.expr, rewritten);
            }
            for n in contract_syntax::Node::walk(&c.view) {
                match n {
                    contract_syntax::Node::Element {
                        attrs: own_attrs, ..
                    } => collect_authored_attrs(&mut whole_set, own_attrs, rewritten),
                    contract_syntax::Node::Use { args: use_args, .. } => {
                        collect_authored_use_args(&mut whole_set, use_args, rewritten)
                    }
                    contract_syntax::Node::Match { subject, .. } => {
                        collect_authored_expr(&mut whole_set, subject, rewritten)
                    }
                    _ => {}
                }
            }
        }
        if let Some(c) = &file.members {
            for d in &c.derives {
                collect_authored_expr(&mut whole_set, &d.expr, rewritten);
            }
            for n in contract_syntax::Node::walk(&c.view) {
                match n {
                    contract_syntax::Node::Element {
                        attrs: own_attrs, ..
                    } => collect_authored_attrs(&mut whole_set, own_attrs, rewritten),
                    contract_syntax::Node::Use { args: use_args, .. } => {
                        collect_authored_use_args(&mut whole_set, use_args, rewritten)
                    }
                    contract_syntax::Node::Match { subject, .. } => {
                        collect_authored_expr(&mut whole_set, subject, rewritten)
                    }
                    _ => {}
                }
            }
        }
        Self { entries: whole_set }
    }

    pub(crate) fn contains_literal(&self, span: Span, raw: &str) -> bool {
        self.entries.contains(&(span, raw))
    }

    pub(crate) fn contains_attr(&self, a: &Attr) -> bool {
        if !a.written || a.name.starts_with("::") {
            return false;
        }
        style_value_leaves(&a.value).into_iter().any(
            |leaf| matches!(leaf, Expr::Str(raw, val_span) if self.entries.contains(&(*val_span, raw.as_str()))),
        )
    }
}

/// Possible leaf expressions of a style attribute value in source order:
/// walks `?:`, `match` (resolving `some(payload)` bindings in the subject's
/// scope), `Typed` ascriptions (`enum<…>` props), and `Let` bodies (shadowing
/// the bound name without substituting a child `derive` initializer, which is
/// checked where it is bound rather than as the row's literal). Iterative,
/// O(N) with no AST cloning.
pub(crate) fn style_value_leaves<'a>(root: &'a Expr) -> Vec<&'a Expr> {
    struct ScopeSlot<'a> {
        name: &'a str,
        payload: Option<(&'a Expr, Option<usize>)>,
        outer: Option<usize>,
    }
    fn find_slot(slots: &[ScopeSlot<'_>], name: &str, mut cur: Option<usize>) -> Option<usize> {
        while let Some(i) = cur {
            if slots[i].name == name {
                return Some(i);
            }
            cur = slots[i].outer;
        }
        None
    }
    fn resolve_some<'a>(
        slots: &[ScopeSlot<'a>],
        mut e: &'a Expr,
        mut cur: Option<usize>,
    ) -> Option<(&'a Expr, Option<usize>)> {
        loop {
            match e {
                Expr::Typed(inner, ..) => e = inner,
                Expr::Some(payload, _) => return Some((payload, cur)),
                Expr::Ident(name, _) => {
                    let i = find_slot(slots, name, cur)?;
                    let (bound, bscope) = slots[i].payload?;
                    e = bound;
                    cur = bscope;
                }
                _ => return None,
            }
        }
    }
    let mut slots: Vec<ScopeSlot<'a>> = Vec::from_iter([]);
    let mut pending: Vec<(&'a Expr, Option<usize>)> = vec![(root, None)];
    let mut seen: HashSet<(usize, Option<usize>)> = HashSet::from_iter([]);
    let mut out: Vec<&'a Expr> = Vec::from_iter([]);
    while let Some((expr, cur)) = pending.pop() {
        match expr {
            Expr::Ternary(_, yes, no, _) => {
                pending.push((no, cur));
                pending.push((yes, cur));
            }
            Expr::Typed(inner, ..) => pending.push((inner, cur)),
            Expr::Let { name, body, .. } => {
                let inner = slots.len();
                slots.push(ScopeSlot {
                    name,
                    payload: None,
                    outer: cur,
                });
                pending.push((body, Some(inner)));
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                let payload = resolve_some(&slots, subject, cur);
                pending.push((none, cur));
                let inner = slots.len();
                slots.push(ScopeSlot {
                    name: var,
                    payload,
                    outer: cur,
                });
                pending.push((some, Some(inner)));
            }
            Expr::Ident(name, _) => {
                if let Some(i) = find_slot(&slots, name, cur) {
                    if let Some((payload, pscope)) = slots[i].payload {
                        if seen.insert((std::ptr::from_ref(payload).addr(), pscope)) {
                            pending.push((payload, pscope));
                        }
                        continue;
                    }
                }
                out.push(expr);
            }
            _ => out.push(expr),
        }
    }
    out
}

impl Lowerer<'_> {
    pub(crate) fn is_authored_whole(&self, a: &Attr) -> bool {
        self.whole_literals
            .get_or_init(|| WholeLiterals::collect_file(self.file))
            .contains_attr(a)
    }

    pub(crate) fn is_authored_literal(&self, span: Span, raw: &str) -> bool {
        self.whole_literals
            .get_or_init(|| WholeLiterals::collect_file(self.file))
            .contains_literal(span, raw)
    }
}

/// Map each string leaf span of an unsplit attribute value to its authored text.
pub(crate) fn authored_literals_in(expr: &Expr) -> HashMap<Span, &str> {
    let mut out = HashMap::from_iter([]);
    for leaf in style_value_leaves(expr) {
        if let Expr::Str(raw, span) = leaf {
            out.insert(*span, raw.as_str());
        }
    }
    out
}

/// Whether `text` is a Forma token name an app's `app.forma` `theme` block may
/// declare (valid Forma name, not `param.…`, not a CSS/Forma reserved word, and
/// not a colour role).
fn declarable_token_name(text: &str) -> bool {
    if !forma::is_name(text)
        || text.starts_with(crate::params::PREFIX)
        || role_named(text).is_some()
    {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    !RESERVED.contains(&lower.as_str())
        && !matches!(
            lower.as_str(),
            "from"
                | "in"
                | "alpha"
                | "transparent"
                | "currentcolor"
                | "inherit"
                | "initial"
                | "unset"
                | "revert"
                | "revert-layer"
        )
}

/// Design-presence state when `word` is a declarable Forma token name absent
/// from the pre-fold design and outside any loaded library or unparsed package
/// namespace.
pub(super) fn missing_token_state(word: &str) -> Option<DesignState> {
    if !declarable_token_name(word) || style::scale::is_base(word) {
        return None;
    }
    KNOWN.with(|k| {
        let k = k.borrow();
        let absent = k.declared.as_ref().is_some_and(|s| !s.contains(word));
        let suppressed_ns = under_namespace(word, &k.library_namespaces)
            || under_namespace(word, &k.unparsed_package_namespaces);
        (absent && !suppressed_ns).then_some(k.state)
    })
}

pub(super) fn missing_token_error(
    name: &str,
    authored: &str,
    token: &str,
    as_colour: bool,
    state: DesignState,
    span: Span,
) -> LowerError {
    const NO_APP_FORMA: &str = ". This app has no `app.forma`. Add the token to its `theme` block.";
    const NO_DESIGN_LOADED: &str = ". No app design was loaded for this entry.";
    debug_assert!(!token.is_empty() && !name.starts_with("::"));
    let kind = if as_colour {
        ", no role and no CSS colour"
    } else {
        ""
    };
    let (tail, extra) = match state {
        DesignState::Present => (" of this app's design", ""),
        DesignState::MissingAppForma => ("", NO_APP_FORMA),
        DesignState::NotLoaded => ("", NO_DESIGN_LOADED),
    };
    LowerError {
        id: "forma-unknown-token",
        message: format!("`{name}=\"{authored}\"`: `{token}` is no token{tail}{kind}{extra}"),
        span,
    }
}

/// `forma-unknown-token` for an authored whole dotted length-token literal on a
/// custom property declaration (`--gutter="space.missing"`).
pub(crate) fn custom_prop_token_error(name: &str, raw: &str, span: Span) -> Option<LowerError> {
    let text = raw.trim();
    if !scan::dotted_name(text) {
        return None;
    }
    let state = missing_token_state(text)?;
    Some(missing_token_error(name, text, text, false, state, span))
}

fn comment_end(text: &str, i: usize) -> Option<usize> {
    text[i..].starts_with("/*").then(|| {
        text[i + 2..]
            .find("*/")
            .map_or(text.len(), |e| i + 2 + e + 2)
    })
}

fn string_end(text: &str, i: usize) -> Option<usize> {
    let quote = text[i..]
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\''))?;
    let mut k = i + 1;
    while let Some(c) = text[k..].chars().next() {
        if c == '\\' {
            k += 1;
            if let Some(escaped) = text[k..].chars().next() {
                k += escaped.len_utf8();
            }
            continue;
        }
        k += c.len_utf8();
        if c == quote {
            break;
        }
    }
    Some(k)
}

/// Whether `word` ends in a glued CSS dimension after `-` (e.g. `space.md-4px`,
/// `space.md-1.5rem`, `space.md-50%` when `next == Some('%')`), while admitting
/// hyphenated token segments (`space.gap-4px-wide`, `space.step-1`).
fn is_glued_dimension(word: &str, next: Option<char>) -> bool {
    let Some((prefix, suffix)) = word.rsplit_once('-') else {
        return false;
    };
    if prefix.is_empty() || suffix.is_empty() {
        return false;
    }
    let bytes = suffix.as_bytes();
    let mut i = 0;
    let mut saw_digit = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        saw_digit = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        let dot = i;
        i += 1;
        let before = saw_digit;
        let mut frac = false;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            frac = true;
            i += 1;
        }
        if !frac {
            if !before {
                return false;
            }
            i = dot;
        } else {
            saw_digit = true;
        }
    }
    if !saw_digit {
        return false;
    }
    let unit = &suffix[i..];
    if unit.is_empty() {
        return next == Some('%');
    }
    matches!(
        unit.to_ascii_lowercase().as_str(),
        "px" | "pt"
            | "pc"
            | "in"
            | "cm"
            | "mm"
            | "q"
            | "rem"
            | "em"
            | "ex"
            | "rex"
            | "cap"
            | "rcap"
            | "ch"
            | "rch"
            | "ic"
            | "ric"
            | "lh"
            | "rlh"
            | "vw"
            | "vh"
            | "vi"
            | "vb"
            | "vmin"
            | "vmax"
            | "svw"
            | "svh"
            | "svi"
            | "svb"
            | "svmin"
            | "svmax"
            | "lvw"
            | "lvh"
            | "lvi"
            | "lvb"
            | "lvmin"
            | "lvmax"
            | "dvw"
            | "dvh"
            | "dvi"
            | "dvb"
            | "dvmin"
            | "dvmax"
            | "cqw"
            | "cqh"
            | "cqi"
            | "cqb"
            | "cqmin"
            | "cqmax"
            | "fr"
    )
}

fn strip_edge_comments(mut text: &str) -> &str {
    loop {
        text = text.trim();
        if let Some(past) = comment_end(text, 0) {
            text = &text[past..];
            continue;
        }
        if let Some(rest) = text.strip_suffix("*/") {
            if let Some(open) = rest.rfind("/*") {
                text = &rest[..open];
                continue;
            }
        }
        return text;
    }
}

/// Scan a refused length-row literal (CSS math `calc`/`min`/`max`/`clamp`,
/// grid track functions `repeat`/`minmax`, or multi-track lists) for absent
/// declarable dotted length tokens. Returns the unique tokens in source order
/// only when replacing them with `1px` satisfies every row's kernel grammar,
/// keeping malformed expressions on their original refusal.
pub(crate) fn scan_missing_length_tokens(text: &str, rows: &[StyleId]) -> Vec<String> {
    let mut probed = String::with_capacity(text.len());
    let mut found: Vec<String> = Vec::from_iter([]);
    let (mut env, mut i) = (false, 0);
    let mut between = String::new();
    while let Some(c) = text[i..].chars().next() {
        if let Some(past) = comment_end(text, i) {
            probed.push_str(&text[i..past]);
            between.push(' ');
            i = past;
            continue;
        }
        if let Some(past) = string_end(text, i) {
            probed.push_str(&text[i..past]);
            between.push(' ');
            i = past;
            continue;
        }
        if !c.is_ascii_alphabetic() && c != '_' {
            probed.push(c);
            between.push(c);
            i += c.len_utf8();
            continue;
        }
        let end = text[i..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
            .map_or(text.len(), |e| i + e);
        let word = &text[i..end];
        let unit = between.ends_with(|c: char| c.is_ascii_digit() || c == '.');
        let function = text[end..].starts_with('(');
        let variable = env && between.trim() == "(";
        let named = between.ends_with('-') || function || variable;
        let glued = is_glued_dimension(word, text[end..].chars().next());
        if !unit
            && !named
            && !glued
            && scan::dotted_name(word)
            && missing_token_state(word).is_some()
        {
            probed.push_str("1px");
            if !found.iter().any(|t| t == word) {
                found.push(word.to_string());
            }
        } else {
            probed.push_str(word);
        }
        env = function && word.eq_ignore_ascii_case("env");
        between.clear();
        i = end;
    }
    if found.is_empty() {
        return found;
    }
    let accepts = |candidate: &str| {
        rows.iter().all(|r| {
            crate::lower_cache::check_style(*r, &StyleValue::Text(candidate.into())).is_ok()
        })
    };
    if accepts(&probed) {
        return found;
    }
    let trimmed = strip_edge_comments(&probed);
    if trimmed != probed && accepts(trimmed) {
        return found;
    }
    Vec::from_iter([])
}

/// Reword a kernel grammar refusal on one authored string leaf as one or more
/// `forma-unknown-token` diagnostics (quoting `authored_text` when the leaf
/// came from splitting a shorthand or rewriting a sibling grid token).
pub(crate) fn whole_token_errors_leaf(
    a: &Attr,
    raw: &str,
    val_span: Span,
    authored_text: Option<&str>,
    rows: &[StyleId],
    e: LowerError,
) -> Vec<LowerError> {
    use exact_kernel::generated::StyleCodec as C;
    if a.name.starts_with("::") || rows.is_empty() {
        return vec![e];
    }
    let text = raw.trim();
    let quote = authored_text.unwrap_or(raw).trim();
    let colour = rows.iter().all(|r| {
        matches!(
            r.codec(),
            C::ColorValue | C::KeywordColor | C::SymbolPalette | C::Paint
        )
    });
    let number = rows
        .iter()
        .all(|r| style::theme::admits(style::theme::Kind::Number, *r));
    let length = rows.iter().all(|r| {
        style::theme::admits(style::theme::Kind::Length, *r)
            && crate::lower_cache::check_style(*r, &StyleValue::Text("1px".into())).is_ok()
    });
    if e.id == "forma-unknown-token" {
        if colour {
            if let Some(state) = missing_token_state(text) {
                if state != DesignState::Present {
                    return vec![missing_token_error(
                        &a.name, quote, text, true, state, val_span,
                    )];
                }
            }
        }
        return vec![e];
    }
    if e.id != "lower-attr-value" {
        return vec![e];
    }
    if scan::dotted_name(text) {
        if let Some(state) = missing_token_state(text) {
            if colour && !style::theme::bound() {
                return vec![missing_token_error(
                    &a.name, quote, text, true, state, val_span,
                )];
            }
            if length || number {
                return vec![missing_token_error(
                    &a.name, quote, text, false, state, val_span,
                )];
            }
        }
    }
    if length {
        let missing = scan_missing_length_tokens(text, rows);
        if !missing.is_empty() {
            let mut out = Vec::with_capacity(missing.len());
            for tok in missing {
                if let Some(state) = missing_token_state(&tok) {
                    out.push(missing_token_error(
                        &a.name, quote, &tok, false, state, val_span,
                    ));
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    vec![e]
}

/// Missing-token diagnostic for `border` / `border-*` / `column-rule` and
/// `text-decoration` shorthands when every unrecognized word fills an open
/// width/thickness or colour slot with an absent token; returns `None` when
/// any word is malformed or overflows the open slots.
pub(crate) fn shorthand_unknown_token(
    name: &str,
    authored: &str,
    span: Span,
    open_width: bool,
    open_color: bool,
    unknowns: &[&str],
    authored_ok: bool,
) -> Option<LowerError> {
    if unknowns.is_empty() || unknowns.len() > (usize::from(open_width) + usize::from(open_color)) {
        return None;
    }
    let can_length = |w: &str| {
        (authored_ok && scan::dotted_name(w))
            .then(|| missing_token_state(w))
            .flatten()
    };
    let can_color = |w: &str| {
        if !authored_ok {
            return None;
        }
        let is_len =
            style::scale::is_base(w) || super::measure_named(w) == Some(forma::Kind::Length);
        if is_len {
            return None;
        }
        if scan::dotted_name(w)
            || (forma::is_name(w) && style::theme::bound() && !style::theme::names(w))
        {
            missing_token_state(w)
        } else {
            None
        }
    };
    let quote = authored.trim();
    match unknowns {
        [w] => {
            if open_color {
                if let Some(state) = can_color(w) {
                    return Some(missing_token_error(name, quote, w, true, state, span));
                }
            }
            if open_width {
                if let Some(state) = can_length(w) {
                    return Some(missing_token_error(name, quote, w, false, state, span));
                }
            }
            None
        }
        [w0, w1] => {
            if let (Some(s0), Some(_)) = (can_length(w0), can_color(w1)) {
                return Some(missing_token_error(name, quote, w0, false, s0, span));
            }
            if let (Some(s0), Some(_)) = (can_color(w0), can_length(w1)) {
                return Some(missing_token_error(name, quote, w0, true, s0, span));
            }
            None
        }
        _ => None,
    }
}

/// Missing-token diagnostic for `column-rule-width` when an authored literal is
/// an absent dotted token.
pub(crate) fn column_rule_width_missing_token(
    authored: &str,
    span: Span,
    authored_ok: bool,
) -> Option<LowerError> {
    if !authored_ok {
        return None;
    }
    let word = authored.trim();
    if !scan::dotted_name(word) {
        return None;
    }
    missing_token_state(word)
        .map(|state| missing_token_error("column-rule-width", word, word, false, state, span))
}

/// Missing-token diagnostic for `vertical-align` when an authored literal is an
/// absent dotted length token or a math expression over one.
pub(crate) fn vertical_align_missing_token(
    authored: &str,
    span: Span,
    authored_ok: bool,
) -> Option<LowerError> {
    if !authored_ok {
        return None;
    }
    let raw = authored.trim();
    if raw.contains('%') {
        return None;
    }
    if scan::dotted_name(raw) {
        return missing_token_state(raw)
            .map(|state| missing_token_error("vertical-align", raw, raw, false, state, span));
    }
    let missing = scan_missing_length_tokens(raw, &[StyleId::BaselineShift]);
    missing.first().and_then(|tok| {
        missing_token_state(tok)
            .map(|state| missing_token_error("vertical-align", raw, tok, false, state, span))
    })
}

/// Reconcile errors collected across the split sides of a multi-value box
/// shorthand: if any side of a literal has a malformed or wrong-kind refusal,
/// keep that refusal for that literal; otherwise emit the deduplicated
/// `forma-unknown-token` diagnostics in source order.
/// When the attribute value is a single literal, `lower-attr-value` sits on
/// `a.span` while `forma-unknown-token` sits on the literal's span; grouping
/// both under the literal's span keeps malformed-side refusals authoritative.
pub(crate) fn reconcile_split_errors(a: &Attr, errors: Vec<LowerError>) -> Vec<LowerError> {
    if errors.len() <= 1 {
        return errors;
    }
    let single_val = match &a.value {
        Expr::Str(_, s) => Some(*s),
        _ => None,
    };
    let group_of = |span: Span| -> Span {
        match single_val {
            Some(vs) if span == a.span => vs,
            _ => span,
        }
    };
    let mut order: Vec<Span> = Vec::from_iter([]);
    for e in &errors {
        let g = group_of(e.span);
        if !order.contains(&g) {
            order.push(g);
        }
    }
    let mut out = Vec::with_capacity(errors.len());
    for group in order {
        if let Some(non_missing) = errors
            .iter()
            .find(|e| group_of(e.span) == group && e.id != "forma-unknown-token")
        {
            out.push(non_missing.clone());
            continue;
        }
        for e in errors.iter().filter(|e| group_of(e.span) == group) {
            if !out
                .iter()
                .any(|x: &LowerError| x.span == e.span && x.id == e.id && x.message == e.message)
            {
                out.push(e.clone());
            }
        }
    }
    out
}
