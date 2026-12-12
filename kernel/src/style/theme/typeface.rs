//! Type and family tokens' entries (LLP 1121 D3, D6; stage 6 C). A type
//! token is CSS `font` syntax, `[style] [weight] size[/line-height]
//! [family]`, and names only the longhands it writes; `font="type.body"`
//! lowers to one row a longhand, each naming the token, and each reads its
//! own part here. A family is a font stack. In a bound table the family is
//! the plan's stack id, `#12`, as the runner and the compiler write it
//! ([`entry`]), since `font-family` holds a stack.

use crate::StyleId;

/// A type entry's parts, as their rows read them.
#[derive(Debug, Clone, PartialEq)]
pub struct TypeParts<'a> {
    /// `italic`.
    pub style: Option<&'a str>,
    /// The weight's text, a number.
    pub weight: Option<&'a str>,
    /// The size's text: px, `rem`, `em` or a text style.
    pub size: &'a str,
    /// The line height's text.
    pub leading: Option<&'a str>,
    /// The family: a stack's text, or `#<id>` in a bound table.
    pub family: Option<&'a str>,
}

/// Whether `s` is a single balanced `calc()`, `min()`, `max()` or `clamp()` call.
fn is_math_call(s: &str) -> bool {
    let Some(open) = s.find('(') else {
        return false;
    };
    let name = &s[..open];
    if !s.ends_with(')')
        || !["calc", "min", "max", "clamp"]
            .iter()
            .any(|f| name.eq_ignore_ascii_case(f))
    {
        return false;
    }
    let mut depth = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && i + 1 != s.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// First top-level whitespace-separated token of `text` and the unconsumed tail,
/// keeping parenthesized calls and quoted strings intact.
fn next_token(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let (mut depth, mut quote, mut escaped) = (0usize, None, false);
    for (i, c) in text.char_indices() {
        if quote == Some('"') && std::mem::take(&mut escaped) {
            continue;
        }
        match (quote, c) {
            (Some('"'), '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, c) if depth == 0 && c.is_whitespace() => return (&text[..i], &text[i..]),
            _ => {}
        }
    }
    (text, "")
}

/// Split `text` at the first `/` outside parentheses and quotes.
fn split_slash_top(text: &str) -> (&str, Option<&str>) {
    let (mut depth, mut quote, mut escaped) = (0usize, None, false);
    for (i, c) in text.char_indices() {
        if quote == Some('"') && std::mem::take(&mut escaped) {
            continue;
        }
        match (quote, c) {
            (Some('"'), '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, '/') if depth == 0 => return (&text[..i], Some(&text[i + 1..])),
            _ => {}
        }
    }
    (text, None)
}

/// Whether `word` reads as a type value's size: a dimension, a named text
/// style, or a CSS math function (`calc()`, `min()`, `max()`, `clamp()`).
fn is_size(word: &str) -> bool {
    let (raw, _) = split_slash_top(word);
    if is_math_call(raw) {
        return true;
    }
    let size = raw.to_ascii_lowercase();
    size.starts_with("-exact-")
        || size.starts_with("-apple-system-")
        || ["px", "rem", "em"].iter().any(|u| {
            size.strip_suffix(u)
                .is_some_and(|n| n.parse::<f64>().is_ok())
        })
}

/// A type value's parts, as the crate writes it (`Type::css`): the style
/// and the weight before the size, the line height after a `/`, the family
/// the rest. `None` for a text that is no type value.
pub fn parts(text: &str) -> Option<TypeParts<'_>> {
    let text = text.trim();
    let (mut style, mut weight) = (None, None);
    let mut rest = text;
    loop {
        let (word, tail) = next_token(rest);
        if word.is_empty() {
            return None;
        }
        if is_size(word) {
            let (size, mut leading) = split_slash_top(word);
            let mut after = tail;
            if leading == Some("") {
                let (l, next) = next_token(after);
                if l.is_empty() {
                    return None;
                }
                leading = Some(l);
                after = next;
            } else if leading.is_none() {
                if let Some(after_slash) = after.trim_start().strip_prefix('/') {
                    let (l, next) = next_token(after_slash);
                    if l.is_empty() {
                        return None;
                    }
                    leading = Some(l);
                    after = next;
                }
            }
            let family = after.trim();
            return Some(TypeParts {
                style,
                weight,
                size,
                leading,
                family: (!family.is_empty()).then_some(family),
            });
        }
        match word {
            "italic" if style.is_none() => style = Some(word),
            w if weight.is_none() && w.parse::<u16>().is_ok() => weight = Some(w),
            _ => return None,
        }
        rest = tail;
    }
}

/// The rows a type token may write, and a family token's.
pub fn admits_type(id: StyleId) -> bool {
    matches!(
        id,
        StyleId::FontStyle
            | StyleId::FontWeight
            | StyleId::FontSize
            | StyleId::LineHeight
            | StyleId::FontFamily
    )
}

/// Row `id`'s part of type entry `value`; `None` when it writes none.
pub fn part(id: StyleId, value: &str) -> Option<super::super::StyleValue<'static>> {
    use super::super::StyleValue;
    let p = parts(value)?;
    let text = match id {
        StyleId::FontStyle => p.style?,
        StyleId::FontWeight => {
            return Some(StyleValue::Number(exact_num::parse_f64(p.weight?).ok()?))
        }
        StyleId::FontSize => p.size,
        StyleId::LineHeight => {
            let l = p.leading?;
            return Some(match exact_num::parse_f64(l) {
                Ok(n) => StyleValue::Number(n),
                Err(_) => StyleValue::Text(String::from(l).into()),
            });
        }
        StyleId::FontFamily => return family(p.family?),
        _ => return None,
    };
    Some(StyleValue::Text(String::from(text).into()))
}

/// A bound family's stack id, `#12`, as `font-family` holds it.
/// `u16::MAX` (`exact_plan::HOST_FONT_STACK`) is reserved for the platform control font.
pub fn family(value: &str) -> Option<super::super::StyleValue<'static>> {
    let id: u16 = value.trim().strip_prefix('#')?.parse().ok()?;
    (id != u16::MAX).then(|| super::super::StyleValue::Number(f64::from(id)))
}

