//! JSON text to values, as serde_json 1.0 reads it: its grammar, its errors
//! and the line and column it reports them at, and its recursion limit of
//! 128 — except that a number with a fraction or an exponent (or past 64
//! bits) is correctly rounded (`exact_num`), so a value JavaScript wrote
//! arrives as exactly JavaScript's value. serde_json's parser can land one
//! unit in the last place away for 16–17 digit numbers.

use crate::json::{Json, Number, Object};
use std::fmt;

/// Why text is not JSON, and where: serde_json's message and position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    code: Code,
    line: usize,
    column: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Code {
    EofWhileParsingList,
    EofWhileParsingObject,
    EofWhileParsingString,
    EofWhileParsingValue,
    ExpectedColon,
    ExpectedListCommaOrEnd,
    ExpectedObjectCommaOrEnd,
    ExpectedSomeIdent,
    ExpectedSomeValue,
    InvalidEscape,
    InvalidNumber,
    NumberOutOfRange,
    InvalidUnicodeCodePoint,
    ControlCharacterWhileParsingString,
    KeyMustBeAString,
    LoneLeadingSurrogateInHexEscape,
    TrailingComma,
    TrailingCharacters,
    UnexpectedEndOfHexEscape,
    RecursionLimitExceeded,
}

impl Code {
    fn text(self) -> &'static str {
        match self {
            Code::EofWhileParsingList => "EOF while parsing a list",
            Code::EofWhileParsingObject => "EOF while parsing an object",
            Code::EofWhileParsingString => "EOF while parsing a string",
            Code::EofWhileParsingValue => "EOF while parsing a value",
            Code::ExpectedColon => "expected `:`",
            Code::ExpectedListCommaOrEnd => "expected `,` or `]`",
            Code::ExpectedObjectCommaOrEnd => "expected `,` or `}`",
            Code::ExpectedSomeIdent => "expected ident",
            Code::ExpectedSomeValue => "expected value",
            Code::InvalidEscape => "invalid escape",
            Code::InvalidNumber => "invalid number",
            Code::NumberOutOfRange => "number out of range",
            Code::InvalidUnicodeCodePoint => "invalid unicode code point",
            Code::ControlCharacterWhileParsingString => {
                "control character (\\u0000-\\u001F) found while parsing a string"
            }
            Code::KeyMustBeAString => "key must be a string",
            Code::LoneLeadingSurrogateInHexEscape => "lone leading surrogate in hex escape",
            Code::TrailingComma => "trailing comma",
            Code::TrailingCharacters => "trailing characters",
            Code::UnexpectedEndOfHexEscape => "unexpected end of hex escape",
            Code::RecursionLimitExceeded => "recursion limit exceeded",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at line {} column {}",
            self.code.text(),
            self.line,
            self.column
        )
    }
}

impl std::error::Error for Error {}

/// `bytes` as one JSON value, with nothing but whitespace after it.
pub fn parse(bytes: &[u8]) -> Result<Json, Error> {
    let mut parser = Parser::new(bytes);
    let value = parser.value(Tree)?;
    parser.end()?;
    Ok(value)
}

/// What a caller makes of each kind of value, as the parser reaches it.
pub(crate) trait Visit: Sized {
    type Out;
    fn null(self) -> Self::Out;
    fn bool(self, value: bool) -> Self::Out;
    fn number(self, value: Number) -> Self::Out;
    fn string(self, value: &str) -> Self::Out;
    /// Pull every element through `items` (until it answers `None`).
    fn array(self, items: &mut Items<'_, '_>) -> Result<Self::Out, Error>;
    /// Pull every member through `members` (until its key is `None`).
    fn object(self, members: &mut Members<'_, '_>) -> Result<Self::Out, Error>;
}

/// The value tree.
pub(crate) struct Tree;

impl Visit for Tree {
    type Out = Json;
    fn null(self) -> Json {
        Json::Null
    }
    fn bool(self, value: bool) -> Json {
        Json::Bool(value)
    }
    fn number(self, value: Number) -> Json {
        Json::Number(value)
    }
    fn string(self, value: &str) -> Json {
        Json::String(value.to_owned())
    }
    fn array(self, items: &mut Items<'_, '_>) -> Result<Json, Error> {
        let mut out = Vec::new();
        while let Some(item) = items.next(Tree)? {
            out.push(item);
        }
        Ok(Json::Array(out))
    }
    fn object(self, members: &mut Members<'_, '_>) -> Result<Json, Error> {
        let mut out = Vec::new();
        while let Some(key) = members.key()? {
            let key = key.to_owned();
            out.push((key, members.value(Tree)?));
        }
        Ok(Json::Object(Object::of(out)))
    }
}

