//! Rewrite the safe-area forms LLP 1123 retired into their replacements, value for value.
//! An author's `--exact-safe-area-inset-*` declaration is left for the build to refuse:
//! what replaces it depends on what the subtree meant to read.

use crate::lexer::Lexer;
use crate::{Attr, Expr, File, Node, Span, SyntaxError};

const EDGES: &str = "top right bottom left";

pub(super) fn rewrite(src: &str, file: &File) -> Result<String, Vec<SyntaxError>> {
    let tokens = Lexer::tokenize(src, 1).map_err(|e| vec![e.into()])?;
    let mut starts = vec![0];
    starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let offset = |span: Span, end: bool| {
        starts[span.line as usize - 1] + (if end { span.end_col } else { span.col }) as usize - 1
    };
    let mut attrs = Vec::new();
    for style in file.styles.iter().chain(&file.atoms) {
        attrs.extend(&style.attrs);
    }
    for component in file.components.iter().chain(&file.members) {
        for node in Node::walk(&component.view) {
            if let Node::Element { attrs: own, .. } = node {
                attrs.extend(own);
            }
        }
    }
    let mut edits = Vec::new();
    for attr in attrs {
        let first = tokens
            .iter()
            .position(|t| t.span == attr.span)
            .expect("parsed attribute");
        let end = crate::parser::attribute_value_end(&tokens, first).map_err(|e| vec![e])?;
        let (start, finish) = (offset(attr.span, false), offset(end, true));
        if let Some(text) = replacement(attr)? {
            edits.push((start, finish, text));
        } else {
            let value = &src[offset(attr.span, true)..finish];
            if let Some(read) = region_reads(value) {
                edits.push((offset(attr.span, true), finish, read));
            }
        }
    }
    // Join removals only blanks separate, then take the blanks around each run
    edits.sort_by_key(|(start, end, _)| (*start, *end));
    let mut merged: Vec<(usize, usize, String)> = Vec::new();
    for edit in edits {
        match merged.last_mut() {
            Some(last)
                if last.2.is_empty()
                    && edit.2.is_empty()
                    && src[last.1..edit.0].trim_matches([' ', '\t']).is_empty() =>
            {
                last.1 = edit.1;
            }
            _ => merged.push(edit),
        }
    }
    let mut after = src.to_string();
    for (start, end, text) in merged.into_iter().rev() {
        let (start, end) = if text.is_empty() {
            removal(src, start, end)
        } else {
            (start, end)
        };
        after.replace_range(start..end, &text);
    }
    Ok(after)
}

/// The range that removes the attributes at `start..finish` with the blanks that separate it:
/// its whole line when it stood alone on one, else the blanks before it, or after it when it
/// opens its line.
fn removal(src: &str, start: usize, finish: usize) -> (usize, usize) {
    let from = src[..start].trim_end_matches([' ', '\t']).len();
    let opens = from == 0 || src[..from].ends_with('\n');
    let line_end = src[finish..]
        .find('\n')
        .map_or(src.len(), |i| finish + i + 1);
    if opens && src[finish..line_end].trim().is_empty() {
        (from, line_end)
    } else if opens {
        (
            start,
            src.len() - src[finish..].trim_start_matches([' ', '\t']).len(),
        )
    } else {
        (from, finish)
    }
}

/// The attribute that replaces a retired `-exact-safe-area` or `-exact-scroll-edge-effect`,
/// empty where the value was the default; `None` for any other attribute.
fn replacement(attr: &Attr) -> Result<Option<String>, Vec<SyntaxError>> {
    let retired = matches!(
        attr.name.as_str(),
        "-exact-safe-area" | "-exact-scroll-edge-effect"
    );
    if !retired {
        return Ok(None);
    }
    let refuse = |why: &str| {
        Err(vec![SyntaxError {
            id: "syntax-migrate-safe-area",
            message: format!("cannot rewrite `{}`: {why}", attr.name),
            span: attr.span,
            related: Vec::new(),
        }])
    };
    let Expr::Str(value, _) = &attr.value else {
        return refuse(
            "its value is not a string; write its replacement by hand (docs/recipes/safe-areas.md)",
        );
    };
    let words: Vec<&str> = value.split_ascii_whitespace().collect();
    let edges = |words: &[&str]| {
        !words.is_empty()
            && words
                .iter()
                .enumerate()
                .all(|(i, w)| EDGES.split(' ').any(|e| e == *w) && !words[..i].contains(w))
    };
    Ok(Some(match (attr.name.as_str(), words.as_slice()) {
        ("-exact-safe-area", ["auto"]) | ("-exact-scroll-edge-effect", ["automatic"]) => {
            String::new()
        }
        ("-exact-safe-area", ["none"]) => "-exact-safe-area-ignore=\"container\"".into(),
        ("-exact-safe-area", named) if edges(named) => {
            format!("-exact-safe-area-ignore=\"container {}\"", named.join(" "))
        }
        ("-exact-scroll-edge-effect", [style @ ("soft" | "hard")]) => {
            format!("-exact-scroll-edge-effect-style=\"{EDGES} {style}\"")
        }
        ("-exact-scroll-edge-effect", ["none"]) => {
            format!("-exact-scroll-edge-effect-hidden=\"{EDGES}\"")
        }
        _ => return refuse(&format!("`{value}` is not one of its values")),
    }))
}

/// `text` with each `env(-exact-<region>-inset-<edge>` turned into `var(--exact-…`, the
/// region's per-box read (LLP 1123 D10); `None` when it holds none.
fn region_reads(text: &str) -> Option<String> {
    const RETIRED: &str = "env(-exact-";
    if !text.contains(RETIRED) {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(RETIRED) {
        let name = &rest[at + RETIRED.len()..];
        let region = name
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .next()
            .unwrap_or("");
        out.push_str(&rest[..at]);
        out.push_str(if region.contains("-inset-") {
            "var(--exact-"
        } else {
            RETIRED
        });
        rest = name;
    }
    out.push_str(rest);
    (out != text).then_some(out)
}
