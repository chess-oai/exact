//! The reader's extensions' calls into the host (LLP 1133.001 D5): what
//! `canvas_jni!` defines beside its own, over the same `HOST`, and the
//! session's clock and agent flag they read. An
//! extension's call itself comes the other way, as a request (kind 11,
//! `presenter/requests.rs`), and its reply as that request's answer.

/// The names the activity bound before a host ran (it binds as it is made):
/// boot reads them into `Launch` (`peek_bound`), and the first turn takes them
/// for `bind_extensions`'s other effects (`CanvasHost::requests`).
static PENDING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Keep `names` for boot and the host's next turn.
pub fn bind_later(names: String) {
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(names);
}

/// The names kept, without taking them, for boot's `Launch` roster.
pub(crate) fn peek_bound() -> Option<String> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The names kept, once.
pub(crate) fn take_bound() -> Option<String> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Whether this process runs under the agent.
pub fn agent() -> bool {
    exact_runner::agent::carried()
}

/// Retire idle HTTP keep-alive pools and close live WebSockets after Android
/// replaces or loses the default network.
pub fn reset_http_pool() {
    ibex2::transport::retire_idle_http_pools();
    ibex2::transport::close_live_websockets();
}

/// The frame and input clock, ms, without waiting for the owner's thread
/// (LLP 1133.009 D10 item 2). A capture lease shares the display's live time.
pub fn now() -> f64 {
    crate::canvas::clock::now()
}

/// Whether extension `name` runs told it is under the agent: under the
/// agent, unless the drive binds it as in production (`--bind`).
pub fn under_agent(name: &str) -> bool {
    let bound = std::env::var("EXACT_AGENT_BIND").unwrap_or_default();
    agent() && !bound.split(',').any(|b| b == name)
}

/// The answers of the app's handlers a package called (`Native.invoke`,
/// LLP 1133.016 D15 item 1), by the call's number, until `Native.invoked`
/// reads each.
static INVOKED: std::sync::Mutex<std::collections::BTreeMap<i32, String>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());
static INVOKES: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// A number for a package's call of a handler, and where its answer goes.
pub(crate) fn invoking() -> (i32, Box<dyn FnOnce(String) + Send>) {
    let id = INVOKES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let answer = Box::new(move |text: String| {
        INVOKED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, text);
    });
    (id, answer)
}

/// Call `id`'s answer, once it came.
pub fn invoked(id: i32) -> Option<String> {
    INVOKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id)
}

/// A package's sample for a canvas input (`Native.sensorInput`, LLP 1133.013
/// D6): whether none waited before it.
pub fn sensor_input(
    surface: &str,
    sensor: &str,
    values: &[f64],
    dropped: i32,
    at: f64,
    ended: bool,
) -> bool {
    crate::surfaces::sensors::write(surface, sensor, values, dropped.max(0) as u32, at, ended)
}

/// Whether the page places a canvas of surface `name` (`Native.surfaceHas`).
pub fn surface_has(name: &str) -> bool {
    crate::surfaces::sensors::has(name)
}

