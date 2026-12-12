//! The character references of an HTML attribute value, decoded as an HTML
//! tokenizer decodes them (HTML §13.2.5.72, "Character reference state"):
//! every named reference, the legacy ones also without their `;` unless an
//! `=` or a letter or digit follows, and numeric ones with the spec's
//! replacements. A sanitizer checks a URL after this decoding, so a source
//! written `javascript&colon;…` is a `javascript:` URL.

/// `value` with its character references decoded.
pub(crate) fn decode(value: &str) -> std::borrow::Cow<'_, str> {
    if !value.contains('&') {
        return value.into();
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        let consumed = if let Some(digits) = rest.strip_prefix('#') {
            numeric(digits, &mut out).map(|len| len + 1)
        } else {
            named(rest, &mut out)
        };
        match consumed {
            Some(len) => rest = &rest[len..],
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out.into()
}

/// A named reference after its `&`: pushes what it stands for and returns
/// how much it used, or None when it is text.
fn named(text: &str, out: &mut String) -> Option<usize> {
    let run = text.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let next = text.as_bytes().get(run);
    if run == 0 || next == Some(&b'=') {
        return None;
    }
    let table = include_str!("entities.txt");
    let prefix = format!("&{}", &text[..run]);
    let found = |separator| {
        let start = table.find(&format!("{prefix}{separator}"))? + prefix.len() + 1;
        table[start..].split_ascii_whitespace().next()
    };
    let semicolon = next == Some(&b';');
    let value = if semicolon {
        found(';').or_else(|| found('='))
    } else {
        found('=')
    }?;
    for code in value.split(',') {
        out.push(
            char::from_u32(u32::from_str_radix(code, 16).expect("entity code point"))
                .expect("entity character"),
        );
    }
    Some(run + usize::from(semicolon))
}

/// A numeric reference after its `&#`: pushes its character and returns how
/// much it used, or None when no digit follows.
fn numeric(text: &str, out: &mut String) -> Option<usize> {
    let (digits, radix, lead) = match text.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16, 1),
        None => (text, 10, 0),
    };
    let count = digits
        .bytes()
        .take_while(|b| (*b as char).is_digit(radix))
        .count();
    if count == 0 {
        return None;
    }
    // Past U+10FFFF the value only grows, so stop adding digits.
    let code = digits[..count].chars().fold(0u32, |code, digit| {
        code.saturating_mul(radix)
            .saturating_add(digit.to_digit(radix).unwrap_or(0))
            .min(0x11_0000)
    });
    out.push(replacement(code));
    let semicolon = usize::from(digits.as_bytes().get(count) == Some(&b';'));
    Some(lead + count + semicolon)
}

/// The character a numeric reference stands for: U+FFFD for zero, a
/// surrogate or a value past Unicode, and the windows-1252 characters the
/// spec maps 0x80–0x9F to.
fn replacement(code: u32) -> char {
    const C1: [u32; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
        0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
        0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    let code = match code {
        0x80..=0x9F => C1[(code - 0x80) as usize],
        0 => 0xFFFD,
        _ => code,
    };
    char::from_u32(code).unwrap_or('\u{FFFD}')
}
