#[cfg(test)]
mod native_tests {
    #[test]
    fn a_module_call_reaches_the_host_module_beside_a_source_native_module() {
        let slot = super::super::Native::default();
        let tag = |t: &'static str| -> super::super::NativeHandler {
            std::sync::Arc::new(move |_body, reply: crate::Reply| {
                reply.send(crate::Outcome::Response(crate::Response {
                    status: 200,
                    headers: Vec::new(),
                    body: t.as_bytes().to_vec(),
                }))
            })
        };
        let run = |h: Option<super::super::NativeHandler>| {
            let (tx, rx) = std::sync::mpsc::channel();
            h.expect("a handler")(Vec::new(), crate::Reply::new(move |o| tx.send(o).unwrap()));
            match rx.recv().unwrap() {
                crate::Outcome::Response(r) => String::from_utf8(r.body).unwrap(),
                other => panic!("{other:?}"),
            }
        };
        assert!(slot.extension_handler().is_none());
        slot.set(Some(tag("source")));
        assert_eq!(
            run(slot.extension_handler()),
            "source",
            "no host module: the source's own answers"
        );
        slot.host(Some(tag("host")));
        assert_eq!(
            run(slot.extension_handler()),
            "host",
            "packages live in the host's module"
        );
        assert_eq!(
            run(slot.handler()),
            "source",
            "the source's own native.later stays its own"
        );
        slot.host_packages(Some(tag("packages")));
        slot.set(None);
        assert_eq!(run(slot.handler()), "host");
        assert_eq!(run(slot.extension_handler()), "packages");
        slot.host(None);
        assert!(!slot.hosted());
        assert_eq!(run(slot.handler()), "packages");
        slot.host(Some(tag("another host")));
        assert!(slot.hosted());
        assert_eq!(run(slot.handler()), "another host");
        assert_eq!(run(slot.extension_handler()), "packages");
        slot.host_packages(None);
        assert_eq!(run(slot.extension_handler()), "another host");
        slot.host(None);
        assert!(slot.handler().is_none());
    }

    #[test]
    fn background_time_tracks_completed_and_ongoing_intervals() {
        use std::time::{Duration, Instant};
        let slot = super::super::Native::default();
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_secs(2);
        let t2 = t0 + Duration::from_secs(7);
        let t3 = t0 + Duration::from_secs(10);
        let t4 = t0 + Duration::from_secs(14);
        assert_eq!(slot.background_time_at(t1), Duration::ZERO);
        slot.set_background_at(true, t1);
        // Repeated entry is idempotent; an in-flight read counts up to `now`.
        slot.set_background_at(true, t1 + Duration::from_secs(1));
        assert_eq!(slot.background_time_at(t2), Duration::from_secs(5));
        // A clone (e.g. a worker module's slot) observes the same interval.
        let worker = slot.clone();
        assert_eq!(worker.background_time_at(t2), Duration::from_secs(5));
        slot.set_background_at(false, t2);
        slot.set_background_at(false, t3);
        assert_eq!(slot.background_time_at(t3), Duration::from_secs(5));
        // A second interval adds to the first.
        slot.set_background_at(true, t3);
        assert_eq!(slot.background_time_at(t4), Duration::from_secs(9));
    }
}

#[cfg(test)]
mod target_tests {
    use super::super::Target;

    #[test]
    fn a_target_text_is_its_debug_text() {
        for i in [0, 1, 9, 10, 4_294_967_295, usize::MAX] {
            for target in [
                Target::Resource(i),
                Target::Mutation(i),
                Target::Sent(i, i as u64),
            ] {
                assert_eq!(target.text(), format!("{target:?}"));
            }
        }
    }
}
