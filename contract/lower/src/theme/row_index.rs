//! Pre-indexed grouped rows so `rows::check` skips rows untouched by an edit
//! in O(1) per touched token name instead of rescanning every row.

use super::rows::{component_of, expanded, reads_numbers, Row};
use crate::DeclaredFont;
use contract_syntax::{Expr, Span};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

/// Forma icon names required by an explicit native button's face, paired with
/// the app's asset context so `before` checks real SVG/target resolution.
#[derive(Debug, Clone, PartialEq)]
pub struct RequiredIcons {
    pub(super) names: Arc<[String]>,
    pub(super) declared: Arc<Declared>,
}

impl RequiredIcons {
    pub(crate) fn new(names: Vec<String>, declared: &Arc<Declared>) -> Self {
        Self {
            names: Arc::from(names),
            declared: Arc::clone(declared),
        }
    }
}

/// The app's declared fonts as a build read them, each font file read from
/// disk, and the asset/package roots used to verify Forma icons.
#[derive(Debug, Default, PartialEq)]
pub struct Declared {
    pub(super) fonts: BTreeMap<String, DeclaredFont>,
    files: Vec<FontFile>,
    pub(super) asset_root: Option<std::path::PathBuf>,
    pub(super) package_designs: Vec<contract_syntax::DesignSource>,
}

/// A font file a build read: its path as the app names it, the file that
/// path resolved to (a link followed), and that file's length and time.
pub(crate) type FontFile = (
    std::path::PathBuf,
    std::path::PathBuf,
    u64,
    Option<std::time::SystemTime>,
);

impl Declared {
    pub(crate) fn new(fonts: BTreeMap<String, DeclaredFont>, files: Vec<FontFile>) -> Declared {
        Declared {
            fonts,
            files,
            asset_root: None,
            package_designs: Vec::new(),
        }
    }

    pub(crate) fn with_assets(
        mut self,
        asset_root: Option<std::path::PathBuf>,
        package_designs: Vec<contract_syntax::DesignSource>,
    ) -> Self {
        self.asset_root = asset_root;
        self.package_designs = package_designs;
        self
    }

    /// Whether a file the build read has changed since, or its path now
    /// resolves to another (a link retargeted: Astra's D1 round 3).
    pub(super) fn stale(&self) -> bool {
        self.files.iter().any(|(path, resolved, len, time)| {
            path.canonicalize().ok().as_ref() != Some(resolved)
                || std::fs::metadata(resolved)
                    .map_or(true, |m| m.len() != *len || m.modified().ok() != *time)
        })
    }
}

/// Key identifying one authored row at one expanded element instance.
pub type PlaceKey = (Span, usize, usize);

#[derive(Debug, Clone)]
enum PlaceRows {
    One(usize),
    Many(Vec<usize>),
}

/// Grouped literal rows with inverted word and place indices built once per scan.
#[derive(Debug, Clone, Default)]
pub struct Rows {
    rows: Vec<Row>,
    /// Token name or `-exact-*` role -> sorted unique row indices naming it.
    by_word: HashMap<String, Vec<usize>>,
    /// `(row span, element, order)` -> row indices sharing that authored place.
    by_place: HashMap<PlaceKey, PlaceRows>,
    /// Row indices always reached (computed number rows or unbound shorthands).
    always: Vec<usize>,
    /// Shared declared-font tracker from the first font row, for O(1) staleness checks.
    declared: Option<Arc<Declared>>,
}

impl PartialEq for Rows {
    fn eq(&self, other: &Self) -> bool {
        self.rows == other.rows
    }
}

impl Deref for Rows {
    type Target = [Row];
    fn deref(&self) -> &[Row] {
        &self.rows
    }
}

impl AsRef<[Row]> for Rows {
    fn as_ref(&self) -> &[Row] {
        &self.rows
    }
}

impl<'a> IntoIterator for &'a Rows {
    type Item = &'a Row;
    type IntoIter = std::slice::Iter<'a, Row>;
    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}

impl From<Vec<Row>> for Rows {
    fn from(rows: Vec<Row>) -> Self {
        Self::new(rows)
    }
}