pub(crate) struct Parser<'a> {
    bytes: &'a [u8],
    /// Present when input came from a validated `&str`, letting unescaped
    /// strings slice directly in O(1) without re-running UTF-8 validation.
    source: Option<&'a str>,
    at: usize,
    /// serde_json's `remaining_depth`.
    depth: u8,
    scratch: Vec<u8>,
}

#[inline(always)]
fn has_zero_byte(x: u64) -> u64 {
    x.wrapping_sub(0x0101_0101_0101_0101) & !x & 0x8080_8080_8080_8080
}

#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
#[inline(always)]
fn has_neon() -> bool {
    #[cfg(target_vendor = "apple")]
    {
        true
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        std::arch::is_aarch64_feature_detected!("neon")
    }
}

#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
#[target_feature(enable = "neon")]
unsafe fn scan_string_plain_neon(bytes: &[u8], mut i: usize) -> (usize, bool) {
    use std::arch::aarch64::*;
    let len = bytes.len();
    let v_quote = vdupq_n_u8(b'"');
    let v_slash = vdupq_n_u8(b'\\');
    let v_ctrl = vdupq_n_u8(0x20);
    while len - i >= 16 {
        let v = vld1q_u8(bytes.as_ptr().add(i));
        let m = vorrq_u8(
            vorrq_u8(vceqq_u8(v, v_quote), vceqq_u8(v, v_slash)),
            vcltq_u8(v, v_ctrl),
        );
        if vmaxvq_u8(m) != 0 {
            let nibbles = vget_lane_u64::<0>(vreinterpret_u64_u8(vshrn_n_u16::<4>(
                vreinterpretq_u16_u8(m),
            )));
            return (i + (nibbles.trailing_zeros() >> 2) as usize, true);
        }
        i += 16;
    }
    (i, false)
}

/// First index in `bytes` from `at` where the byte is `< 0x20`, `"` or `\`.
#[inline]
pub(crate) fn scan_string_plain(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    #[cfg(all(target_arch = "aarch64", target_endian = "little"))]
    if len - i >= 16 && has_neon() {
        // SAFETY: `has_neon()` verified NEON support; `len - i >= 16` bounds every load.
        let (next, found) = unsafe { scan_string_plain_neon(bytes, i) };
        if found {
            return next;
        }
        i = next;
    }
    while len - i >= 8 {
        let w = u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
        let ctrl = w.wrapping_sub(0x2020_2020_2020_2020) & !w & 0x8080_8080_8080_8080;
        let quote = has_zero_byte(w ^ 0x2222_2222_2222_2222);
        let slash = has_zero_byte(w ^ 0x5c5c_5c5c_5c5c_5c5c);
        let hit = ctrl | quote | slash;
        if hit != 0 {
            return i + (hit.trailing_zeros() >> 3) as usize;
        }
        i += 8;
    }
    while i < len {
        let byte = bytes[i];
        if byte == b'"' || byte == b'\\' || byte < 0x20 {
            break;
        }
        i += 1;
    }
    i
}

const HEX_LUT: [u8; 256] = {
    let mut lut = [0xFFu8; 256];
    let mut i = 0usize;
    while i < 10 {
        lut[b'0' as usize + i] = i as u8;
        i += 1;
    }
    let mut i = 0usize;
    while i < 6 {
        lut[b'a' as usize + i] = (10 + i) as u8;
        lut[b'A' as usize + i] = (10 + i) as u8;
        i += 1;
    }
    lut
};

/// An array's elements, pulled one at a time.
pub(crate) struct Items<'p, 'a> {
    parser: &'p mut Parser<'a>,
    first: bool,
}

/// An object's members, pulled a key and then its value at a time.
pub(crate) struct Members<'p, 'a> {
    parser: &'p mut Parser<'a>,
    first: bool,
}

