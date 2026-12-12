//! Terminal cell-unit length validation: cell keywords, Forma/theme length
//! tokens (resolved before `exact_kernel::style::theme` folds to px), and
//! cell-unit `calc()`/`min()`/`max()`/`clamp()` expressions (#3311).
use contract_syntax::Expr;
use exact_kernel::StyleId;

/// Split `text` on whitespace outside parentheses so math functions like
/// `calc(space.lg * 2)` stay intact as one length part.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0u32;
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        match c {
            '(' => {
                start.get_or_insert(i);
                depth = depth.saturating_add(1);
            }
            ')' => {
                start.get_or_insert(i);
                depth = depth.saturating_sub(1);
            }
            c if c.is_whitespace() && depth == 0 => {
                if let Some(s) = start.take() {
                    parts.push(&text[s..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(s) = start {
        parts.push(&text[s..]);
    }
    parts
}

/// Whether `text` is a `calc()`, `min()`, `max()`, or `clamp()` expression
/// whose every dimension is in terminal cells (`ch`/`lh`), percentages, or
/// Forma/base length tokens that resolve to cells.
fn cell_math(text: &str, row: StyleId, depth: u8) -> bool {
    const MAX_NEST: u8 = 32;
    if depth >= 8 {
        return false;
    }
    let Some(open) = text.find('(') else {
        return false;
    };
    let head = &text[..open];
    if !["calc", "min", "max", "clamp"]
        .iter()
        .any(|f| head.eq_ignore_ascii_case(f))
    {
        return false;
    }
    let bytes = text.as_bytes();
    let mut nest = 0u8;
    let mut close = None;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        match b {
            b'(' => {
                nest = nest.saturating_add(1);
                if nest > MAX_NEST {
                    return false;
                }
            }
            b')' => {
                nest -= 1;
                if nest == 0 {
                    close = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    if close != Some(bytes.len() - 1) {
        return false;
    }
    let inner = text[open + 1..bytes.len() - 1].trim();
    if inner.is_empty() {
        return false;
    }
    let inner_bytes = inner.as_bytes();
    let mut i = 0;
    while i < inner_bytes.len() {
        let b = inner_bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if inner[i..].starts_with("/*") {
            let Some(end) = inner[i + 2..].find("*/") else {
                return false;
            };
            i += end + 4;
            continue;
        }
        if matches!(b, b'+' | b'*' | b'/' | b',' | b'(' | b')') {
            i += 1;
            continue;
        }
        if b == b'-' {
            let next = inner_bytes.get(i + 1).copied();
            if next.is_none_or(|c| !(c.is_ascii_alphabetic() || c == b'_' || c == b'-')) {
                i += 1;
                continue;
            }
        }
        let is_num_start = b.is_ascii_digit()
            || (b == b'.' && inner_bytes.get(i + 1).is_some_and(u8::is_ascii_digit));
        if is_num_start {
            while i < inner_bytes.len() && inner_bytes[i].is_ascii_digit() {
                i += 1;
            }
            if inner_bytes.get(i) == Some(&b'.')
                && inner_bytes.get(i + 1).is_some_and(u8::is_ascii_digit)
            {
                i += 1;
                while i < inner_bytes.len() && inner_bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if matches!(inner_bytes.get(i), Some(b'e' | b'E')) {
                let mut e = i + 1;
                if matches!(inner_bytes.get(e), Some(b'+' | b'-')) {
                    e += 1;
                }
                if inner_bytes.get(e).is_some_and(u8::is_ascii_digit) {
                    i = e;
                    while i < inner_bytes.len() && inner_bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            if inner_bytes.get(i) == Some(&b'%') {
                i += 1;
            } else if inner_bytes
                .get(i)
                .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_' || *c == b'-')
            {
                let u0 = i;
                while i < inner_bytes.len()
                    && (inner_bytes[i].is_ascii_alphanumeric()
                        || matches!(inner_bytes[i], b'_' | b'-'))
                {
                    i += 1;
                }
                let unit = &inner[u0..i];
                if !(unit.eq_ignore_ascii_case("ch") || unit.eq_ignore_ascii_case("lh")) {
                    return false;
                }
            }
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' || b == b'-' {
            let w0 = i;
            i += 1;
            while i < inner_bytes.len()
                && (inner_bytes[i].is_ascii_alphanumeric()
                    || matches!(inner_bytes[i], b'.' | b'_' | b'-'))
            {
                i += 1;
            }
            let word = &inner[w0..i];
            if inner_bytes.get(i) == Some(&b'(') {
                if !["calc", "min", "max", "clamp"]
                    .iter()
                    .any(|f| word.eq_ignore_ascii_case(f))
                {
                    return false;
                }
                continue;
            }
            if ["none", "e", "pi", "infinity", "-infinity", "nan"]
                .iter()
                .any(|k| word.eq_ignore_ascii_case(k))
            {
                continue;
            }
            if !cell_length(word, row, depth + 1) {
                return false;
            }
            continue;
        }
        return false;
    }
    true
}

/// Whether one written length is a terminal length on `row`: a base scale
/// name (unless overridden to pixels in the design), a Forma/theme length
/// token resolving to cells, a cell-unit math function (`calc()`, `min()`,
/// `max()`, `clamp()`), or a size keyword the row takes (LLP 1001.001 D5).
fn cell_length(part: &str, row: StyleId, depth: u8) -> bool {
    let part = part.trim();
    if matches!(part, "0" | "auto" | "none")
        || exact_kernel::SizeKeyword::parse(part).is_some_and(|k| row.admits_size_keyword(k))
        || (!part.contains('(') && part.ends_with('%'))
        || exact_kernel::style::cells::parse(part).is_some()
    {
        return true;
    }
    if depth < 8 {
        if let Some(values) = contract_lower::length_token_values(part) {
            return !values.is_empty() && values.iter().all(|v| cell_length(v, row, depth + 1));
        }
    }
    if exact_kernel::style::scale::is_base(part) && !contract_lower::is_declared_token(part) {
        return true;
    }
    cell_math(part, row, depth)
}

/// The literal lengths in `value` that are not in cells on `row`.
pub(super) fn non_cells(value: &Expr, row: StyleId, out: &mut Vec<String>) {
    match value {
        Expr::Number(n, _) if *n != 0.0 => out.push(format!("{n}")),
        Expr::Str(text, _) => out.extend(
            split_top_level(text)
                .into_iter()
                .filter(|p| !cell_length(p, row, 0))
                .map(str::to_string),
        ),
        Expr::Ternary(cond, yes, no, _) => match contract_syntax::class::eval_const_bool(cond) {
            Some(true) => non_cells(yes, row, out),
            Some(false) => non_cells(no, row, out),
            None => {
                non_cells(yes, row, out);
                non_cells(no, row, out);
            }
        },
        Expr::Match {
            some: yes,
            none: no,
            ..
        } => {
            non_cells(yes, row, out);
            non_cells(no, row, out);
        }
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => non_cells(body, row, out),
        _ => {}
    }
}
