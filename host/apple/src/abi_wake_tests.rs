use super::*;

/// A session whose plan asks for no I/O has no executor, and is told all
/// the same when a candidate's image has loaded: with the producers' polls
/// gone, nothing else asks again (LLP 1029.000.002 D9).
#[test]
fn a_pending_image_wakes_a_session_that_has_no_executor() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static WOKEN: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn wake(ctx: *mut std::ffi::c_void) {
        WOKEN.fetch_add(ctx as usize, Ordering::SeqCst);
    }
    let bytes = contract::compile("component App\n  view\n    text \"x\"\n")
        .unwrap()
        .encode();
    let source = StorageModule::default();
    let mut links = crate::link::Links::ALL;
    links.io = None;
    let mut bridge = Bridge::with_links(links);
    let mut hooks = Hooks::none();
    hooks.wake = Some(wake);
    hooks.wake_ctx = 7 as *mut std::ffi::c_void;
    bridge.boot(&bytes, source.clone(), hooks, 390.0, 844.0);
    bridge.data_ready();
    assert!(bridge.executor.is_none());
    source.preparing.store(true, Ordering::SeqCst);
    bridge.input_write(&bytes);
    let count = bridge.prepare_module([bytes.len(), 0, 0], source.clone(), hooks, 390.0, 844.0);
    let batch = String::from_utf8_lossy(bridge.output_bytes(count as usize));
    assert!(batch.contains("\"pending\":true"), "{batch}");
    let loaded = std::mem::take(&mut *source.preloaded.lock().unwrap());
    assert_eq!(
        loaded.len(),
        1,
        "the loader is asked to say when it is done"
    );
    for wake in loaded {
        wake();
    }
    assert_eq!(WOKEN.load(Ordering::SeqCst), 7, "the session's own wake");
}

/// Bits 4–5 of `exact_launch_modes` identify a cold background tool call or
/// control press before startup settles, and clear once that boot completes
/// (LLP 1133.023 D7a).
#[test]
fn launch_modes_cold_entry_bits_govern_first_boot_only() {
    let bytes = contract::compile(
        "component App\n  task startup mount\n    after(5, bring)\n  action bring\n    focus()\n  view\n    text \"x\"\n",
    )
    .unwrap()
    .encode();
    for (bits, expected_reason) in [
        (8 | 16, "focus: refused: hidden page (tool call)"),
        (8 | 32, "focus: refused: hidden page (background action)"),
    ] {
        let mut bridge = Bridge::new();
        bridge.set_launch_modes(bits);
        bridge.boot(
            &bytes,
            StorageModule::default(),
            Hooks::none(),
            390.0,
            844.0,
        );
        assert!(
            bridge.host.as_ref().unwrap().runner().page().hidden,
            "bits={bits} boots hidden"
        );
        assert!(
            bridge.launch_facts.cold_entry.is_none(),
            "cold entry clears after boot"
        );
        let len = bridge.advance(5.0, 0);
        let out = String::from_utf8_lossy(bridge.output_bytes(len as usize));
        assert!(!out.contains("\"focus\""), "bits={bits}: {out}");
        assert!(
            bridge
                .host
                .as_ref()
                .unwrap()
                .runner()
                .journal()
                .any(|line| line.contains(expected_reason)),
            "bits={bits}: {:?}",
            bridge
                .host
                .as_ref()
                .unwrap()
                .runner()
                .journal()
                .collect::<Vec<_>>()
        );

        // A later reboot on the same bridge starts normally visible.
        bridge.boot(
            &bytes,
            StorageModule::default(),
            Hooks::none(),
            390.0,
            844.0,
        );
        assert!(!bridge.host.as_ref().unwrap().runner().page().hidden);
    }
}