/// Token-like words in `text`, matching `exact_kernel::style::theme::math_with`
/// (starting identifiers at `[A-Za-z_]` so unary `-` in `-infinity` indexes
/// `infinity`, plus `-exact-*` role overrides) while skipping CSS function
/// names immediately followed by `(` and dimension units after digits or `.`.
fn token_words(text: &str) -> impl Iterator<Item = &str> {
    let bytes = text.as_bytes();
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < bytes.len() {
            let role = bytes[i..].starts_with(b"-exact-") && (i == 0 || bytes[i - 1] != b'-');
            if !role && !(bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
                i += 1;
                continue;
            }
            let start = i;
            if role {
                i += "-exact-".len();
            }
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_' | b'.'))
            {
                i += 1;
            }
            let word = &text[start..i];
            let is_fn = bytes.get(i) == Some(&b'(');
            let is_unit = !role && start > 0 && matches!(bytes[start - 1], b'0'..=b'9' | b'.');
            if !is_fn && !is_unit {
                return Some(word);
            }
        }
        None
    })
}

impl Rows {
    /// Index `rows` once so subsequent `reached` queries run in O(|hit| + |matched|).
    pub fn new(rows: Vec<Row>) -> Self {
        let mut by_word: HashMap<String, Vec<usize>> = HashMap::new();
        let mut by_place: HashMap<PlaceKey, PlaceRows> = HashMap::new();
        let mut always = Vec::new();
        let mut declared = None;
        let mut leaves = Vec::new();
        let mut bound = Vec::new();
        for (idx, r) in rows.iter().enumerate() {
            for p in &r.places {
                let key = (p.row, p.element, p.order);
                match by_place.entry(key) {
                    std::collections::hash_map::Entry::Vacant(v) => {
                        v.insert(PlaceRows::One(idx));
                    }
                    std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                        PlaceRows::One(first) if *first != idx => {
                            let first = *first;
                            *o.get_mut() = PlaceRows::Many(vec![first, idx]);
                        }
                        PlaceRows::Many(list) if list.last() != Some(&idx) => {
                            list.push(idx);
                        }
                        _ => {}
                    },
                }
            }
            if declared.is_none() {
                declared = r.fonts.as_ref().map(|f| Arc::clone(&f.declared));
            }
            if reads_numbers(r) {
                always.push(idx);
                continue;
            }
            leaves.clear();
            bound.clear();
            super::leaves(&r.attr.value, &mut bound, &mut leaves);
            for a in r.fonts.iter().flat_map(|f| &f.attrs) {
                bound.clear();
                super::leaves(&a.value, &mut bound, &mut leaves);
            }
            let longhands: Vec<Expr> = match expanded(&r.attr).map(|ids| {
                (0..ids.len())
                    .map(|i| component_of(&r.attr, i))
                    .collect::<Result<Vec<_>, _>>()
            }) {
                Some(Err(_)) => {
                    always.push(idx);
                    continue;
                }
                Some(Ok(all)) => all,
                None => Vec::new(),
            };
            let mut longhand_leaves = Vec::new();
            let mut longhand_bound = Vec::new();
            for v in &longhands {
                longhand_bound.clear();
                super::leaves(v, &mut longhand_bound, &mut longhand_leaves);
            }
            for leaf in leaves
                .iter()
                .copied()
                .chain(longhand_leaves.iter().copied())
            {
                let Expr::Str(text, _) = leaf else {
                    continue;
                };
                for w in token_words(text) {
                    let entry = by_word.entry(w.to_string()).or_default();
                    if entry.last() != Some(&idx) {
                        entry.push(idx);
                    }
                }
            }
        }
        Self {
            rows,
            by_word,
            by_place,
            always,
            declared,
        }
    }

    /// Every row sharing an authored `(row, element, order)` place in `places`.
    pub(super) fn at_places<'r>(&'r self, places: &HashSet<PlaceKey>) -> Vec<&'r Row> {
        let mut idxs = Vec::with_capacity(places.len());
        for k in places {
            match self.by_place.get(k) {
                Some(PlaceRows::One(i)) => idxs.push(*i),
                Some(PlaceRows::Many(list)) => idxs.extend_from_slice(list),
                None => {}
            }
        }
        idxs.sort_unstable();
        idxs.dedup();
        idxs.into_iter().map(|i| &self.rows[i]).collect()
    }

    /// Rows reached by `hit`, and whether a font file read at scan time changed.
    pub(super) fn reached<'r>(&'r self, hit: &HashSet<String>) -> (Vec<&'r Row>, bool) {
        let stale = self.declared.as_ref().is_some_and(|d| d.stale());
        if self.always.is_empty() && hit.len() == 1 {
            let word = hit.iter().next().expect("len == 1");
            let Some(idxs) = self.by_word.get(word) else {
                return (Vec::new(), stale);
            };
            let matched = idxs
                .iter()
                .map(|&i| &self.rows[i])
                .filter(|r| !(stale && r.fonts.is_some()))
                .collect();
            return (matched, stale);
        }
        let mut idxs: Vec<usize> = self.always.clone();
        for w in hit {
            if let Some(list) = self.by_word.get(w) {
                idxs.extend_from_slice(list);
            }
        }
        if idxs.is_empty() {
            return (Vec::new(), stale);
        }
        idxs.sort_unstable();
        idxs.dedup();
        let matched = idxs
            .into_iter()
            .map(|i| &self.rows[i])
            .filter(|r| !(stale && r.fonts.is_some()))
            .collect();
        (matched, stale)
    }
}

