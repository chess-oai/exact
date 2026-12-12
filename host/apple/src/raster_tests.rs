use crate::raster::*;
use std::sync::atomic::{AtomicUsize, Ordering};

static DROPS: AtomicUsize = AtomicUsize::new(0);
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
extern "C" fn release(_: u64) {
    DROPS.fetch_add(1, Ordering::SeqCst);
}

#[test]
fn provider_charge_outlives_session_and_duplicate_stale_delivery() {
    let _serial = SERIAL.lock().unwrap();
    let session = session_create(0);
    let demand = RasterDemand {
        view: 7,
        view_generation: 1,
        source: 9,
        generation: 1,
        width: 100,
        height: 50,
        natural_width: 4000,
        natural_height: 2000,
        encoded_bytes: 1000,
        header_bytes: 1000,
        stride: 448,
        scratch_bytes: 65536,
        priority: 0,
        variant: variant::OWN8,
        rank: 0,
    };
    let first = request(session, demand);
    let second = request(session, RasterDemand { view: 8, ..demand });
    assert_ne!(first, 0);
    assert_ne!(first, second);
    let work = next_decode(0, 0);
    assert_eq!(work.source, 9);
    assert_ne!(work.charge, 0);
    assert_eq!(complete(work.permit, 77, Some(release), 22400), 1);
    let taken = take_ready(session, first);
    let shared = take_ready(session, second);
    assert_eq!(taken.payload, 77);
    assert_eq!(shared.payload, 77);
    assert_eq!(stats(session).resident_bytes, 22400);
    session_control(session, 0); // reset must not zero provider accounting
    lease_release(taken.lease);
    assert_eq!(DROPS.load(Ordering::SeqCst), 0);
    lease_release(shared.lease);
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(stats(session).resident_bytes, 22400);
    charge_release(work.charge);
    charge_release(work.charge); // opaque handles are never recycled
    assert_eq!(stats(session).resident_bytes, 0);
    session_control(session, 3);
    assert_eq!(request(session, demand), 0);
    assert_eq!(take_ready(session, first).lease, 0);
    // A stale completion still transfers/destroys its own payload exactly once.
    assert_eq!(complete(work.permit, 88, Some(release), 22400), 0);
    assert_eq!(DROPS.load(Ordering::SeqCst), 2);
}

#[test]
fn accepted_same_view_replacement_bounds_ffi_ids_and_refused_keeps_old() {
    let _serial = SERIAL.lock().unwrap();
    let session = session_create(0);
    let mut d = RasterDemand {
        view: 1234,
        view_generation: 5,
        source: 1234,
        generation: 1,
        width: 1,
        height: 1,
        natural_width: 1,
        natural_height: 1,
        encoded_bytes: 20,
        header_bytes: 20,
        stride: 4,
        scratch_bytes: 4,
        priority: 1,
        variant: variant::OWN8,
        rank: 0,
    };
    let mut current = 0;
    for _ in 0..4000 {
        d.generation += 1;
        let previous = current;
        current = request(session, d);
        assert_ne!(current, 0);
        assert_ne!(current, previous);
        assert_eq!(status(session, previous), 0);
        assert_eq!(
            super::handles().lock().unwrap().sessions[&session]
                .requests
                .len(),
            1
        );
    }
    d.width = 0;
    assert_eq!(request(session, d), 0);
    assert_ne!(status(session, current), 0);
    assert_eq!(stats(session).last_refusal, 2);
    session_control(session, 3);
}

#[test]
fn native_destructor_reenters_charge_release_after_session_shutdown() {
    let _serial = SERIAL.lock().unwrap();
    extern "C" fn release_charge(charge: u64) {
        charge_release(charge);
    }
    let session = session_create(0);
    let d = RasterDemand {
        view: 9000,
        view_generation: 1,
        source: 9000,
        generation: 1,
        width: 1,
        height: 1,
        natural_width: 1,
        natural_height: 1,
        encoded_bytes: 20,
        header_bytes: 20,
        stride: 4,
        scratch_bytes: 4,
        priority: 0,
        variant: variant::OWN8,
        rank: 0,
    };
    let request = request(session, d);
    let work = next_decode(0, 0);
    assert_eq!(
        complete(work.permit, work.charge, Some(release_charge), 4),
        1
    );
    let lease = take_ready(session, request);
    session_control(session, 3);
    lease_release(lease.lease);
    assert!(!super::handles()
        .lock()
        .unwrap()
        .charges
        .contains_key(&work.charge));
}