/// A type or family token's value as a bound table holds it: its family's
/// text replaced by the stack `stack` gives it (`#12`). `None` when the
/// family names no stack the plan has, or the text is no type value.
pub fn entry(
    kind: super::Kind,
    value: &str,
    stack: impl Fn(&str) -> Option<u16>,
) -> Option<String> {
    match kind {
        super::Kind::Family => Some(format!("#{}", stack(value.trim())?)),
        super::Kind::Type => {
            let p = parts(value)?;
            let Some(family) = p.family else {
                return Some(value.trim().to_string());
            };
            let at = value.trim().len() - family.len();
            Some(format!("{}#{}", &value.trim()[..at], stack(family)?))
        }
        _ => Some(value.to_string()),
    }
}

/// The generic families a plan's stack names as such, not as a family.
const GENERICS: [&str; 9] = [
    "system-ui",
    "ui-sans-serif",
    "sans-serif",
    "ui-serif",
    "serif",
    "ui-monospace",
    "monospace",
    "ui-rounded",
    "-apple-system",
];

/// A family stack's members, split at the commas outside quotes: each a
/// family (`true`) or a generic family by its name. A member is generic
/// only unquoted, as the compiler reads it; a quoted one, or any other
/// name, is a family. `-apple-system` is a generic of its own, the plan's
/// member kind: a native host draws it as `system-ui` and the web writes it
/// as written.
pub fn family_members(text: &str) -> Vec<(bool, String)> {
    let (mut members, mut start, mut quote) = (Vec::new(), 0, None);
    for (i, c) in text.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, ',') => {
                members.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    members.push(&text[start..]);
    members
        .into_iter()
        .map(|m| {
            let m = m.trim();
            let quoted = m.len() >= 2
                && (m.starts_with('"') && m.ends_with('"')
                    || m.starts_with('\'') && m.ends_with('\''));
            if quoted {
                return (true, m[1..m.len() - 1].to_string());
            }
            let lower = m.to_ascii_lowercase();
            if GENERICS.contains(&lower.as_str()) {
                (false, lower)
            } else {
                // Its identifiers joined by single spaces (CSS Fonts 4 §2.1).
                let name = m.split_ascii_whitespace().collect::<Vec<_>>();
                (true, name.join(" "))
            }
        })
        .collect()
}

/// A family stack's text as a key ([`family_key`]), by its members
/// ([`family_members`]).
pub fn family_key_of(text: &str) -> String {
    let members = family_members(text);
    family_key(members.iter().map(|(f, n)| (*f, n.as_str())))
}

