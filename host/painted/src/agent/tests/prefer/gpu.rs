//! `prefer` rolled back past what it did to GPU surfaces: modules opened, tiers told and
//! canvases bound (#2794).
#![allow(unsafe_code)]
use super::*;

struct PlatformModule {
    path: std::path::PathBuf,
    name: String,
    #[cfg(target_os = "android")]
    _dir: Option<crate::TestDir>,
    #[cfg(target_os = "android")]
    _restore_env: Option<Option<std::ffi::OsString>>,
    #[cfg(target_os = "android")]
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for PlatformModule {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        #[cfg(target_os = "android")]
        if let Some(prev) = self._restore_env.take() {
            match prev {
                Some(v) => std::env::set_var("EXACT_NATIVE_LIBS", v),
                None => std::env::remove_var("EXACT_NATIVE_LIBS"),
            }
        }
    }
}

impl PlatformModule {
    fn at_loader_dir(tag: &str, ext: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Relaxed);
        let name = format!("exact-prefer-{tag}-{}-{id}.{ext}", std::process::id());
        #[cfg(not(target_os = "android"))]
        let path = std::env::current_exe().unwrap().with_file_name(&name);
        #[cfg(target_os = "android")]
        let (path, _dir, _restore_env, _lock) = {
            static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = std::env::var_os("EXACT_NATIVE_LIBS") {
                (
                    std::path::PathBuf::from(existing).join(&name),
                    None,
                    None,
                    lock,
                )
            } else {
                let dir = crate::TestDir::new(&format!("exact-prefer-libs-{tag}-{id}"));
                let prev = std::env::var_os("EXACT_NATIVE_LIBS");
                std::env::set_var("EXACT_NATIVE_LIBS", dir.path());
                let path = dir.join(&name);
                (path, Some(dir), Some(prev), lock)
            }
        };
        Self {
            path,
            name,
            #[cfg(target_os = "android")]
            _dir,
            #[cfg(target_os = "android")]
            _restore_env,
            #[cfg(target_os = "android")]
            _lock,
        }
    }

    fn bytes(tag: &str, contents: &[u8]) -> Self {
        let m = Self::at_loader_dir(tag, "bin");
        std::fs::write(&m.path, contents).unwrap();
        m
    }

    fn compat(&self, sha256: &str) -> String {
        serde_json::json!({
            "id": "cohort-prefer-gpu",
            "inputs": { "app": "test.prefer.gpu" },
            "embedded": {
                "gpu": {
                    "name": self.name,
                    "app": "test.prefer.gpu",
                    "cohort": "cohort-prefer-gpu",
                    "sha256": sha256,
                    "trust": "production"
                }
            }
        })
        .to_string()
    }

    /// Each binding the probe was given, a line each, from the image the host opened.
    #[cfg(not(target_os = "android"))]
    fn history(&self) -> impl Fn() -> String {
        // SAFETY: the probe `compile` built; opening it again maps the image the host opened.
        let probe = unsafe { libloading::Library::new(&self.path) }.unwrap();
        move || {
            // SAFETY: `test_history` returns the probe's NUL-terminated history buffer.
            let read = unsafe {
                probe.get::<unsafe extern "C" fn() -> *const std::ffi::c_char>(b"test_history")
            };
            let text = unsafe { std::ffi::CStr::from_ptr(read.unwrap()()) };
            text.to_string_lossy().into_owned()
        }
    }

    #[cfg(not(target_os = "android"))]
    fn compile(
        tag: &str,
        recover_ok: bool,
        tier: u32,
        reject_substr: Option<&str>,
    ) -> (Self, String) {
        let m = Self::at_loader_dir(tag, std::env::consts::DLL_EXTENSION);
        let dir = crate::TestDir::new(&format!("exact-prefer-c-{tag}"));
        let src = dir.join("probe.c");
        let recover_body = if recover_ok {
            r#"output = "{\"status\":\"no device\"}"; return (uint32_t)strlen(output);"#
        } else {
            "return 0;"
        };
        let reject = reject_substr.map_or_else(String::new, |needle| {
            format!(
                r#"if (strstr(bound, "{needle}")) {{ err = "bind rejected {needle}"; return 1; }}"#
            )
        });
        std::fs::write(
            &src,
            format!(
                r#"#include <stdint.h>
#include <stdbool.h>
#include <string.h>
static const char *output = "[]";
static const char *err = 0;
static char bound[1024];
static char history[8192];
static size_t history_len;
static uint32_t bind_calls;
void gpu_load_headless(void) {{}}
uint32_t gpu_recover(void) {{ {recover_body} }}
void gpu_reduced_motion(bool on) {{ (void)on; }}
uint32_t gpu_tier(uint32_t code) {{ (void)code; return {tier}; }}
uint32_t gpu_child_view(void) {{ return 0; }}
uint32_t gpu_children_count(void) {{ return 0; }}
uint32_t gpu_children_mode(void) {{ return 3; }}
uint32_t gpu_placement(void) {{ return 0; }}
void gpu_unload(void) {{}}
uint32_t gpu_create_painted(void) {{ return 1; }}
bool gpu_storage(void) {{ return true; }}
uint32_t gpu_bind_at(uint32_t id, const unsigned char *text, size_t len, double at) {{
  (void)id; (void)at; bind_calls++;
  if (len >= sizeof(bound)) return 1;
  memcpy(bound, text, len); bound[len] = 0;
  if (history_len + len + 2 <= sizeof(history)) {{
    memcpy(history + history_len, text, len); history_len += len;
    history[history_len++] = '\n'; history[history_len] = 0;
  }}
  {reject}
  return 0;
}}
uint32_t gpu_agent(void) {{ return UINT32_MAX; }}
uint32_t gpu_input(void) {{ return 0; }}
uint32_t gpu_frame_dirty(void) {{ return 0; }}
uint32_t gpu_frame_pending(void) {{ return 0; }}
uint32_t gpu_wants_input(void) {{ return 0; }}
uint32_t gpu_presentation_flags(void) {{ return 0; }}
uint32_t gpu_published(void) {{ return UINT32_MAX; }}
bool gpu_performance_reporting(void) {{ return true; }}
uint32_t gpu_performance(void) {{ return UINT32_MAX; }}
uint32_t gpu_assets(void) {{ return 0; }}
bool gpu_asset(void) {{ return true; }}
uint32_t gpu_messages(void) {{ return UINT32_MAX; }}
uint32_t gpu_carry(void) {{ return UINT32_MAX; }}
uint32_t gpu_restore(void) {{ return 1; }}
void gpu_destroy(uint32_t id) {{ (void)id; }}
uint32_t gpu_error(void) {{ if (!err) return 0; output = err; err = 0; return (uint32_t)strlen(output); }}
uint32_t gpu_shader_names(void) {{ output = "[]"; return 2; }}
const unsigned char *gpu_out_ptr(void) {{ return (const unsigned char *)output; }}
uint32_t test_bind_calls(void) {{ return bind_calls; }}
const char *test_bound(void) {{ return bound; }}
const char *test_history(void) {{ return history; }}
"#
            ),
        )
        .unwrap();
        crate::surfaces::compile_fixture(&src, &m.path);
        let digest = crate::surfaces::module_digest(&m.path);
        let compat = m.compat(&digest);
        (m, compat)
    }
}

