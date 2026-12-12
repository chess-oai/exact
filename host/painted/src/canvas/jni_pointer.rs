//! Whether a mouse or touchpad is connected (LLP 1069.000 D1), where it or
//! a pen hovers, and the icon shown there (LLP 1055.000 D17): the JNI
//! methods, expanded by `canvas_jni_pad!` inside `canvas_jni!`'s module,
//! where `with` reaches the thread's host, so `canvas/jni.rs` (at its line
//! cap) does not grow.
#[doc(hidden)]
#[macro_export]
macro_rules! canvas_jni_pointer {
    () => {
        /// Before `start`, from any thread: kept for the host that boots
        /// next. On the host's thread: told to it now (`CanvasHost::set_fine_pointer`
        /// discards an undelivered primed first frame if a reader committed).
        /// Whether a reader of `exactViewport()` committed.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_finePointer(
            _: *mut JNIEnv,
            _: jclass,
            bits: jint,
        ) -> jboolean {
            let extra = bits as u8;
            $crate::canvas::set_fine_pointer(extra);
            let committed = with(|h| h.set_fine_pointer(extra)).unwrap_or(false);
            flag(committed)
        }

        /// A mouse or touchpad with no button down, or a pen above the
        /// screen, over the view at the window's pixels, or gone from it
        /// (`left`) (`CanvasHost::hover`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_hover(
            _: *mut JNIEnv,
            _: jclass,
            x: jfloat,
            y: jfloat,
            pen: jboolean,
            left: jboolean,
            at: jlong,
        ) {
            with(|h| h.hover(x, y, pen != JNI_FALSE, left != JNI_FALSE, at));
        }

        /// A mouse or pen hovering the window of surface `serial`, in pixels
        /// from its top left, or leaving it (`left`) (`CanvasHost::surface_hover`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_surfaceHover(
            _: *mut JNIEnv,
            _: jclass,
            serial: jint,
            x: jfloat,
            y: jfloat,
            pen: jboolean,
            left: jboolean,
            at: jlong,
        ) {
            with(|h| h.surface_hover(serial as u32, x, y, pen != JNI_FALSE, left != JNI_FALSE, at));
        }

        /// A mouse or pen hovering bar `which`, in pixels from its top left, or
        /// leaving it (`left`) (`CanvasHost::bar_hover`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_barHover(
            _: *mut JNIEnv,
            _: jclass,
            which: jint,
            x: jfloat,
            y: jfloat,
            pen: jboolean,
            left: jboolean,
            at: jlong,
        ) {
            with(|h| h.bar_hover(which, x, y, pen != JNI_FALSE, left != JNI_FALSE, at));
        }

        /// The `PointerIcon` type for the view to show under the mouse or
        /// pen, after a turn: -1 for its own, `ICON_UNCHANGED` while it
        /// shows what it was last given (`CanvasHost::pointer_icon`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_pointerIcon(
            _: *mut JNIEnv,
            _: jclass,
        ) -> jint {
            with(|h| h.pointer_icon()).unwrap_or($crate::canvas::ICON_UNCHANGED)
        }
    };
}