impl<'a> Parser<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Parser {
            bytes,
            source: None,
            at: 0,
            depth: 128,
            scratch: Vec::new(),
        }
    }

    pub(crate) fn from_str(text: &'a str) -> Self {
        Parser {
            bytes: text.as_bytes(),
            source: Some(text),
            at: 0,
            depth: 128,
            scratch: Vec::new(),
        }
    }

    /// serde_json's line (from 1) and column (bytes since the line began).
    fn error_at(&self, at: usize, code: Code) -> Error {
        let line_start = self.bytes[..at]
            .iter()
            .rposition(|&b| b == b'\n')
            .map_or(0, |p| p + 1);
        let line = 1 + self.bytes[..line_start]
            .iter()
            .filter(|&&b| b == b'\n')
            .count();
        Error {
            code,
            line,
            column: at - line_start,
        }
    }

    /// An error caused by a byte already consumed.
    fn error(&self, code: Code) -> Error {
        self.error_at(self.at, code)
    }

    /// An error caused by the byte not yet consumed.
    fn peek_error(&self, code: Code) -> Error {
        self.error_at((self.at + 1).min(self.bytes.len()), code)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        Some(byte)
    }

    /// The next byte after whitespace, not consumed.
    #[inline(always)]
    fn whitespace(&mut self) -> Option<u8> {
        let bytes = self.bytes;
        let mut i = self.at;
        let &first = bytes.get(i)?;
        if first > b' ' {
            return Some(first);
        }
        while let Some(&b) = bytes.get(i) {
            if !matches!(b, b' ' | b'\n' | b'\t' | b'\r') {
                self.at = i;
                return Some(b);
            }
            i += 1;
        }
        self.at = i;
        None
    }

    /// Only whitespace remains.
    pub(crate) fn end(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Ok(()),
        }
    }

    pub(crate) fn value<V: Visit>(&mut self, visit: V) -> Result<V::Out, Error> {
        let Some(peek) = self.whitespace() else {
            return Err(self.peek_error(Code::EofWhileParsingValue));
        };
        match peek {
            b'n' => {
                self.at += 1;
                self.ident(b"ull")?;
                Ok(visit.null())
            }
            b't' => {
                self.at += 1;
                self.ident(b"rue")?;
                Ok(visit.bool(true))
            }
            b'f' => {
                self.at += 1;
                self.ident(b"alse")?;
                Ok(visit.bool(false))
            }
            b'-' => {
                let start = self.at;
                self.at += 1;
                Ok(visit.number(self.number(start, false)?))
            }
            b'0'..=b'9' => {
                let start = self.at;
                Ok(visit.number(self.number(start, true)?))
            }
            b'"' => {
                self.at += 1;
                let text = self.string()?;
                Ok(visit.string(text))
            }
            b'[' => {
                self.enter()?;
                self.at += 1;
                let out = visit.array(&mut Items {
                    parser: self,
                    first: true,
                });
                self.depth += 1;
                let out = out?;
                self.end_array()?;
                Ok(out)
            }
            b'{' => {
                self.enter()?;
                self.at += 1;
                let out = visit.object(&mut Members {
                    parser: self,
                    first: true,
                });
                self.depth += 1;
                let out = out?;
                self.end_object()?;
                Ok(out)
            }
            _ => Err(self.peek_error(Code::ExpectedSomeValue)),
        }
    }

    fn enter(&mut self) -> Result<(), Error> {
        self.depth -= 1;
        if self.depth == 0 {
            return Err(self.peek_error(Code::RecursionLimitExceeded));
        }
        Ok(())
    }

    fn end_array(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(b']') => {
                self.at += 1;
                Ok(())
            }
            Some(b',') => {
                self.at += 1;
                match self.whitespace() {
                    Some(b']') => Err(self.peek_error(Code::TrailingComma)),
                    _ => Err(self.peek_error(Code::TrailingCharacters)),
                }
            }
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Err(self.peek_error(Code::EofWhileParsingList)),
        }
    }

    fn end_object(&mut self) -> Result<(), Error> {
        match self.whitespace() {
            Some(b'}') => {
                self.at += 1;
                Ok(())
            }
            Some(b',') => Err(self.peek_error(Code::TrailingComma)),
            Some(_) => Err(self.peek_error(Code::TrailingCharacters)),
            None => Err(self.peek_error(Code::EofWhileParsingObject)),
        }
    }

    #[inline]
    fn ident(&mut self, rest: &[u8]) -> Result<(), Error> {
        if self.bytes.get(self.at..self.at + rest.len()) == Some(rest) {
            self.at += rest.len();
            return Ok(());
        }
        for &expected in rest {
            match self.next() {
                None => return Err(self.error(Code::EofWhileParsingValue)),
                Some(byte) if byte != expected => return Err(self.error(Code::ExpectedSomeIdent)),
                Some(_) => {}
            }
        }
        Ok(())
    }

    /// A number whose text began at `start` (its `-`, if negative, already
    /// consumed). An integer that fits 64 bits stays an integer; anything
    /// else is a float, read from its whole text and correctly rounded.
    fn number(&mut self, start: usize, positive: bool) -> Result<Number, Error> {
        let bytes = self.bytes;
        let mut i = self.at;
        let mut significand = 0u64;
        let mut overflowed = false;
        let mut zero = true;
        match bytes.get(i).copied() {
            None => {
                self.at = i;
                return Err(self.error(Code::EofWhileParsingValue));
            }
            Some(b'0') => {
                i += 1;
                if bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    self.at = i;
                    return Err(self.peek_error(Code::InvalidNumber));
                }
            }
            Some(first @ b'1'..=b'9') => {
                i += 1;
                significand = u64::from(first - b'0');
                zero = false;
                let mut digits = 1u32;
                while let Some(&b) = bytes.get(i) {
                    let d = b.wrapping_sub(b'0');
                    if d > 9 {
                        break;
                    }
                    i += 1;
                    if digits < 19 {
                        significand = significand * 10 + u64::from(d);
                        digits += 1;
                    } else if !overflowed {
                        match significand
                            .checked_mul(10)
                            .and_then(|n| n.checked_add(u64::from(d)))
                        {
                            Some(n) => significand = n,
                            None => overflowed = true,
                        }
                    }
                }
            }
            Some(_) => {
                self.at = i + 1;
                return Err(self.error(Code::InvalidNumber));
            }
        }
        let mut float = overflowed;
        let mut exact_sig = !overflowed;
        let mut frac_exp = 0i32;
        const MAX_EXACT_SIG: u64 = (1u64 << 53) - 1;
        if bytes.get(i) == Some(&b'.') {
            float = true;
            i += 1;
            let mut any = false;
            while let Some(&b) = bytes.get(i) {
                let d = b.wrapping_sub(b'0');
                if d > 9 {
                    break;
                }
                i += 1;
                any = true;
                zero &= d == 0;
                if exact_sig {
                    if significand <= (MAX_EXACT_SIG - u64::from(d)) / 10 && frac_exp > -1_000_000 {
                        significand = significand * 10 + u64::from(d);
                        frac_exp -= 1;
                    } else if d != 0 {
                        exact_sig = false;
                    }
                }
            }
            if !any {
                self.at = i;
                return Err(match bytes.get(i) {
                    Some(_) => self.peek_error(Code::InvalidNumber),
                    None => self.peek_error(Code::EofWhileParsingValue),
                });
            }
        }
        let mut sci_exp = 0i32;
        if matches!(bytes.get(i), Some(b'e' | b'E')) {
            float = true;
            i += 1;
            let positive_exponent = match bytes.get(i) {
                Some(b'+') => {
                    i += 1;
                    true
                }
                Some(b'-') => {
                    i += 1;
                    false
                }
                _ => true,
            };
            let mut exponent = match bytes.get(i).copied() {
                None => {
                    self.at = i;
                    return Err(self.error(Code::EofWhileParsingValue));
                }
                Some(d @ b'0'..=b'9') => {
                    i += 1;
                    i32::from(d - b'0')
                }
                Some(_) => {
                    self.at = i + 1;
                    return Err(self.error(Code::InvalidNumber));
                }
            };
            while let Some(&b) = bytes.get(i) {
                if !b.is_ascii_digit() {
                    break;
                }
                i += 1;
                let d = i32::from(b - b'0');
                if exponent > (i32::MAX - d) / 10 {
                    // serde_json stops here: a nonzero number is out of
                    // range, the rest (a zero, or a vanishing negative
                    // exponent) is a zero of the number's sign.
                    if !zero && positive_exponent {
                        self.at = i;
                        return Err(self.error(Code::NumberOutOfRange));
                    }
                    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                        i += 1;
                    }
                    self.at = i;
                    return Ok(Number::Float(if positive { 0.0 } else { -0.0 }));
                }
                exponent = exponent * 10 + d;
            }
            sci_exp = if positive_exponent {
                exponent
            } else {
                -exponent
            };
        }
        self.at = i;
        if !float {
            return Ok(if positive {
                Number::PosInt(significand)
            } else if significand == 0 {
                Number::Float(-0.0)
            } else if significand <= 1 << 63 {
                Number::NegInt((significand as i64).wrapping_neg())
            } else {
                Number::Float(-(significand as f64))
            });
        }
        if zero {
            return Ok(Number::Float(if positive { 0.0 } else { -0.0 }));
        }
        // Clinger's exact fast path: `significand <= 2^53 - 1` and `10^|e|`
        // (`|e| <= 22`) are both exact in binary64, so a single IEEE-754
        // multiply or divide is bit-for-bit identically rounded.
        if exact_sig && significand <= MAX_EXACT_SIG {
            if let Some(exp10) = frac_exp.checked_add(sci_exp) {
                if (-22..=22).contains(&exp10) {
                    const POW10: [f64; 23] = [
                        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13,
                        1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
                    ];
                    let mut v = significand as f64;
                    if exp10 > 0 {
                        v *= POW10[exp10 as usize];
                    } else if exp10 < 0 {
                        v /= POW10[(-exp10) as usize];
                    }
                    return Ok(Number::Float(if positive { v } else { -v }));
                }
            }
        }
        // The text is JSON number syntax, which is ASCII and which the
        // decimal reader accepts.
        let text = match self.source {
            Some(src) => &src[start..i],
            None => std::str::from_utf8(&self.bytes[start..i]).unwrap_or_default(),
        };
        match exact_num::parse_f64(text) {
            Ok(value) if value.is_finite() => Ok(Number::Float(value)),
            _ => Err(self.error(Code::NumberOutOfRange)),
        }
    }

    /// A string after its opening quote: borrowed from the input when it has
    /// no escapes. Its UTF-8 is checked; escapes must pair their surrogates.
    #[inline]
    fn string(&mut self) -> Result<&str, Error> {
        let start = self.at;
        let end = scan_string_plain(self.bytes, start);
        let text = if self.bytes.get(end) == Some(&b'"') {
            self.at = end + 1;
            if let Some(src) = self.source {
                return Ok(&src[start..end]);
            }
            &self.bytes[start..end]
        } else {
            self.string_slow(start, end)?;
            &self.scratch
        };
        std::str::from_utf8(text).map_err(|err| {
            // serde_json counts back from the closing quote using the decoded length.
            let tail = text.len() - err.valid_up_to();
            self.error_at(self.at - tail, Code::InvalidUnicodeCodePoint)
        })
    }

    #[cold]
    fn string_slow(&mut self, mut start: usize, at: usize) -> Result<(), Error> {
        self.scratch.clear();
        self.at = at;
        loop {
            let end = self.at;
            match self.next() {
                None => return Err(self.error(Code::EofWhileParsingString)),
                Some(b'"') => {
                    self.scratch.extend_from_slice(&self.bytes[start..end]);
                    return Ok(());
                }
                Some(b'\\') => {
                    self.scratch.extend_from_slice(&self.bytes[start..end]);
                    self.escape()?;
                    start = self.at;
                    self.at = scan_string_plain(self.bytes, start);
                }
                Some(_) => return Err(self.error(Code::ControlCharacterWhileParsingString)),
            }
        }
    }

    fn escape(&mut self) -> Result<(), Error> {
        let byte = match self.next() {
            None => return Err(self.error(Code::EofWhileParsingString)),
            Some(b'"') => b'"',
            Some(b'\\') => b'\\',
            Some(b'/') => b'/',
            Some(b'b') => 0x08,
            Some(b'f') => 0x0c,
            Some(b'n') => b'\n',
            Some(b'r') => b'\r',
            Some(b't') => b'\t',
            Some(b'u') => return self.unicode_escape(),
            Some(_) => return Err(self.error(Code::InvalidEscape)),
        };
        self.scratch.push(byte);
        Ok(())
    }

    fn hex4(&mut self) -> Result<u16, Error> {
        let Some(four) = self.bytes.get(self.at..self.at + 4) else {
            self.at = self.bytes.len();
            return Err(self.error(Code::EofWhileParsingString));
        };
        self.at += 4;
        let a = HEX_LUT[four[0] as usize];
        let b = HEX_LUT[four[1] as usize];
        let c = HEX_LUT[four[2] as usize];
        let d = HEX_LUT[four[3] as usize];
        if (a | b | c | d) >= 16 {
            return Err(self.error(Code::InvalidEscape));
        }
        Ok((u16::from(a) << 12) | (u16::from(b) << 8) | (u16::from(c) << 4) | u16::from(d))
    }

    fn unicode_escape(&mut self) -> Result<(), Error> {
        let n = self.hex4()?;
        let code = match n {
            0xDC00..=0xDFFF => return Err(self.error(Code::LoneLeadingSurrogateInHexEscape)),
            0xD800..=0xDBFF => {
                for expected in *b"\\u" {
                    match self.peek() {
                        None => return Err(self.error(Code::EofWhileParsingString)),
                        Some(byte) => {
                            self.at += 1;
                            if byte != expected {
                                return Err(self.error(Code::UnexpectedEndOfHexEscape));
                            }
                        }
                    }
                }
                let low = self.hex4()?;
                if !(0xDC00..=0xDFFF).contains(&low) {
                    return Err(self.error(Code::LoneLeadingSurrogateInHexEscape));
                }
                0x1_0000 + ((u32::from(n - 0xD800) << 10) | u32::from(low - 0xDC00))
            }
            _ => u32::from(n),
        };
        // Every code here is a scalar value: surrogates were paired above.
        let c = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
        self.scratch
            .extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        Ok(())
    }
}