#[test]
fn session_control_op_6_updates_process_decode_concurrency() {
    let _serial = SERIAL.lock().unwrap();
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) {
            Gate::process().set_running_limit(self.0);
        }
    }
    let _restore = Restore(Gate::process().running_limit());
    let session = session_create(0);
    let make = |i: u64| RasterDemand {
        view: i,
        view_generation: 1,
        source: i,
        generation: 1,
        width: 1,
        height: 1,
        natural_width: 1,
        natural_height: 1,
        encoded_bytes: 20,
        header_bytes: 20,
        stride: 4,
        scratch_bytes: 4,
        priority: 0,
        variant: variant::OWN8,
        rank: 0,
    };
    for i in 1..=5 {
        assert_ne!(request(session, make(i)), 0);
    }
    session_control(1, 6);
    assert_eq!(Gate::process().running_limit(), 1);
    let w1 = next_decode(0, 0);
    assert_ne!(w1.permit, 0);
    assert_eq!(next_decode(0, 0).permit, 0);
    session_control(3, 6);
    assert_eq!(Gate::process().running_limit(), 3);
    let w2 = next_decode(0, 0);
    let w3 = next_decode(0, 0);
    assert_ne!(w2.permit, 0);
    assert_ne!(w3.permit, 0);
    assert_eq!(next_decode(0, 0).permit, 0);
    for w in [w1, w2, w3] {
        fail(w.permit);
        charge_release(w.charge);
    }
    session_control(session, 3);
}

#[test]
fn rank_orders_queued_decodes_and_updates_in_place_through_abi() {
    let _serial = SERIAL.lock().unwrap();
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) {
            Gate::process().set_running_limit(self.0);
        }
    }
    let _restore = Restore(Gate::process().running_limit());
    session_control(1, 6);
    let session = session_create(0);
    let make = |id: u64, priority: u32, rank: u32| RasterDemand {
        view: id,
        view_generation: 1,
        source: id,
        generation: 1,
        width: 1,
        height: 1,
        natural_width: 1,
        natural_height: 1,
        encoded_bytes: 20,
        header_bytes: 20,
        stride: 4,
        scratch_bytes: 4,
        priority,
        variant: variant::OWN8,
        rank,
    };
    let r1 = request(session, make(1, 1, 10));
    let r2 = request(session, make(2, 0, 500));
    let r3 = request(session, make(3, 0, 50));
    assert!(r1 != 0 && r2 != 0 && r3 != 0);

    // Source 3 (Visible, rank 50) admits first despite being created last.
    let w1 = next_decode(0, 0);
    assert_eq!(w1.source, 3);

    // Promoting queued source 1 to Visible rank 1 keeps its request id and beats source 2.
    let r1_updated = request(session, make(1, 0, 1));
    assert_eq!(r1_updated, r1);
    // Updating in-flight source 3 does not cancel it.
    let r3_updated = request(session, make(3, 1, 900));
    assert_eq!(r3_updated, r3);
    assert_eq!(is_cancelled(w1.permit), 0);

    fail(w1.permit);
    charge_release(w1.charge);
    let w2 = next_decode(0, 0);
    assert_eq!(w2.source, 1);
    fail(w2.permit);
    charge_release(w2.charge);
    let w3 = next_decode(0, 0);
    assert_eq!(w3.source, 2);
    fail(w3.permit);
    charge_release(w3.charge);
    session_control(session, 3);
}

#[test]
fn take_ready_without_a_request_pops_the_next_delivery() {
    let _serial = SERIAL.lock().unwrap();
    let session = session_create(0);
    let wanted = request(
        session,
        RasterDemand {
            view: 1,
            view_generation: 1,
            source: 1,
            generation: 1,
            width: 1,
            height: 1,
            natural_width: 1,
            natural_height: 1,
            encoded_bytes: 20,
            header_bytes: 20,
            stride: 4,
            scratch_bytes: 4,
            priority: 0,
            variant: variant::OWN8,
            rank: 0,
        },
    );
    assert_ne!(wanted, 0);
    extern "C" fn noop_release(_: u64) {}
    let w = next_decode(0, 0);
    assert_eq!(w.source, 1);
    assert_eq!(complete(w.permit, 42, Some(noop_release), 4), 1);

    let popped = take_ready(session, 0);
    assert_eq!(popped.request, wanted);
    assert_eq!(popped.payload, 42);
    assert_eq!(stats(session).delivery_cells, 0);
    lease_release(popped.lease);
    charge_release(w.charge);
    session_control(session, 3);
}