/// A family stack's members as a key, each a family (`true`) or a generic
/// family by its name: a family's name quoted, each lower-cased (its spaces
/// as written: `"A  B"` is not `"A B"`), joined by `,` (a plan's stacks are
/// matched by it).
pub fn family_key<'a>(members: impl IntoIterator<Item = (bool, &'a str)>) -> String {
    members
        .into_iter()
        .map(|(family, m)| {
            let name = m.to_ascii_lowercase();
            if family {
                format!("\"{name}\"")
            } else {
                name
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StyleValue;

    #[test]
    fn each_row_reads_its_part() {
        let v = "italic 600 -exact-body/1.35 #12";
        assert_eq!(
            part(StyleId::FontStyle, v),
            Some(StyleValue::Text("italic".into()))
        );
        assert_eq!(
            part(StyleId::FontWeight, v),
            Some(StyleValue::Number(600.0))
        );
        assert_eq!(
            part(StyleId::FontSize, v),
            Some(StyleValue::Text("-exact-body".into()))
        );
        assert_eq!(part(StyleId::LineHeight, v), Some(StyleValue::Number(1.35)));
        assert_eq!(part(StyleId::FontFamily, v), Some(StyleValue::Number(12.0)));
        assert_eq!(part(StyleId::FontWeight, "16px/20px"), None);
        assert_eq!(
            part(StyleId::LineHeight, "16px/20px"),
            Some(StyleValue::Text("20px".into()))
        );
        let e = entry(
            super::super::Kind::Type,
            "600 1rem \"Inter\", sans-serif",
            |f| (family_key_of(f) == "\"inter\",sans-serif").then_some(9),
        );
        assert_eq!(e.as_deref(), Some("600 1rem #9"));
        assert_eq!(parts("Inter"), None);
        assert_ne!(family_key_of("\"serif\""), family_key_of("serif"));
        assert_ne!(family_key_of("\"A,B\""), family_key_of("A, B"));
        assert_eq!(
            family_key_of("Fira  \tSans"),
            family_key_of("\"Fira Sans\"")
        );
        assert_eq!(
            family_members("\"A,B\", serif"),
            [(true, "A,B".to_string()), (false, "serif".to_string())]
        );
        assert_eq!(
            family_key_of("-Apple-System, Georgia"),
            "-apple-system,\"georgia\""
        );
        assert_eq!(
            family_members("'-apple-system'"),
            [(true, "-apple-system".to_string())]
        );

        let math = "600 max(23px, 1.3529rem)/1.2174 \"Some Family\"";
        let bound = entry(super::super::Kind::Type, math, |f| {
            (family_key_of(f) == "\"some family\"").then_some(7)
        });
        assert_eq!(bound.as_deref(), Some("600 max(23px, 1.3529rem)/1.2174 #7"));
        let bound = bound.unwrap();
        assert_eq!(
            part(StyleId::FontWeight, &bound),
            Some(StyleValue::Number(600.0))
        );
        assert_eq!(
            part(StyleId::FontSize, &bound),
            Some(StyleValue::Text("max(23px, 1.3529rem)".into()))
        );
        assert_eq!(
            part(StyleId::LineHeight, &bound),
            Some(StyleValue::Number(1.2174))
        );
        assert_eq!(
            part(StyleId::FontFamily, &bound),
            Some(StyleValue::Number(7.0))
        );

        let dual = "italic clamp(14px, 0.5rem + 8px, 24px) / max(28px, 1.65rem) Inter";
        let p = parts(dual).unwrap();
        assert_eq!(p.style, Some("italic"));
        assert_eq!(p.size, "clamp(14px, 0.5rem + 8px, 24px)");
        assert_eq!(p.leading, Some("max(28px, 1.65rem)"));
        assert_eq!(p.family, Some("Inter"));
        assert_eq!(
            parts("calc(2rem / 2)/1.4 Inter").unwrap().size,
            "calc(2rem / 2)"
        );
        assert_eq!(
            parts("min(-exact-subheadline, 31px)/1.2").unwrap().size,
            "min(-exact-subheadline, 31px)"
        );
        assert_eq!(family("#12"), Some(StyleValue::Number(12.0)));
        assert_eq!(family("#65535"), None);
    }
}
