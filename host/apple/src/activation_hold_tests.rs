//! Source-hold behavior across refused `data_ready_after_store` commits.

use super::*;

#[test]
fn refused_data_ready_keeps_deferred_source_held_until_shared_store_retry() {
    use crate::store::Platform;
    use exact_runner::StoreWrite;
    let plan = contract::compile(
        r#"shape Text
  value: string
component App
  state divisor = 1 persist
  state tag = "a"
  mutation saved as shape Text
  resource favourite = favourite(tag) as shape Text
  task watch key=1 / divisor
    after(10000, tick)
  action tick
    divisor = divisor
  action retarget
    tag = "b"
  action retarget_again
    tag = "c"
  action heal
    divisor = 1
    tag = "b"
  action save
    send saved = save()
  view
    text favourite.value
"#,
    )
    .unwrap()
    .encode();
    for prepared in [true, false] {
        crate::store::PLATFORM
            .with(|p| *p.borrow_mut() = Some(Arc::new(ibex2::secrets::MemoryStore::new())));
        let bindings = crate::store::endow("secret.keep favourite").unwrap();
        crate::store::PLATFORM.with(|p| *p.borrow_mut() = None);
        let platform = Platform::of(&bindings);
        let asks = Arc::new(AtomicUsize::new(0));
        let sends = Arc::new(AtomicUsize::new(0));
        let (mut host, _) = Host::boot_stored(
            &plan,
            DeferredReader {
                ready: false,
                later: false,
                asks: asks.clone(),
                sends: sends.clone(),
                refused: true,
            },
            Box::new(MonospaceMeasurer::default()),
            300.,
            200.,
            None,
            Vec::new(),
            Some(platform.clone()),
        )
        .unwrap();
        let put = |name: &str, value: &[u8]| {
            platform
                .write(&StoreWrite {
                    durable: false,
                    name: name.into(),
                    value: Some(value.to_vec()),
                })
                .unwrap()
        };
        let counts = || (asks.load(Ordering::SeqCst), sends.load(Ordering::SeqCst));

        put("exact.state.divisor", b"0");
        host.refresh_store();
        if prepared {
            host.prepare_data();
            assert_eq!(
                counts(),
                (0, 0),
                "prepared={prepared}: held before activate"
            );
        }
        let batch: serde_json::Value = serde_json::from_str(&host.activate_data()).unwrap();
        assert!(batch["error"].is_string(), "prepared={prepared}: {batch}");
        assert!(host.store_activation_pending);
        let after_first_refusal = counts();
        assert_eq!(after_first_refusal, (1, 0), "prepared={prepared}");

        // Commits before the retry must not ask or send to the held source.
        assert!(host.runner.act("retarget", vec![]).is_err());
        assert!(host.runner.act("save", vec![]).is_err());
        assert_eq!(
            counts(),
            after_first_refusal,
            "prepared={prepared}: commits after refused activate_data must not ask or send"
        );

        // A retry while divisor is still 0 fails and keeps the hold active.
        put("favourite", b"unrelated");
        let retry_refused: serde_json::Value = serde_json::from_str(&host.refresh_store()).unwrap();
        assert!(
            retry_refused["error"].is_string(),
            "prepared={prepared}: {retry_refused}"
        );
        assert!(host.store_activation_pending);
        let after_second_refusal = counts();
        assert_eq!(after_second_refusal, (2, 0), "prepared={prepared}");
        assert!(host.runner.act("retarget", vec![]).is_err());
        assert!(host.runner.act("save", vec![]).is_err());
        assert_eq!(
            counts(),
            after_second_refusal,
            "prepared={prepared}: commits after refused retry must not ask or send"
        );

        // Even a local commit that heals the gate stays held until the activation retry runs.
        let heal = host.runner.act("heal", vec![]).unwrap();
        host.commit(
            &[Timed {
                at_ms: 0.,
                receipt: heal,
            }],
            None,
        );
        let save = host.runner.act("save", vec![]).unwrap();
        host.commit(
            &[Timed {
                at_ms: 0.,
                receipt: save,
            }],
            None,
        );
        assert_eq!(
            counts(),
            after_second_refusal,
            "prepared={prepared}: local commit before retry asks and sends nothing"
        );

        // The shared-store retry discharges activation, asks once, and flushes queued sends.
        put("exact.state.divisor", b"1");
        let retry: serde_json::Value = serde_json::from_str(&host.refresh_store()).unwrap();
        assert!(retry["error"].is_null(), "prepared={prepared}: {retry}");
        assert!(!host.store_activation_pending);
        assert_eq!(
            counts(),
            (after_second_refusal.0 + 1, 1),
            "prepared={prepared}: retry asks once and sends queued mutation"
        );

        // Once activation succeeds, ordinary commits ask and send normally.
        let next = host.runner.act("retarget_again", vec![]).unwrap();
        host.commit(
            &[Timed {
                at_ms: 0.,
                receipt: next,
            }],
            None,
        );
        let send = host.runner.act("save", vec![]).unwrap();
        host.commit(
            &[Timed {
                at_ms: 0.,
                receipt: send,
            }],
            None,
        );
        assert_eq!(
            counts(),
            (after_second_refusal.0 + 2, 2),
            "prepared={prepared}: post-activation commits are unheld"
        );
    }
}