/// `Native.changed` and `Native.bindExtensions`, expanded inside
/// `canvas_jni!`'s module, whose `with` and `string` they use.
#[macro_export]
#[doc(hidden)]
macro_rules! canvas_jni_extensions {
    () => {
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_moduleSizes(
            env: *mut JNIEnv,
            _class: jclass,
            reports: jstring,
        ) {
            let reports = string(env, reports);
            with(|h| h.module_sizes(&reports));
        }

        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_moduleAfter(
            _env: *mut JNIEnv,
            _class: jclass,
            timer: jint,
            due: jdouble,
        ) {
            with(|h| h.module_after(timer, due));
        }

        /// A topic an extension announced: its readers are asked again.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_changed(
            env: *mut JNIEnv,
            _class: jclass,
            topic: jstring,
        ) {
            let topic = string(env, topic);
            with(|h| h.extension_changed(&topic));
        }

        /// A person's act on an extension's own platform UI (a
        /// notification's tap or action, `Activations.kt`): its event raised
        /// with a person's origin (LLP 1133.004 D6).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_activate(
            env: *mut JNIEnv,
            _class: jclass,
            extension: jstring,
            event: jstring,
            args: jstring,
            action: jstring,
        ) {
            let extension = string(env, extension);
            let event = string(env, event);
            let args = string(env, args);
            let action = (!action.is_null()).then(|| string(env, action));
            with(|h| h.extension_activated(&extension, &event, &args, action.as_deref()));
        }

        /// A person's press of a control (`Controls.kt`): `{"call": id}` or
        /// `{"error"}`.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_press(
            env: *mut JNIEnv,
            _class: jclass,
            kind: jstring,
            digest: jstring,
            foreground: jboolean,
            cold: jboolean,
            hidden: jboolean,
        ) -> jstring {
            let kind = string(env, kind);
            let digest = string(env, digest);
            let (foreground, cold, hidden) = (foreground != 0, cold != 0, hidden != 0);
            let reply = with(|h| h.press_control(&kind, &digest, foreground, cold, hidden))
                .unwrap_or_else(|| r#"{"error":"no session"}"#.into());
            $crate::canvas::field::java(env, &reply)
        }

        /// A control's press ends before its own end (`Controls.kt`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_cancelPress(
            _env: *mut JNIEnv,
            _class: jclass,
            id: jlong,
        ) {
            with(|h| h.cancel_press(id as u64));
        }

        /// Whether a control's press still runs (`ExtensionContext.pressLive`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_pressLive(
            _env: *mut JNIEnv,
            _class: jclass,
            id: jlong,
        ) -> jboolean {
            with(|h| h.press_live(id as u64)).unwrap_or(false) as jboolean
        }

        /// A line for the session's journal (`Exact.journal`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_journal(
            env: *mut JNIEnv,
            _class: jclass,
            line: jstring,
        ) {
            let line = string(env, line);
            with(|h| h.journal(line));
        }

        /// The session's clock, ms (`ExtensionContext.now`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_now(
            _env: *mut JNIEnv,
            _class: jclass,
        ) -> jdouble {
            $crate::canvas::jni::jni_extensions::now()
        }

        /// The place an `app:/` path names (`ExtensionContext.file`, LLP
        /// 1133.009 D10 item 4), or null (`picker::place`): reached through
        /// no symbolic link, and absent where nothing is there yet.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_appFile(
            env: *mut JNIEnv,
            _class: jclass,
            path: jstring,
        ) -> jstring {
            let path = $crate::canvas::field::text(env, path);
            match $crate::picker::place(&path) {
                Some(file) => $crate::canvas::field::java(env, &file.to_string_lossy()),
                None => std::ptr::null_mut(),
            }
        }

        /// The regular file an `app:/data|cache|tmp/…` path names, opened for
        /// reading through no symbolic link (`picker::open_known`): its
        /// descriptor, which the reader adopts (`Native.openApp`), or -1.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_appDescriptor(
            env: *mut JNIEnv,
            _class: jclass,
            path: jstring,
        ) -> jint {
            use std::os::fd::IntoRawFd;
            let path = $crate::canvas::field::text(env, path);
            match $crate::picker::open_known(&path) {
                Some(file) => file.into_raw_fd(),
                None => -1,
            }
        }

        /// The reader's file `source` renamed to the `app:/` path `path`,
        /// reached through no symbolic link (`picker::publish`): whether it
        /// was.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_publishApp(
            env: *mut JNIEnv,
            _class: jclass,
            path: jstring,
            source: jstring,
        ) -> jboolean {
            let path = $crate::canvas::field::text(env, path);
            let source = $crate::canvas::field::text(env, source);
            flag($crate::picker::publish(
                &path,
                std::path::Path::new(&source),
            ))
        }

        /// Open an `app:/` directory descriptor relative to its app root
        /// (`picker::open_dir`), returning `fd + 1` on success or `0` on
        /// refusal so an unshadowed Robolectric default (`0`) never adopts fd 0.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_appDirDescriptor(
            env: *mut JNIEnv,
            _class: jclass,
            path: jstring,
            create: jboolean,
            replace: jboolean,
        ) -> jint {
            use std::os::fd::IntoRawFd;
            let path = $crate::canvas::field::text(env, path);
            match $crate::picker::open_dir(&path, create == JNI_TRUE, replace == JNI_TRUE) {
                Some(file) => file.into_raw_fd() + 1,
                None => 0,
            }
        }

        /// Open an `app:/` regular file for writing relative to its app root
        /// (`picker::open_write`), returning `fd + 1` on success or `0`.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_appWriteDescriptor(
            env: *mut JNIEnv,
            _class: jclass,
            path: jstring,
            mode: jint,
        ) -> jint {
            use std::os::fd::IntoRawFd;
            let path = $crate::canvas::field::text(env, path);
            match $crate::picker::open_write(&path, mode) {
                Some(file) => file.into_raw_fd() + 1,
                None => 0,
            }
        }

        /// Open a regular file named `name` inside the open directory
        /// descriptor `dir_fd` (`picker::open_at`), returning `fd + 1` or `0`.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_openAt(
            env: *mut JNIEnv,
            _class: jclass,
            dir_fd: jint,
            name: jstring,
            mode: jint,
        ) -> jint {
            use std::os::fd::IntoRawFd;
            let name = $crate::canvas::field::text(env, name);
            match $crate::picker::open_at(dir_fd, &name, mode) {
                Some(file) => file.into_raw_fd() + 1,
                None => 0,
            }
        }

        /// Rename `from` to `to` within the open directory descriptor `dir_fd`
        /// (`picker::rename_at`), refusing a symlink or directory at `to`.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_renameAt(
            env: *mut JNIEnv,
            _class: jclass,
            dir_fd: jint,
            from: jstring,
            to: jstring,
        ) -> jboolean {
            let from = $crate::canvas::field::text(env, from);
            let to = $crate::canvas::field::text(env, to);
            flag($crate::picker::rename_at(dir_fd, &from, &to))
        }

        /// Remove a non-directory entry `name` inside `dir_fd` (`picker::unlink_at`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_unlinkAt(
            env: *mut JNIEnv,
            _class: jclass,
            dir_fd: jint,
            name: jstring,
        ) -> jboolean {
            let name = $crate::canvas::field::text(env, name);
            flag($crate::picker::unlink_at(dir_fd, &name))
        }

        /// Remove a file, symbolic link, or directory tree beneath an `app:/`
        /// root without following symbolic links (`picker::remove_tree`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_removeAppTree(
            env: *mut JNIEnv,
            _class: jclass,
            path: jstring,
        ) -> jboolean {
            let path = $crate::canvas::field::text(env, path);
            flag($crate::picker::remove_tree(&path))
        }

        /// The app's directory `index` names (0 `data`, 1 `cache`, 2
        /// `tmp`), for `ExtensionContext.data`, `cache` and `temporary`.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_appRoot(
            env: *mut JNIEnv,
            _class: jclass,
            index: jint,
        ) -> jstring {
            match $crate::picker::roots().get(index as usize) {
                Some(root) => $crate::canvas::field::java(env, &root.to_string_lossy()),
                None => std::ptr::null_mut(),
            }
        }

        /// Whether extension `name` is told it runs under the agent.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_underAgent(
            env: *mut JNIEnv,
            _class: jclass,
            name: jstring,
        ) -> jboolean {
            flag($crate::canvas::jni::jni_extensions::under_agent(&string(
                env, name,
            )))
        }

        /// Whether the session's storage is a drive's
        /// (`ExtensionContext.scratch`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_scratchStorage(
            _env: *mut JNIEnv,
            _class: jclass,
        ) -> jboolean {
            flag($crate::picker::scripted())
        }

        /// How a presence check the reader made ended (`Presence.kt`, LLP
        /// 1133.010 D13): on the store's completion path, never journaled.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_presence(
            env: *mut JNIEnv,
            _class: jclass,
            answer: jstring,
        ) {
            let answer = $crate::canvas::field::text(env, answer);
            with(|h| h.presence_reply(&answer));
        }

        /// The reader's live activity report (`Activities.kt`,
        /// LLP 1126 D13): JSON, on the host's thread.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_activities(
            env: *mut JNIEnv,
            _class: jclass,
            report: jstring,
        ) {
            let report = $crate::canvas::field::text(env, report);
            with(|h| h.activities(&report));
        }

        /// What the activity asked for the orientation lock (`Orientation.kt`,
        /// LLP 1133.029 D6): JSON, a conflict, and a line to journal or null.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_orientationApplied(
            env: *mut JNIEnv,
            _class: jclass,
            applied: jstring,
            conflict: jboolean,
            line: jstring,
        ) {
            let applied = $crate::canvas::field::text(env, applied);
            let line = (!line.is_null()).then(|| $crate::canvas::field::text(env, line));
            with(|h| h.orientation_applied(&applied, conflict == JNI_TRUE, line.as_deref()));
        }

        /// Whether a native extension currently holds warm OTA replacement
        /// (`ExtensionContext.holdReplacement`, LLP 1030.003 D5).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_holdReplacement(
            env: *mut JNIEnv,
            _class: jclass,
            key: jstring,
            held: jboolean,
        ) {
            let key = $crate::canvas::field::text(env, key);
            with(|h| h.hold_replacement(&key, held == JNI_TRUE));
        }

        /// Activity visibility and process execution eligibility (LLP 1133.033 D2).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_hidden(
            _env: *mut JNIEnv,
            _class: jclass,
            hidden: jboolean,
            eligible: jboolean,
        ) {
            with(|h| h.page_hidden(hidden == JNI_TRUE, eligible == JNI_TRUE));
        }

        /// Retire idle HTTP keep-alive pools after Android replaces the default network.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_resetHttpPool(
            _env: *mut JNIEnv,
            _class: jclass,
        ) {
            $crate::canvas::jni::jni_extensions::reset_http_pool();
        }

        /// The reader drew a frame of the running generation, on the exact
        /// thread: whether to say so again after the next (LLP 1030.006 D5).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_drew(
            _env: *mut JNIEnv,
            _class: jclass,
        ) -> jboolean {
            flag(with(|h| h.drew()).unwrap_or(true))
        }

        /// Whether the host's data module is active (`CanvasHost::data_active`):
        /// 1, 0 while its image loads, -1 when it failed to or no host runs.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_dataActive(
            _env: *mut JNIEnv,
            _class: jclass,
            unshown: jboolean,
        ) -> jint {
            with(|h| h.data_active(unshown == JNI_TRUE)).unwrap_or(-1)
        }

        /// Waits up to `ms` for the store's writes, which the store's own
        /// thread makes (`host/store_writer.rs`): whether every commit handed
        /// over was written. The activity going to the background. Any thread.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_storeDrain(
            _env: *mut JNIEnv,
            _class: jclass,
            ms: jint,
        ) -> jboolean {
            flag($crate::host::drain_store_writes(
                std::time::Duration::from_millis(ms.max(0) as u64),
            ))
        }

        /// Whether the page places a canvas of surface `name`. Any thread.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_surfaceHas(
            env: *mut JNIEnv,
            _class: jclass,
            name: jstring,
        ) -> jboolean {
            flag($crate::canvas::jni::jni_extensions::surface_has(&string(
                env, name,
            )))
        }

        /// A package's sample for surface `surface`'s canvas input, or its
        /// end: x, y, z and w of `values`. Any thread; whether none waited.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_sensorInput(
            env: *mut JNIEnv,
            _class: jclass,
            surface: jstring,
            sensor: jstring,
            values: $crate::canvas::jni_sys::jdoubleArray,
            dropped: jint,
            at: jdouble,
            ended: jboolean,
        ) -> jboolean {
            let mut v = [0f64; 4];
            let n = ((**env).GetArrayLength.expect("jni"))(env, values).clamp(0, 4);
            ((**env).GetDoubleArrayRegion.expect("jni"))(env, values, 0, n, v.as_mut_ptr());
            flag($crate::canvas::jni::jni_extensions::sensor_input(
                &string(env, surface),
                &string(env, sensor),
                &v[..n as usize],
                dropped,
                at,
                ended == JNI_TRUE,
            ))
        }

        /// A package's picture for request `id` (`Exact.picture`, LLP
        /// 1133.019 D11 item 1): `bitmap`, or `error` when it is null.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_picture(
            env: *mut JNIEnv,
            _class: jclass,
            id: jint,
            bitmap: jobject,
            natural_width: jint,
            natural_height: jint,
            error: jstring,
        ) {
            let natural = (natural_width > 0 && natural_height > 0)
                .then_some((natural_width as u32, natural_height as u32));
            let answer = if bitmap.is_null() {
                Err($crate::canvas::field::text(env, error))
            } else {
                $crate::canvas::jni::jni_picture::pixels(env, bitmap)
                    .map(|pixels| $crate::image::PackagePicture { pixels, natural })
                    .ok_or_else(|| "EncodingError".to_owned())
            };
            with(|h| h.picture_answer(id as u32, answer));
        }

        /// Picture `source` changed (asked again) or was revoked
        /// (`ExtensionContext.changedPicture`, `revokePicture`).
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_pictureChanged(
            env: *mut JNIEnv,
            _class: jclass,
            source: jstring,
            revoked: jboolean,
        ) {
            let source = string(env, source);
            with(|h| h.picture_changed(&source, revoked == JNI_TRUE));
        }

        /// The extensions the APK carries, one a line, read at boot and bound at the host's next turn.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_bindExtensions(
            env: *mut JNIEnv,
            _class: jclass,
            names: jstring,
        ) {
            $crate::canvas::jni::jni_extensions::bind_later(string(env, names));
        }

        /// A package's call of the app's handler (`ExtensionContext.invoke`),
        /// `{"extension", "handle", "handler", "args"}`: its number, whose
        /// answer `invoked` reads; -1 with no session.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_invoke(
            env: *mut JNIEnv,
            _class: jclass,
            body: jstring,
        ) -> jint {
            let body = string(env, body);
            with(|h| h.module_invoke(&body)).unwrap_or(-1)
        }

        /// Call `id`'s answer as JSON, or null while it has none.
        #[no_mangle]
        pub unsafe extern "system" fn Java_dev_exact_canvas_Native_invoked(
            env: *mut JNIEnv,
            _class: jclass,
            id: jint,
        ) -> jstring {
            match $crate::canvas::jni::jni_extensions::invoked(id) {
                Some(answer) => $crate::canvas::field::java(env, &answer),
                None => std::ptr::null_mut(),
            }
        }
    };
}