/// A GPU refusal during surface synchronization after `apply` rolls back every
/// prefer fact and restores `attempted` so a repeated `prefer` still refuses;
/// a canvas mounted on an earlier step before a later `apply` refusal is
/// retired without raising a spurious GPU refusal.
#[test]
fn a_gpu_refusal_during_surface_sync_rolls_back_prefer() {
    let source = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    n = n + 1
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      text `${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
      if v.pointer == "coarse"
        canvas surface=world() width=40 height=40
"#;
    let bytes = compile_with_forma("exact-painted-prefer-gpu-sync", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let _module = PlatformModule::bytes("digest", b"stub-gpu-module");
    assert!(p
        .set_delivery_from_compat(&_module.compat("wrong-digest"))
        .is_none());
    let before = snapshot(&mut p);

    for attempt in 0..2 {
        let reply: serde_json::Value = serde_json::from_str(&handle(
            &mut p,
            r#"{"op":"prefer","media":{"pointer":"coarse"}}"#,
        ))
        .unwrap();
        assert!(
            reply["error"]
                .as_str()
                .is_some_and(|e| e.contains("digest mismatch")),
            "attempt {attempt}: expected gpu digest error: {reply}"
        );
        assert_eq!(reply["refused"]["subsystem"], "gpu");
        assert_eq!(snapshot(&mut p), before, "attempt {attempt} leaked state");
    }

    // Step 1 mounts the canvas, step 3 refuses `online: false` and rolls back;
    // the dead canvas update must not overwrite the page error with a GPU error.
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false}}"#,
    ))
    .unwrap();
    assert!(
        reply["error"]
            .as_str()
            .is_some_and(|e| !e.contains("digest mismatch")),
        "expected page refusal, not GPU refusal: {reply}"
    );
    assert_eq!(snapshot(&mut p), before);
}

/// With two presenters in one process, a refused `prefer gpu-tier` on the second
/// must restore the process-wide `AGENT_TIER` saved before it rather than
/// overwriting it with the second presenter's own `page.gpu_tier`.
#[test]
fn a_refused_gpu_tier_prefer_preserves_agent_tier_for_other_presenters() {
    let _tier = lock_tier();
    let source = r#"shape ViewportFacts
  gpuTier: string
shape PageFacts
  onLine: bool
component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    n = n + 1
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      text `${v.gpuTier}` testId="vp"
      text `${g.onLine}` testId="pg"
"#;
    let bytes = compile_with_forma("exact-painted-prefer-agent-tier", FORMA_BASE, source);
    let mut p1 = boot(&bytes);
    let mut p2 = boot(&bytes);
    let ok = handle(&mut p1, r#"{"op":"prefer","page":{"gpu-tier":"mid"}}"#);
    assert!(!ok.contains("\"error\""), "{ok}");
    assert_eq!(crate::surfaces::tier::AGENT_TIER.load(Relaxed), 1);
    assert_eq!(p2.host().runner().page().gpu_tier, 0);

    let refused: serde_json::Value = serde_json::from_str(&handle(
        &mut p2,
        r#"{"op":"prefer","page":{"gpu-tier":"low","online":false}}"#,
    ))
    .unwrap();
    assert!(refused.get("error").is_some(), "{refused}");
    assert_eq!(p2.host().runner().page().gpu_tier, 0);
    assert_eq!(
        crate::surfaces::tier::AGENT_TIER.load(Relaxed),
        1,
        "p2 rollback must restore AGENT_TIER to mid (1), not overwrite it with p2's high (0)"
    );
}

/// A first canvas mounted during `prefer` whose newly opened GPU module reports
/// a tier the app refuses (`gpuTier: enum<"high">`) must roll back inside the
/// `prefer` transaction, unloading the module so subsequent commands stay clean
/// and repeating `prefer` still refuses.
#[cfg(not(target_os = "android"))]
#[test]
fn first_canvas_gpu_tier_refusal_rolls_back_and_unloads_module() {
    let source = r#"shape ViewportFacts
  pointer: string
  gpuTier: enum<"high">
shape PageFacts
  onLine: bool
component App
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  view
    column
      text `${v.pointer} ${v.gpuTier}` testId="vp"
      text `${g.onLine}` testId="pg"
      if v.pointer == "coarse"
        canvas surface=world() width=40 height=40
"#;
    let bytes =
        compile_unbaked_with_forma("exact-painted-prefer-gpu-tier-refuse", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let (_module, compat) = PlatformModule::compile("tier-low", true, 2, None);
    assert!(p.set_delivery_from_compat(&compat).is_none());
    let before = snapshot(&mut p);

    for attempt in 0..2 {
        let reply: serde_json::Value = serde_json::from_str(&handle(
            &mut p,
            r#"{"op":"prefer","media":{"pointer":"coarse"}}"#,
        ))
        .unwrap();
        assert_eq!(
            reply["refused"]["subsystem"], "gpu",
            "attempt {attempt}: expected gpu refusal: {reply}"
        );
        assert_eq!(snapshot(&mut p), before, "attempt {attempt} leaked state");
    }
}

/// A module that fails headless recovery validation must not be cached in
/// `surfaces.abis`, so retrying an identical `prefer` still refuses and keeps
/// every fact unchanged.
#[cfg(not(target_os = "android"))]
#[test]
fn failed_headless_recovery_is_not_cached_across_prefer_retries() {
    let source = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
component App
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  view
    column
      text `${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
      if v.pointer == "coarse"
        canvas surface=world() width=40 height=40
"#;
    let bytes = compile_with_forma("exact-painted-prefer-gpu-recover", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let (_module, compat) = PlatformModule::compile("recover-fail", false, 0, None);
    assert!(p.set_delivery_from_compat(&compat).is_none());
    let before = snapshot(&mut p);

    for attempt in 0..2 {
        let reply: serde_json::Value = serde_json::from_str(&handle(
            &mut p,
            r#"{"op":"prefer","media":{"pointer":"coarse"}}"#,
        ))
        .unwrap();
        assert!(
            reply["error"]
                .as_str()
                .is_some_and(|e| e.contains("headless recovery")),
            "attempt {attempt}: expected headless recovery refusal: {reply}"
        );
        assert_eq!(reply["refused"]["subsystem"], "gpu");
        assert_eq!(snapshot(&mut p), before, "attempt {attempt} leaked state");
    }
}

/// When a live canvas stays mounted across a rolled-back `prefer`, superseded
/// forward-pass binding updates must not reach `gpu_bind_at`.
#[cfg(not(target_os = "android"))]
#[test]
fn refused_prefer_does_not_deliver_superseded_binding_to_live_canvas() {
    let source = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
component App
  state n = 0
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    n = n + 1
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  view
    column
      text `${v.pointer}` testId="vp"
      text `${g.onLine}` testId="pg"
      canvas surface=world(v.pointer) width=40 height=40
"#;
    let bytes = compile_with_forma("exact-painted-prefer-live-canvas", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let (module, compat) = PlatformModule::compile("reject-coarse", true, 0, Some("coarse"));
    assert!(p.set_delivery_from_compat(&compat).is_none());
    // Mount and bind the initial `"fine"` canvas before testing `prefer`.
    let before = snapshot(&mut p);
    let history = module.history();
    assert!(history().contains("fine"), "{}", history());

    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false}}"#,
    ))
    .unwrap();
    assert_eq!(
        reply["error"], "page: TaskKey { task: \"refuseOnline\" }",
        "the page's refusal alone: {reply}"
    );
    assert!(!history().contains("coarse"), "{}", history());
    assert_eq!(snapshot(&mut p), before);
}