impl Items<'_, '_> {
    /// The next element, visited; `None` at the closing bracket.
    pub(crate) fn next<V: Visit>(&mut self, visit: V) -> Result<Option<V::Out>, Error> {
        if !self.separator()? {
            return Ok(None);
        }
        self.parser.value(visit).map(Some)
    }

    /// The next element's first byte, with the parser at it; `None` at the
    /// closing bracket. The caller visits it (`visit_at`) or, holding bytes
    /// a full decode accepted that it begins with, moves past them (`skip_to`).
    pub(crate) fn next_start(&mut self) -> Result<Option<usize>, Error> {
        Ok(self.separator()?.then_some(self.parser.at))
    }

    /// The input from `start` to its end.
    pub(crate) fn rest(&self, start: usize) -> &[u8] {
        &self.parser.bytes[start..]
    }

    /// The parser's place, just past what it last read.
    pub(crate) fn at(&self) -> usize {
        self.parser.at
    }

    /// Past an element the caller knows ends at `end`.
    pub(crate) fn skip_to(&mut self, end: usize) {
        self.parser.at = end;
    }

    /// Visit the element `next_start` found at `start`, from its first byte.
    pub(crate) fn visit_at<V: Visit>(&mut self, start: usize, visit: V) -> Result<V::Out, Error> {
        self.parser.at = start;
        self.parser.value(visit)
    }