/// Collection of rows accepted by [`super::rows::check`] and
/// [`super::rows::first_failing`]: pre-indexed [`Rows`] (O(1) lookup) or a
/// plain `&[Row]` slice (used by unit tests).
pub trait RowSet {
    /// Underlying grouped rows slice.
    fn as_rows(&self) -> &[Row];
    /// Rows reached by any token name in `hit`, plus whether font files changed.
    fn reached_rows<'r>(&'r self, hit: &HashSet<String>) -> (Vec<&'r Row>, bool);
    /// Every row sharing an authored `(row, element, order)` place in `places`.
    fn rows_at_places<'r>(&'r self, places: &HashSet<PlaceKey>) -> Vec<&'r Row>;
}

impl RowSet for Rows {
    fn as_rows(&self) -> &[Row] {
        &self.rows
    }

    fn reached_rows<'r>(&'r self, hit: &HashSet<String>) -> (Vec<&'r Row>, bool) {
        self.reached(hit)
    }

    fn rows_at_places<'r>(&'r self, places: &HashSet<PlaceKey>) -> Vec<&'r Row> {
        self.at_places(places)
    }
}

impl RowSet for [Row] {
    fn as_rows(&self) -> &[Row] {
        self
    }

    fn reached_rows<'r>(&'r self, hit: &HashSet<String>) -> (Vec<&'r Row>, bool) {
        reached_slice(self, hit)
    }

    fn rows_at_places<'r>(&'r self, places: &HashSet<PlaceKey>) -> Vec<&'r Row> {
        at_places_slice(self, places)
    }
}

impl RowSet for Vec<Row> {
    fn as_rows(&self) -> &[Row] {
        self
    }

    fn reached_rows<'r>(&'r self, hit: &HashSet<String>) -> (Vec<&'r Row>, bool) {
        reached_slice(self, hit)
    }

    fn rows_at_places<'r>(&'r self, places: &HashSet<PlaceKey>) -> Vec<&'r Row> {
        at_places_slice(self, places)
    }
}

impl<const N: usize> RowSet for [Row; N] {
    fn as_rows(&self) -> &[Row] {
        self
    }

    fn reached_rows<'r>(&'r self, hit: &HashSet<String>) -> (Vec<&'r Row>, bool) {
        reached_slice(self, hit)
    }

    fn rows_at_places<'r>(&'r self, places: &HashSet<PlaceKey>) -> Vec<&'r Row> {
        at_places_slice(self, places)
    }
}

fn at_places_slice<'r>(rows: &'r [Row], places: &HashSet<PlaceKey>) -> Vec<&'r Row> {
    rows.iter()
        .filter(|r| {
            r.places
                .iter()
                .any(|p| places.contains(&(p.row, p.element, p.order)))
        })
        .collect()
}

/// Linear fallback for unindexed `&[Row]` slices in unit tests.
fn reached_slice<'r>(rows: &'r [Row], hit: &HashSet<String>) -> (Vec<&'r Row>, bool) {
    let reaches = |w: &str| hit.contains(w);
    let stale = rows
        .iter()
        .find_map(|r| r.fonts.as_ref())
        .is_some_and(|f| f.declared.stale());
    let reached: Vec<&Row> = rows
        .iter()
        .filter(|r| {
            if stale && r.fonts.is_some() {
                return false;
            }
            if reads_numbers(r) {
                return true;
            }
            let mut leaves = Vec::new();
            super::leaves(&r.attr.value, &mut Vec::new(), &mut leaves);
            for a in r.fonts.iter().flat_map(|f| &f.attrs) {
                super::leaves(&a.value, &mut Vec::new(), &mut leaves);
            }
            let longhands: Vec<Expr> = match expanded(&r.attr).map(|rows| {
                (0..rows.len())
                    .map(|i| component_of(&r.attr, i))
                    .collect::<Result<Vec<_>, _>>()
            }) {
                Some(Err(_)) => return true,
                Some(Ok(all)) => all,
                None => Vec::new(),
            };
            for v in &longhands {
                super::leaves(v, &mut Vec::new(), &mut leaves);
            }
            leaves.iter().any(|l| match l {
                Expr::Str(text, _) => token_words(text).any(reaches),
                _ => false,
            })
        })
        .collect();
    (reached, stale)
}