/// A GPU error that a sync before the command left refuses `prefer` before any fact changes:
/// here the module of a canvas mounted at launch does not match its digest. Reported once, as
/// for any command, it leaves the same command free to apply after it.
#[test]
fn a_gpu_error_before_prefer_refuses_it_before_any_step() {
    let source = r#"shape ViewportFacts
  pointer: string
component App
  resource v = exactViewport() as shape ViewportFacts
  view
    column
      text `${v.pointer}` testId="vp"
      canvas surface=world() width=40 height=40
"#;
    let bytes = compile_with_forma("exact-painted-prefer-gpu-before", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let module = PlatformModule::bytes("digest-launch", b"stub-gpu-module");
    assert!(p
        .set_delivery_from_compat(&module.compat("wrong-digest"))
        .is_none());
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"}}"#,
    ))
    .unwrap();
    let error = reply["error"].as_str().expect("refused");
    assert!(error.contains("digest mismatch"), "{reply}");
    assert_eq!(reply["refused"]["subsystem"], "gpu");
    assert_eq!(tree_text(&p, "vp"), "fine");

    let reply = handle(&mut p, r#"{"op":"prefer","media":{"pointer":"coarse"}}"#);
    assert!(!reply.contains("\"error\""), "{reply}");
    assert_eq!(tree_text(&p, "vp"), "coarse");
}