    /// Remaining unparsed bytes in the input.
    #[inline(always)]
    pub(crate) fn bytes_remaining(&self) -> usize {
        self.parser.bytes.len().saturating_sub(self.parser.at)
    }

    /// Past the separator before the next element: false at the closing bracket.
    fn separator(&mut self) -> Result<bool, Error> {
        let parser = &mut *self.parser;
        let Some(peek) = parser.whitespace() else {
            return Err(parser.peek_error(Code::EofWhileParsingList));
        };
        if peek == b']' {
            return Ok(false);
        }
        if self.first {
            self.first = false;
        } else if peek == b',' {
            parser.at += 1;
            match parser.whitespace() {
                Some(b']') => return Err(parser.peek_error(Code::TrailingComma)),
                Some(_) => {}
                None => return Err(parser.peek_error(Code::EofWhileParsingValue)),
            }
        } else {
            return Err(parser.peek_error(Code::ExpectedListCommaOrEnd));
        }
        Ok(true)
    }
}

impl Members<'_, '_> {
    /// The next member's key; `None` at the closing brace.
    pub(crate) fn key(&mut self) -> Result<Option<&str>, Error> {
        let parser = &mut *self.parser;
        let Some(peek) = parser.whitespace() else {
            return Err(parser.peek_error(Code::EofWhileParsingObject));
        };
        if peek == b'}' {
            return Ok(None);
        }
        if self.first {
            self.first = false;
            if peek != b'"' {
                return Err(parser.peek_error(Code::KeyMustBeAString));
            }
        } else if peek == b',' {
            parser.at += 1;
            match parser.whitespace() {
                Some(b'"') => {}
                Some(b'}') => return Err(parser.peek_error(Code::TrailingComma)),
                Some(_) => return Err(parser.peek_error(Code::KeyMustBeAString)),
                None => return Err(parser.peek_error(Code::EofWhileParsingValue)),
            }
        } else {
            return Err(parser.peek_error(Code::ExpectedObjectCommaOrEnd));
        }
        parser.at += 1;
        parser.string().map(Some)
    }

