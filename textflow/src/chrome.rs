//! Chromium's pair table for Latin-1 line breaks.
//! @ref LLP 1043 §4 C — Pretext's corpora showed where the walker and Chrome disagree.
//!
//! Blink decides a break between two characters in U+0021..=U+00FF from a
//! generated table, `kFastLineBreakTable` (Chromium
//! `third_party/blink/renderer/platform/text/character_property_data_generator.cc`,
//! BSD-3-Clause, © The Chromium Authors), before it asks ICU. The rows below are
//! that table as Pretext decoded it (`src/generated/engine-break-data.ts`, MIT,
//! © Pretext contributors), factored into 14 distinct rows and 13 distinct
//! columns; WebKit's table differs from it in 14 of 6,244 bytes.

/// Row class of the character before a break, indexed by `char - 0x21`.
const BEFORE: [u8; 223] = [
    0, 1, 2, 3, 4, 2, 5, 5, 4, 2, 4, 4, 6, 4, 7, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 4, 4, 8, 2, 2, 9, 8,
    8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 5, 4, 4, 8, 8, 8,
    8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 5, 10, 0, 2, 8,
    8, 8, 8, 8, 8, 11, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8,
    8, 5, 5, 12, 12, 12, 12, 8, 8, 8, 8, 8, 5, 8, 13, 8, 8, 12, 12, 8, 8, 5, 8, 8, 8, 8, 8, 8, 5,
    8, 8, 8, 5, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8,
    8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8,
    8, 8, 8, 8,
];
/// Column class of the character after a break, indexed by `char - 0x21`.
const AFTER: [u8; 223] = [
    0, 1, 2, 3, 4, 2, 1, 5, 0, 2, 4, 0, 6, 0, 0, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 0, 0, 8, 2, 2, 0, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 5, 4, 0, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 5, 6, 0, 2, 6, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9,
    10, 10, 10, 10, 10, 11, 11, 11, 11, 11, 0, 11, 0, 11, 11, 10, 10, 11, 11, 12, 11, 11, 11, 11,
    11, 11, 0, 11, 11, 11, 10, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11,
    11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11,
    11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11,
];
/// Bit `after` of row `before`: a line may start between the two characters.
const PAIRS: [u16; 14] = [
    0b1110100100000,
    0b0000100100000,
    0b1000100100000,
    0b1010000000000,
    0b1010100100000,
    0b0000000000000,
    0b1011101110110,
    0b1110000000000,
    0b1000000000000,
    0b1110111111100,
    0b1111100100000,
    0b1111111111111,
    0b1010000111000,
    0b1111110111100,
];

/// Chrome's answer for a pair of characters in U+0021..=U+00FF.
pub(crate) fn breaks(before: char, after: char) -> bool {
    let (b, a) = (before as usize - 0x21, after as usize - 0x21);
    PAIRS[BEFORE[b] as usize] >> AFTER[a] & 1 == 1
}

/// The walker's choice between `before` and `after` where it does not defer
/// to UAX #14: `None` defers. The host's ordinary paragraphs give this to
/// their line breaker so both paths break alike (LLP 1085.000 G6, #436):
/// only `\n` forces a break; `\u{b}`, `\u{c}` and preserved `\r` glue to their
/// neighbours (except after a space when text follows); `\u{85}`, `\u{2028}`,
/// `\u{2029}` and collapsed `\r` open soft breaks after themselves; `-` before
/// a digit breaks only after a letter or digit; otherwise Chrome's Latin-1
/// pair table.
///
/// `after_ignored` is the first code point at or after `after` that is neither
/// `\r` nor `\u{c}` (needed when `preserved` is true and `after` is one of
/// those controls so trailing ignored controls stay with preceding spaces).
pub fn chrome_break_for(
    before_before: Option<char>,
    before: char,
    after: char,
    after_ignored: Option<char>,
    preserved: bool,
) -> Option<bool> {
    let space = |c: char| matches!(c, ' ' | '\t');
    let blank = |c: char| space(c) || (!preserved && c == '\r');
    let glue = |c: char| c == '\u{b}' || c == '\u{c}' || (preserved && c == '\r');
    let separator = |c: char| matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}');
    let latin1 = |c: char| ('\u{21}'..='\u{ff}').contains(&c);
    if before == '\n' || after == '\n' {
        None
    } else if blank(after) {
        Some(false)
    } else if glue(after) {
        let trailing_ignored = preserved
            && matches!(after, '\r' | '\u{c}')
            && after_ignored.is_none_or(|c| space(c) || c == '\n');
        Some(blank(before) && !trailing_ignored)
    } else if glue(before) {
        Some(false)
    } else if blank(before) || separator(before) {
        Some(true)
    } else if separator(after) {
        Some(false)
    } else if before == '-' && after.is_ascii_digit() {
        Some(before_before.is_some_and(|c| c.is_ascii_alphanumeric()))
    } else if latin1(before) && latin1(after) && !(before == '-' && !after.is_ascii()) {
        Some(breaks(before, after))
    } else {
        None
    }
}