/// The tier the page takes from a module the command's surface sync opened goes back before
/// the steps do: here the app refuses a low tier at scale 1, so a scale put back beside it
/// would be refused and stay at 2.
#[cfg(not(target_os = "android"))]
#[test]
fn a_gpu_refusal_puts_the_synced_tier_back_before_the_steps() {
    let source = r#"shape ViewportFacts
  pointer: string
  gpuTier: string
  devicePixelRatio: option<number>
component App
  state zero = 0
  resource v = exactViewport() as shape ViewportFacts
  derive d = match v.devicePixelRatio { case some(n) => n, case none => 0 }
  action noop
    zero = 0
  task bad when v.gpuTier == "low" and d == 1 key=(1 / zero)
    after(100, noop)
  view
    column
      text `${v.pointer} ${v.gpuTier} ${d}` testId="vp"
      text "page" testId="pg"
      if v.pointer == "coarse"
        canvas surface=world(v.gpuTier) width=40 height=40
"#;
    let bytes = compile_with_forma("exact-painted-prefer-gpu-synced-tier", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let (_module, compat) = PlatformModule::compile("synced-low", true, 2, Some("low"));
    assert!(p.set_delivery_from_compat(&compat).is_none());
    let before = snapshot(&mut p);
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"display-scale":2}}"#,
    ))
    .unwrap();
    assert_eq!(reply["error"], "bind rejected low", "{reply}");
    assert_eq!(reply["refused"]["subsystem"], "gpu");
    assert_eq!(snapshot(&mut p), before);
    assert_eq!(tree_text(&p, "vp"), "fine high 1");
}