    /// Fast path for compact JSON objects whose next member matches `expected`
    /// verbatim (`"key":` on the first member, `,"key":` thereafter). `expected`
    /// must contain no `"`, `\`, or control bytes `< 0x20`. Leaves the parser
    /// untouched on mismatch so `key()` / `value()` handles whitespace, escapes,
    /// out-of-order fields, closing `}`, and syntax errors identically.
    #[inline(always)]
    pub(crate) fn try_expected_key(&mut self, expected: &[u8]) -> bool {
        let bytes = self.parser.bytes;
        let at = self.parser.at;
        let klen = expected.len();
        let rem = bytes.len() - at;
        if self.first {
            if rem >= 3
                && klen <= rem - 3
                && bytes[at] == b'"'
                && bytes[at + 1 + klen] == b'"'
                && bytes[at + 2 + klen] == b':'
                && &bytes[at + 1..at + 1 + klen] == expected
            {
                self.first = false;
                self.parser.at = at + klen + 3;
                return true;
            }
        } else if rem >= 4
            && klen <= rem - 4
            && bytes[at] == b','
            && bytes[at + 1] == b'"'
            && bytes[at + 2 + klen] == b'"'
            && bytes[at + 3 + klen] == b':'
            && &bytes[at + 2..at + 2 + klen] == expected
        {
            self.parser.at = at + klen + 4;
            return true;
        }
        false
    }