#[test]
fn refused_data_ready_without_shared_store_does_not_hold_source() {
    let plan = contract::compile(
        r#"shape Text
  value: string
component App
  state tag = "a"
  mutation saved as shape Text
  resource favourite = favourite(tag) as shape Text
  task watch key=(failed(favourite) || favourite.value == "refuse") ? 0 / 0 : 1
    after(10000, tick)
  action tick
    tag = tag
  action retarget
    tag = "b"
  action save
    send saved = save()
  view
    text favourite.value
"#,
    )
    .unwrap()
    .encode();
    let asks = Arc::new(AtomicUsize::new(0));
    let sends = Arc::new(AtomicUsize::new(0));
    let (mut host, _) = Host::boot(
        &plan,
        DeferredReader {
            ready: false,
            later: false,
            asks: asks.clone(),
            sends: sends.clone(),
            refused: false,
        },
        Box::new(MonospaceMeasurer::default()),
        300.,
        200.,
    )
    .unwrap();
    assert!(host.secrets.is_none());

    host.prepare_data();
    assert_eq!(
        (asks.load(Ordering::SeqCst), sends.load(Ordering::SeqCst)),
        (0, 0)
    );

    let refused: serde_json::Value = serde_json::from_str(&host.activate_data()).unwrap();
    assert!(
        refused["error"].is_string(),
        "activation refused: {refused}"
    );
    assert_eq!(asks.load(Ordering::SeqCst), 1);

    // Without a shared store, `refresh_store_after` never retries activation;
    // the source must remain unheld so later commits can ask and send.
    let retarget = host.runner.act("retarget", vec![]).unwrap();
    let recovered: serde_json::Value = serde_json::from_str(&host.commit(
        &[Timed {
            at_ms: 0.,
            receipt: retarget,
        }],
        None,
    ))
    .unwrap();
    assert!(recovered["error"].is_null(), "{recovered}");
    assert_eq!(
        host.runner.resource("favourite"),
        Some(&Value::record(vec![Value::str("ok")]))
    );
    assert_eq!(asks.load(Ordering::SeqCst), 2);

    let save = host.runner.act("save", vec![]).unwrap();
    host.commit(
        &[Timed {
            at_ms: 0.,
            receipt: save,
        }],
        None,
    );
    assert_eq!(sends.load(Ordering::SeqCst), 1);
}

#[test]
fn refused_data_ready_does_not_hold_source_that_answered_from_boot() {
    use crate::store::Platform;
    use exact_runner::StoreWrite;
    let plan = contract::compile(
        r#"shape Text
  value: string
component App
  state divisor = 1 persist
  state tag = "a"
  mutation saved as shape Text
  resource favourite = favourite(tag) as shape Text
  task watch key=1 / divisor
    after(10000, tick)
  action tick
    divisor = divisor
  action heal
    divisor = 1
    tag = "b"
  action save
    send saved = save()
  view
    text favourite.value
"#,
    )
    .unwrap()
    .encode();
    crate::store::PLATFORM
        .with(|p| *p.borrow_mut() = Some(Arc::new(ibex2::secrets::MemoryStore::new())));
    let bindings = crate::store::endow("secret.keep favourite").unwrap();
    crate::store::PLATFORM.with(|p| *p.borrow_mut() = None);
    let platform = Platform::of(&bindings);
    let asks = Arc::new(AtomicUsize::new(0));
    let sends = Arc::new(AtomicUsize::new(0));
    let (mut host, _) = Host::boot_stored(
        &plan,
        DeferredReader {
            ready: true,
            later: false,
            asks: asks.clone(),
            sends: sends.clone(),
            refused: true,
        },
        Box::new(MonospaceMeasurer::default()),
        300.,
        200.,
        None,
        Vec::new(),
        Some(platform.clone()),
    )
    .unwrap();
    assert_eq!(
        asks.load(Ordering::SeqCst),
        1,
        "ready source answered at boot"
    );

    platform
        .write(&StoreWrite {
            durable: false,
            name: "exact.state.divisor".into(),
            value: Some(b"0".to_vec()),
        })
        .unwrap();
    host.refresh_store();
    host.prepare_data();
    let refused: serde_json::Value = serde_json::from_str(&host.activate_data()).unwrap();
    assert!(refused["error"].is_string(), "{refused}");
    assert!(host.store_activation_pending);

    let heal = host.runner.act("heal", vec![]).unwrap();
    host.commit(
        &[Timed {
            at_ms: 0.,
            receipt: heal,
        }],
        None,
    );
    assert_eq!(
        asks.load(Ordering::SeqCst),
        2,
        "a source that answered from boot is never held"
    );
    let save = host.runner.act("save", vec![]).unwrap();
    host.commit(
        &[Timed {
            at_ms: 0.,
            receipt: save,
        }],
        None,
    );
    assert_eq!(sends.load(Ordering::SeqCst), 1);
}

