//! A declared WOFF2 face's bytes decoded for Core Text, whose documented
//! formats are TrueType and OpenType (LLP 1019 D5): the font it compresses,
//! by the decoder every native host uses.
#![allow(unsafe_code)]

use std::ffi::c_void;

/// Receives the decoder's answer, which lives only for the call.
pub type AnswerFn = extern "C" fn(ctx: *mut c_void, bytes: *const u8, len: usize);

/// Decode `len` bytes at `bytes` and hand `answer` the font, returning 1,
/// or, when the bytes are not a WOFF2 font this decodes, why, as UTF-8,
/// returning 0. A null `bytes` or `answer` returns 0 and calls nothing.
///
/// # Safety
/// `bytes` holds `len` readable bytes.
pub unsafe fn sfnt(bytes: *const u8, len: usize, ctx: *mut c_void, answer: Option<AnswerFn>) -> u8 {
    let Some(answer) = answer else { return 0 };
    if bytes.is_null() || len > isize::MAX as usize {
        return 0;
    }
    // SAFETY: the caller supplies `len` readable bytes.
    let woff2 = unsafe { std::slice::from_raw_parts(bytes, len) };
    let (decoded, reply) = match exact_woff2::decode(woff2) {
        Ok(font) => (1, font),
        Err(e) => (0, e.to_string().into_bytes()),
    };
    answer(ctx, reply.as_ptr(), reply.len());
    decoded
}

/// `exact_font_sfnt` (`include/exact.h`).
#[macro_export]
macro_rules! woff2_exports {
    () => {
        /// A WOFF2 face's font, decoded (LLP 1019 D5).
        /// # Safety
        /// As [`$crate::woff2::sfnt`].
        #[no_mangle]
        pub unsafe extern "C" fn exact_font_sfnt(
            bytes: *const u8,
            len: usize,
            ctx: *mut ::std::ffi::c_void,
            answer: Option<$crate::woff2::AnswerFn>,
        ) -> u8 {
            // SAFETY: the caller keeps `sfnt`'s contract.
            unsafe { $crate::woff2::sfnt(bytes, len, ctx, answer) }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const WOFF2: &[u8] = include_bytes!("../../woff2/fixtures/DejaVuSans-Hi.woff2");

    extern "C" fn keep(ctx: *mut c_void, bytes: *const u8, len: usize) {
        // SAFETY: `ctx` is the test's `Vec`; `bytes` holds `len` bytes.
        let kept = unsafe { &mut *ctx.cast::<Vec<u8>>() };
        kept.extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, len) });
    }

    fn call(bytes: &[u8]) -> (u8, Vec<u8>) {
        let mut kept = Vec::new();
        let ctx = (&raw mut kept).cast();
        let decoded = unsafe { sfnt(bytes.as_ptr(), bytes.len(), ctx, Some(keep)) };
        (decoded, kept)
    }

    #[test]
    fn a_woff2_face_is_answered_decoded_or_with_why() {
        assert_eq!(call(WOFF2), (1, exact_woff2::decode(WOFF2).unwrap()));
        let mut collection = WOFF2.to_vec();
        collection[4..8].copy_from_slice(b"ttcf");
        let (decoded, why) = call(&collection);
        assert_eq!(decoded, 0);
        assert_eq!(
            String::from_utf8(why).unwrap(),
            "it is a font collection, and a face is one font"
        );
        let mut kept = Vec::<u8>::new();
        let ctx = (&raw mut kept).cast();
        assert_eq!(unsafe { sfnt(std::ptr::null(), 0, ctx, Some(keep)) }, 0);
        assert_eq!(unsafe { sfnt(WOFF2.as_ptr(), WOFF2.len(), ctx, None) }, 0);
        assert!(kept.is_empty(), "a refused call answers nothing");
    }
}