    /// Visit the member's value after `try_expected_key` already consumed `:`.
    #[inline(always)]
    pub(crate) fn value_after_colon<V: Visit>(&mut self, visit: V) -> Result<V::Out, Error> {
        self.parser.value(visit)
    }

    /// The value of the key just read, visited.
    pub(crate) fn value<V: Visit>(&mut self, visit: V) -> Result<V::Out, Error> {
        let parser = &mut *self.parser;
        match parser.whitespace() {
            Some(b':') => parser.at += 1,
            Some(_) => return Err(parser.peek_error(Code::ExpectedColon)),
            None => return Err(parser.peek_error(Code::EofWhileParsingObject)),
        }
        parser.value(visit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_string_plain_matches_scalar_for_all_lengths_and_positions() {
        for len in 0..=48 {
            let plain = vec![b'a'; len];
            assert_eq!(scan_string_plain(&plain, 0), len, "plain len={len}");
            for pos in 0..len {
                for special in [b'"', b'\\', 0x00, 0x0a, 0x1f] {
                    let mut buf = vec![b'x'; len];
                    buf[pos] = special;
                    assert_eq!(
                        scan_string_plain(&buf, 0),
                        pos,
                        "len={len} pos={pos} special={special:#x}"
                    );
                }
                for ok in [0x20u8, 0x7f, 0x80, 0xff] {
                    let mut buf = vec![b'x'; len];
                    buf[pos] = ok;
                    assert_eq!(
                        scan_string_plain(&buf, 0),
                        len,
                        "len={len} pos={pos} ok={ok:#x}"
                    );
                }
            }
        }
    }

    #[test]
    fn clinger_float_fast_path_matches_exact_num_bit_for_bit() {
        for text in [
            "0.0",
            "-0.0",
            "0.0000000000000000000001",
            "-0.0000000000000000000001",
            "0.00000000000000000000001",
            "1e0",
            "1e22",
            "-1e22",
            "1e-22",
            "1e23",
            "1e-23",
            "0.1",
            "0.2",
            "0.3",
            "-122.4194",
            "37.7749",
            "12.34000000000000000000000",
            "9007199254740991.0",
            "-9007199254740991.0",
            "9007199254740991e-22",
            "9007199254740991e22",
            "9007199254740992.5",
            "1.7976931348623157e308",
            "5e-324",
            "0e999999999999999999",
            "-0e999999999999999999",
        ] {
            let Json::Number(Number::Float(actual)) = parse(text.as_bytes()).unwrap() else {
                panic!("expected float for {text}");
            };
            let expected = exact_num::parse_f64(text).unwrap();
            assert_eq!(actual.to_bits(), expected.to_bits(), "text={text}");
        }
    }
}