#[test]
fn peer_store_write_before_activation_reasks_declared_source_while_leaving_module_reader_for_data_ready(
) {
    use crate::store::{KeptStore, Platform};
    use exact_runner::StoreWrite;

    let plan = contract::compile(
        r#"shape Profile
  name: string
shape Text
  value: string
source profile() as shape Profile
  url "https://api.example/me"
  header "Authorization" "Bearer {secret:token}"
component App
  resource me = profile() as shape Profile else empty(name="guest")
  resource favourite = favourite() as shape Text else empty(value="placeholder")
  view
    text `${me.name} ${favourite.value}`
"#,
    )
    .unwrap()
    .encode();

    struct SplitSource {
        ready: bool,
        asks: Arc<AtomicUsize>,
    }
    impl DataSource for SplitSource {
        fn grants(&self) -> &str {
            "secret.keep token\nsecret.keep favourite"
        }
        fn ready(&self) -> bool {
            self.ready
        }
        fn activate(&mut self) -> Result<(), DataError> {
            self.ready = true;
            Ok(())
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(
            &mut self,
            store: &mut exact_runner::Store,
            name: &str,
            _: &[Value],
        ) -> Result<exact_runner::Answer, DataError> {
            self.asks.fetch_add(1, Ordering::SeqCst);
            Ok(exact_runner::Answer::Now(Value::record(vec![Value::str(
                if name == "favourite" {
                    store.get("favourite").unwrap_or("none")
                } else {
                    "other"
                },
            )])))
        }
    }

    crate::store::PLATFORM
        .with(|p| *p.borrow_mut() = Some(Arc::new(ibex2::secrets::MemoryStore::new())));
    let bindings = crate::store::endow("secret.keep token\nsecret.keep favourite").unwrap();
    crate::store::PLATFORM.with(|p| *p.borrow_mut() = None);
    let platform = Platform::of(&bindings);
    platform
        .write(&StoreWrite {
            durable: false,
            name: "token".into(),
            value: Some(b"old-token".to_vec()),
        })
        .unwrap();
    platform
        .write(&StoreWrite {
            durable: false,
            name: "favourite".into(),
            value: Some(b"boot-fav".to_vec()),
        })
        .unwrap();

    let asks = Arc::new(AtomicUsize::new(0));
    let (mut host, _) = Host::boot_stored(
        &plan,
        SplitSource {
            ready: false,
            asks: asks.clone(),
        },
        Box::new(MonospaceMeasurer::default()),
        300.,
        200.,
        None,
        platform.snapshot(Vec::new()).values,
        Some(platform.clone()),
    )
    .unwrap();

    // Boot asks the declared source immediately with the initial token, and holds the module reader.
    let boot_reqs = host.runner.take_requests();
    assert_eq!(boot_reqs.len(), 1);
    assert!(boot_reqs[0]
        .request
        .headers
        .iter()
        .any(|(k, v)| k == "Authorization" && v == "Bearer old-token"));
    assert_eq!(asks.load(Ordering::SeqCst), 0);

    // Peer writes both secrets before `activate_data`.
    platform
        .write(&StoreWrite {
            durable: false,
            name: "token".into(),
            value: Some(b"new-token".to_vec()),
        })
        .unwrap();
    platform
        .write(&StoreWrite {
            durable: false,
            name: "favourite".into(),
            value: Some(b"peer-fav".to_vec()),
        })
        .unwrap();

    let refreshed: serde_json::Value = serde_json::from_str(&host.refresh_store()).unwrap();
    assert!(refreshed["error"].is_null(), "{refreshed}");
    assert_eq!(refreshed["storeActivationPending"], true);
    let pre_reqs = host.runner.take_requests();
    assert_eq!(
        pre_reqs.len(),
        1,
        "declared store reader must re-ask immediately before activation"
    );
    assert!(pre_reqs[0]
        .request
        .headers
        .iter()
        .any(|(k, v)| k == "Authorization" && v == "Bearer new-token"));
    assert_eq!(
        asks.load(Ordering::SeqCst),
        0,
        "module-backed reader stays deferred until data_ready"
    );

    // Activation asks the module-backed reader with the updated secret and does not re-ask `profile`.
    let activated: serde_json::Value = serde_json::from_str(&host.activate_data()).unwrap();
    assert!(activated["error"].is_null(), "{activated}");
    assert_eq!(asks.load(Ordering::SeqCst), 1);
    assert_eq!(
        host.runner.resource("favourite"),
        Some(&Value::record(vec![Value::str("peer-fav")]))
    );
    assert!(
        host.runner.take_requests().is_empty(),
        "already-refreshed declared source is not asked a second time at activation"
    );
}