/// Rewrite `var(--name[, fallback])` calls in `a` whose `name` is declared in
/// `declared` (and not a host property) to `name`, matching `var_tokens::rewrite`
/// so `rows::check` judges fallback rows that a newly added token claims.
pub(super) fn rewrite_attr<'a>(
    a: &'a contract_syntax::Attr,
    declared: &HashSet<String>,
) -> std::borrow::Cow<'a, contract_syntax::Attr> {
    match rewrite_var_expr(&a.value, declared) {
        Some(value) => std::borrow::Cow::Owned(contract_syntax::Attr { value, ..a.clone() }),
        None => std::borrow::Cow::Borrowed(a),
    }
}

fn rewrite_var_expr(expr: &Expr, declared: &HashSet<String>) -> Option<Expr> {
    match expr {
        Expr::Str(text, span) => {
            rewrite_var_text(text, declared).map(|next| Expr::Str(next, *span))
        }
        Expr::Ternary(cond, yes, no, span) => {
            let y = rewrite_var_expr(yes, declared);
            let n = rewrite_var_expr(no, declared);
            (y.is_some() || n.is_some()).then(|| {
                Expr::Ternary(
                    cond.clone(),
                    Box::new(y.unwrap_or_else(|| (**yes).clone())),
                    Box::new(n.unwrap_or_else(|| (**no).clone())),
                    *span,
                )
            })
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            span,
        } => {
            let s = rewrite_var_expr(some, declared);
            let n = rewrite_var_expr(none, declared);
            (s.is_some() || n.is_some()).then(|| Expr::Match {
                subject: subject.clone(),
                var: var.clone(),
                some: Box::new(s.unwrap_or_else(|| (**some).clone())),
                none: Box::new(n.unwrap_or_else(|| (**none).clone())),
                span: *span,
            })
        }
        Expr::Template(parts, span) => {
            let mut changed = false;
            let mut next = Vec::with_capacity(parts.len());
            for part in parts {
                match part {
                    contract_syntax::TemplatePart::Text(t) => {
                        if let Some(rewritten) = rewrite_var_text(t, declared) {
                            changed = true;
                            next.push(contract_syntax::TemplatePart::Text(rewritten));
                        } else {
                            next.push(part.clone());
                        }
                    }
                    contract_syntax::TemplatePart::Expr(e) => {
                        if let Some(rewritten) = rewrite_var_expr(e, declared) {
                            changed = true;
                            next.push(contract_syntax::TemplatePart::Expr(rewritten));
                        } else {
                            next.push(part.clone());
                        }
                    }
                }
            }
            changed.then_some(Expr::Template(next, *span))
        }
        _ => None,
    }
}

