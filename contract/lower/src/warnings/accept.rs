//! `// exact-accept <warning-id> …`, a whole-line comment that accepts the
//! warnings its ids name on the line immediately below it, and
//! `lower-accept-unused` for a comment that looks like one and accepts nothing.

use crate::LowerError;
use contract_syntax::{File, Span};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

const HEAD: &str = "exact-accept";
const ID: &str = "lower-accept-unused";

type AcceptComment = (u32, Vec<(u32, String)>);

/// The accept comments of the texts being compiled, and the warnings that
/// reached the lines they apply to.
#[derive(Default)]
pub(super) struct Accepts {
    /// By (source, line below): the comment's words after `exact-accept`,
    /// each with its column, and the column of `exact-accept`.
    comments: BTreeMap<(u32, u32), AcceptComment>,
    /// By (source, line below): the line of the `component` the comment is in.
    within: BTreeMap<(u32, u32), u32>,
    /// By (source, line below): why a comment there can accept nothing.
    below: BTreeMap<(u32, u32), String>,
    /// Comments that look like an accept and are not one.
    malformed: Vec<LowerError>,
    /// The warning ids reported on a line a comment applies to.
    reported: RefCell<BTreeMap<(u32, u32), BTreeSet<String>>>,
}

impl Accepts {
    pub(super) fn read<'a>(sources: impl IntoIterator<Item = &'a str>) -> Self {
        let mut out = Self::default();
        for (source, text) in sources.into_iter().enumerate() {
            if !text.contains(HEAD) {
                continue;
            }
            let source = source as u32;
            let lines: Vec<&str> = text.lines().collect();
            let mut component = None;
            for (index, &raw) in lines.iter().enumerate() {
                let line = index as u32 + 1;
                // A top-level declaration's keyword starts in the first
                // column and ends the one before it; an expression's
                // continuation there (`"a"`, `)`) does not.
                let top = raw.trim_start_matches('\u{feff}');
                if top.starts_with(|c: char| c.is_ascii_lowercase()) {
                    component = top.starts_with("component ").then_some(line);
                }
                // Columns count the bytes of a leading byte-order mark, as the lexer's do.
                let (raw, bom) = match raw.strip_prefix('\u{feff}').filter(|_| index == 0) {
                    Some(rest) => (rest, '\u{feff}'.len_utf8()),
                    None => (raw, 0),
                };
                let code = raw.trim_start();
                let col = |at: usize| (bom + raw.len() - code.len() + at + 1) as u32;
                let Some(comment) = code.strip_prefix("//") else {
                    if let Some(at) = trailing(code) {
                        out.malformed.push(LowerError {
                            id: ID,
                            message: format!(
                                "`{HEAD}` after code accepts nothing: write the comment on its own line, immediately above the line it accepts"
                            ),
                            span: word(source, line, col(at), HEAD),
                        });
                    }
                    continue;
                };
                let body = comment.trim_start();
                let at = 2 + comment.len() - body.len();
                let head = body.split(char::is_whitespace).next().unwrap_or("");
                if head != HEAD {
                    if let Some(mark) = mark_after_head(head) {
                        out.malformed.push(LowerError {
                            id: ID,
                            message: format!(
                                "`{head}` accepts nothing: write `// {HEAD}` and the warning ids, separated by spaces, with no `{mark}`"
                            ),
                            span: word(source, line, col(at), head),
                        });
                    }
                    continue;
                }
                let mut words = Vec::new();
                let mut rest = &body[HEAD.len()..];
                while let Some(start) = rest.find(|c: char| !c.is_whitespace()) {
                    let end = rest[start..]
                        .find(char::is_whitespace)
                        .map_or(rest.len(), |len| start + len);
                    let offset = body.len() - rest.len() + start;
                    words.push((col(at + offset), rest[start..end].to_owned()));
                    rest = &rest[end..];
                }
                let key = (source, line + 1);
                out.comments.insert(key, (col(at), words));
                out.within.extend(component.map(|c| (key, c)));
                let next = lines.get(index + 1).map(|l| l.trim());
                let what = match next {
                    None => Some("it is the file's last line".to_owned()),
                    Some("") => Some(format!("line {} is blank", line + 1)),
                    Some(l) if l.starts_with("//") => {
                        Some(format!("line {} is another comment", line + 1))
                    }
                    Some(_) => None,
                };
                out.below.extend(what.map(|what| (key, what)));
            }
        }
        out
    }

    /// Whether the texts hold an accept comment.
    pub(super) fn any(&self) -> bool {
        !self.comments.is_empty()
    }

    /// Whether a comment on the line above `span` names `id`, noting that the
    /// warning was reported there.
    pub(super) fn accepts(&self, id: &str, span: Span) -> bool {
        let key = (span.source_id, span.line);
        let Some((_, words)) = self.comments.get(&key) else {
            return false;
        };
        self.reported(id, span);
        words.iter().any(|(_, word)| word == id)
    }

    /// Note that `id` is reported at `span`, so a comment naming it there accepts something.
    pub(super) fn reported(&self, id: &str, span: Span) {
        let key = (span.source_id, span.line);
        if self.comments.contains_key(&key) {
            let mut reported = self.reported.borrow_mut();
            reported.entry(key).or_default().insert(id.to_owned());
        }
    }

    /// A warning for each comment that looks like an accept and accepts
    /// nothing: one malformed, an id no warning on the line below carries, or
    /// no id at all. An id is judged only in a component this build lowers,
    /// and only for an app whose manifest names its hosts: which warnings a
    /// line reports depends on them.
    pub(super) fn unused(&self, file: &File) -> Vec<LowerError> {
        if self.comments.is_empty() {
            return self.malformed.clone();
        }
        let judged = !crate::icons::shipped().is_empty();
        let lowered = crate::lint::reached(file);
        // A component a frame's build leaves out keeps its text, so the
        // comment's own `component` line names the one it is in.
        let inlined = |key: (u32, u32)| {
            self.within.get(&key).is_some_and(|&at| {
                (file.components.iter().zip(&lowered))
                    .any(|(c, lowered)| *lowered && (c.span.source_id, c.span.line) == (key.0, at))
            })
        };
        let reported = self.reported.borrow();
        let mut out = self.malformed.clone();
        for (&(source, below), (head, words)) in &self.comments {
            let line = below - 1;
            let here = reported.get(&(source, below));
            let mut named = false;
            for (col, text) in words {
                if let Some((id, marks)) = punctuated(text) {
                    named = true;
                    out.push(LowerError {
                        id: ID,
                        message: format!(
                            "`{text}` accepts nothing: write the id `{id}` with no `{marks}`, and any reason in a comment of its own"
                        ),
                        span: word(source, line, *col, text),
                    });
                    continue;
                }
                if !id_shaped(text) {
                    continue;
                }
                named = true;
                if !judged
                    || here.is_some_and(|ids| ids.contains(text))
                    || !inlined((source, below))
                {
                    continue;
                }
                let why = match (self.below.get(&(source, below)), here) {
                    (Some(what), _) => format!(
                        "a comment accepts warnings only on the line immediately below it, and {what}"
                    ),
                    (None, Some(ids)) => format!(
                        "of the warnings a comment can accept, line {below} reports only {}",
                        ids.iter()
                            .map(|id| format!("`{id}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    (None, None) => {
                        format!("line {below} reports no warning a comment can accept")
                    }
                };
                out.push(LowerError {
                    id: ID,
                    message: format!("`{text}` accepts nothing: {why}"),
                    span: word(source, line, *col, text),
                });
            }
            if !named {
                out.push(LowerError {
                    id: ID,
                    message: format!(
                        "`// {HEAD}` names no warning id: write the ids of the warnings on line {below} after it, separated by spaces"
                    ),
                    span: word(source, line, *head, HEAD),
                });
            }
        }
        out.sort_by_key(|w| (w.span.source_id, w.span.line, w.span.col));
        out
    }
}

fn word(source_id: u32, line: u32, col: u32, text: &str) -> Span {
    Span {
        line,
        col,
        end_col: col + text.len() as u32,
        source_id,
    }
}

/// A warning id's shape: lowercase words joined by hyphens (`lower-symbol-alias`).
fn id_shaped(text: &str) -> bool {
    text.split('-').count() > 1
        && text.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// An id with punctuation after it (`lower-role-keys:`): the id, and the marks.
fn punctuated(text: &str) -> Option<(&str, &str)> {
    let id = text.trim_end_matches([':', ';', ',', '.']);
    (id.len() < text.len() && id_shaped(id)).then(|| (id, &text[id.len()..]))
}

/// `head` is `exact-accept` run into punctuation (`exact-accept:`,
/// `exact-accept:lower-x`): the mark.
fn mark_after_head(head: &str) -> Option<char> {
    let mark = head.strip_prefix(HEAD)?.chars().next()?;
    [':', ';', ',', '.', '='].contains(&mark).then_some(mark)
}

/// Where `exact-accept` begins in a comment after code on `code`'s line,
/// outside its strings and templates (a template's `${…}` holds code).
fn trailing(code: &str) -> Option<usize> {
    #[derive(Clone, Copy)]
    enum In {
        Code(u32),
        Text,
        Template,
    }
    let mut stack = vec![In::Code(0)];
    let mut chars = code.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let top = *stack.last()?;
        let nested = stack.len() > 1;
        match (top, c) {
            (In::Text | In::Template, '\\') => {
                chars.next();
            }
            (In::Text, '"') | (In::Template, '`') | (In::Code(0), '}') if nested => {
                stack.pop();
            }
            (In::Template, '$') if chars.peek().is_some_and(|&(_, c)| c == '{') => {
                chars.next();
                stack.push(In::Code(0));
            }
            (In::Code(_), '"') => stack.push(In::Text),
            (In::Code(_), '`') => stack.push(In::Template),
            (In::Code(depth), '{' | '}') => {
                let depth = if c == '{' {
                    depth + 1
                } else {
                    depth.saturating_sub(1)
                };
                *stack.last_mut()? = In::Code(depth);
            }
            (In::Code(_), '/') if !nested && code[at..].starts_with("//") => {
                let body = code[at + 2..].trim_start();
                let head = body.split(char::is_whitespace).next().unwrap_or("");
                return (head == HEAD || mark_after_head(head).is_some())
                    .then(|| code.len() - body.len());
            }
            _ => {}
        }
    }
    None
}