/// A refused `prefer` that could not put every fact back says so, and a GPU error the turn's
/// sync then meets follows its message rather than replacing it: here the pointer stays coarse,
/// so a canvas shown for it opens a module that does not match its digest.
#[test]
fn a_partial_rollback_keeps_its_error_beside_a_surface_error() {
    let source = r#"shape ViewportFacts
  pointer: string
shape PageFacts
  onLine: bool
component App
  state zero = 0
  state resizes = 0
  resource v = exactViewport() as shape ViewportFacts
  resource g = exactPage() as shape PageFacts
  action noop
    zero = 0
  action fit(w: number, h: number, r: DOMRectReadOnly)
    resizes = resizes + 1
  task refuseOnline when g.onLine == false key=(1 / zero)
    after(100, noop)
  task noReturn when v.pointer == "fine" and resizes > 1 key=(1 / zero)
    after(100, noop)
  view
    column
      box width=40 height=(v.pointer == "coarse" ? 40 : 10) flex-shrink=0 resize=fit
      if v.pointer == "coarse"
        canvas surface=world() width=40 height=40
"#;
    let bytes = compile_with_forma("exact-painted-prefer-gpu-partial", FORMA_BASE, source);
    let mut p = boot(&bytes);
    let module = PlatformModule::bytes("partial", b"stub-gpu-module");
    assert!(p
        .set_delivery_from_compat(&module.compat("wrong-digest"))
        .is_none());
    handle(&mut p, r#"{"op":"tree"}"#);
    let reply: serde_json::Value = serde_json::from_str(&handle(
        &mut p,
        r#"{"op":"prefer","media":{"pointer":"coarse"},"page":{"online":false}}"#,
    ))
    .unwrap();
    let error = reply["error"].as_str().expect("refused");
    assert!(error.starts_with("page:"), "{reply}");
    assert!(error.contains("not all put back"), "{reply}");
    assert!(error.contains("; gpu: "), "{reply}");
    assert!(error.ends_with("digest mismatch"), "{reply}");
}