/// Collapsed-mode shorthand for [`chrome_break_for`].
pub fn chrome_break(before_before: Option<char>, before: char, after: char) -> Option<bool> {
    chrome_break_for(before_before, before, after, None, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The host's ordinary paragraphs break as the walker does (LLP
    /// 1085.000 G6): after a space, never before one, Chrome's table between
    /// Latin-1 characters, a URL's `-2` but not a negative number's, and
    /// Chrome's control-character rules (#436).
    #[test]
    fn chrome_break_is_the_walkers_rule() {
        assert_eq!(chrome_break(Some('a'), ' ', 'b'), Some(true));
        assert_eq!(chrome_break(Some('a'), 'b', ' '), Some(false));
        assert_eq!(chrome_break(Some('a'), '-', '2'), Some(true));
        assert_eq!(chrome_break(Some(' '), '-', '2'), Some(false));
        assert_eq!(chrome_break(None, '-', '2'), Some(false));
        assert_eq!(chrome_break(Some('a'), 'b', '\n'), None);
        assert_eq!(chrome_break(Some('a'), '\u{4e00}', '\u{4e01}'), None);
        assert_eq!(
            chrome_break_for(None, 'a', '\r', Some('b'), true),
            Some(false)
        );
        assert_eq!(chrome_break_for(None, '\r', 'b', None, true), Some(false));
        assert_eq!(
            chrome_break_for(None, ' ', '\r', Some('b'), true),
            Some(true)
        );
        assert_eq!(
            chrome_break_for(None, ' ', '\r', Some(' '), true),
            Some(false)
        );
        assert_eq!(chrome_break_for(None, ' ', '\r', None, true), Some(false));
        assert_eq!(chrome_break_for(None, '\r', 'b', None, false), Some(true));
        assert_eq!(
            chrome_break_for(None, 'a', '\u{c}', Some('b'), false),
            Some(false)
        );
        assert_eq!(
            chrome_break_for(None, '\u{c}', 'b', None, false),
            Some(false)
        );
        assert_eq!(
            chrome_break_for(None, 'a', '\u{b}', None, true),
            Some(false)
        );
        assert_eq!(
            chrome_break_for(None, '\u{b}', 'b', None, true),
            Some(false)
        );
        for sep in ['\u{85}', '\u{2028}', '\u{2029}'] {
            assert_eq!(chrome_break_for(None, 'a', sep, None, true), Some(false));
            assert_eq!(chrome_break_for(None, sep, 'b', None, true), Some(true));
            assert_eq!(chrome_break_for(None, sep, ' ', None, true), Some(false));
            assert_eq!(
                chrome_break_for(None, sep, '\r', Some('b'), true),
                Some(false)
            );
        }
        for before in '\u{21}'..='\u{ff}' {
            for after in '\u{21}'..='\u{ff}' {
                // NEL is a soft-break separator; `-` has its own rules.
                if [before, after].contains(&'\u{85}')
                    || before == '-' && (after.is_ascii_digit() || !after.is_ascii())
                {
                    continue;
                }
                assert_eq!(
                    chrome_break(Some('x'), before, after),
                    Some(breaks(before, after)),
                    "{before:?} {after:?}"
                );
            }
        }
    }
}