fn rewrite_var_text(text: &str, declared: &HashSet<String>) -> Option<String> {
    if !text
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"var("))
    {
        return None;
    }
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    let token_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
    let mut out = String::new();
    let (mut at, mut i, mut changed) = (0usize, 0usize, false);
    let mut quote: Option<char> = None;
    while let Some(c) = text[i..].chars().next() {
        if let Some(q) = quote {
            i += c.len_utf8();
            if c == '\\' {
                if let Some(esc) = text[i..].chars().next() {
                    i += esc.len_utf8();
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        if matches!(c, '"' | '\'') {
            quote = Some(c);
            i += 1;
            continue;
        }
        let is_var = text
            .get(i..i + 4)
            .is_some_and(|p| p.eq_ignore_ascii_case("var("))
            && !text[..i].chars().next_back().is_some_and(word);
        if !is_var {
            i += c.len_utf8();
            continue;
        }
        let open = i + 4;
        let (mut j, mut depth, mut inner_quote) = (open, 1usize, None::<char>);
        while let Some(ic) = text[j..].chars().next() {
            if let Some(q) = inner_quote {
                j += ic.len_utf8();
                if ic == '\\' {
                    if let Some(esc) = text[j..].chars().next() {
                        j += esc.len_utf8();
                    }
                } else if ic == q {
                    inner_quote = None;
                }
                continue;
            }
            if matches!(ic, '"' | '\'') {
                inner_quote = Some(ic);
            } else if ic == '(' {
                depth += 1;
            } else if ic == ')' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            j += ic.len_utf8();
        }
        if depth != 0 {
            break;
        }
        let close = j;
        let inner = &text[open..close];
        let trimmed = inner.trim_start();
        let lead = inner.len() - trimmed.len();
        if let Some(after_dashes) = trimmed.strip_prefix("--") {
            let name_len = after_dashes
                .find(|ch: char| ch.is_ascii_whitespace() || ch == ',')
                .unwrap_or(after_dashes.len());
            let name = &after_dashes[..name_len];
            let rest = &after_dashes[name_len..];
            let rest_trimmed = rest.trim_start();
            let valid_tail = rest_trimmed.is_empty() || rest_trimmed.starts_with(',');
            if valid_tail && !name.is_empty() {
                let host = exact_kernel::style::calc::host_name(&format!("--{name}"));
                if !host && declared.contains(name) {
                    out.push_str(&text[at..i]);
                    if out.chars().next_back().is_some_and(token_char) {
                        out.push(' ');
                    }
                    out.push_str(name);
                    if text[close + 1..].chars().next().is_some_and(token_char) {
                        out.push(' ');
                    }
                    at = close + 1;
                    i = close + 1;
                    changed = true;
                    continue;
                }
                if let Some(fb) = rest_trimmed.strip_prefix(',') {
                    if let Some(rewritten_fb) = rewrite_var_text(fb, declared) {
                        let comma_offset =
                            open + lead + 2 + name_len + (rest.len() - rest_trimmed.len()) + 1;
                        out.push_str(&text[at..comma_offset]);
                        out.push_str(&rewritten_fb);
                        out.push(')');
                        at = close + 1;
                        i = close + 1;
                        changed = true;
                        continue;
                    }
                }
            }
        }
        i = close + 1;
    }
    if !changed {
        return None;
    }
    out.push_str(&text[at..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn non_ascii_token_words_do_not_panic() {
        let words: Vec<&str> = super::token_words("café -exact-accent 12px").collect();
        assert_eq!(words, vec!["caf", "-exact-accent"]);
    }

    use super::*;
    use crate::box_transform::BoxTransform;
    use crate::theme::rows::Place;
    use contract_syntax::Attr;

    fn tx_row(text: &str, line: u32) -> Row {
        let span = Span::point(line, 1);
        Row {
            attr: Attr {
                name: "transform".into(),
                value: Expr::Str(text.into(), span),
                span,
                written: true,
            },
            places: vec![Place::plain(span)],
            fonts: None,
            computed: None,
            within: None,
            box_transform: Some(BoxTransform::Alone),
            within_transforms: None,
            within_icons: None,
            whole: true,
        }
    }

    #[test]
    fn css_function_names_are_excluded_from_word_index() {
        let mut raw: Vec<Row> = (0..2_000u32)
            .map(|i| tx_row(&format!("scale(1.{i:04})"), i + 1))
            .collect();
        raw.push(tx_row("scale(scale)", 2_001));
        raw.push(tx_row("translate(calc(space.row * pi))", 2_002));
        raw.push(tx_row("translate(max(1px, -infinity * 1px))", 2_003));
        let rows = Rows::new(raw);

        let scale_hit: HashSet<String> = ["scale".to_string()].into_iter().collect();
        let (matched, stale) = rows.reached(&scale_hit);
        assert!(!stale);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].places[0].row.line, 2_001);

        let translate_hit: HashSet<String> = ["translate".to_string()].into_iter().collect();
        assert!(rows.reached(&translate_hit).0.is_empty());

        let pi_hit: HashSet<String> = ["pi".to_string()].into_iter().collect();
        assert_eq!(rows.reached(&pi_hit).0.len(), 1);

        let inf_hit: HashSet<String> = ["infinity".to_string()].into_iter().collect();
        let inf_matched = rows.reached(&inf_hit).0;
        assert_eq!(inf_matched.len(), 1);
        assert_eq!(inf_matched[0].places[0].row.line, 2_003);
    }
}
