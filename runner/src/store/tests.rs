use super::*;

#[test]
fn phone_owned_names_keep_reads_but_refuse_every_write_path() {
    let state = format!("{}liked", Store::STATE);
    let mut store = Store::new(
        "secret.keep seed\nsecret.keep local",
        [("seed".into(), b"old".to_vec())],
    );
    store.keep(&state, b"false".to_vec());
    store.read_only(vec!["seed".into(), state.clone()]);
    assert!(store.take_writes().is_empty());
    assert_eq!(store.get("seed"), Some("old"));
    assert!(store.set("seed", "new").is_err());
    assert!(store.forget("seed").is_err());
    assert!(store.check_exclusive("seed").is_err());
    store.keep(&state, b"true".to_vec());
    assert!(store.take_writes().is_empty());
    assert!(store.set("local", "yes").is_ok());
}

#[test]
fn forgetting_changes_readers_only_when_a_value_or_presence_was_kept() {
    for durable in [false, true] {
        for (policy, snapshot) in [
            ("", vec![]),
            ("", vec![("token".into(), b"".to_vec())]),
            ("", vec![("token".into(), b"kept".to_vec())]),
            (" user-presence", vec![]),
            (" user-presence optional", vec![]),
            (
                " user-presence optional",
                vec![("token".into(), b"kept".to_vec())],
            ),
            (
                " user-presence",
                vec![(format!("{}token", Store::PRESENCE), b"locked".to_vec())],
            ),
            (
                " user-presence",
                vec![(format!("{}token", Store::PRESENCE), b"pending".to_vec())],
            ),
        ] {
            let mut store = Store::new(&format!("secret.keep token{policy}"), snapshot);
            let before = store.snapshot();
            let occupied = store.has("token");
            let revision = store.revision();
            let checkpoint = store.checkpoint();
            for _ in 0..2 {
                if durable {
                    store.forget_durable("token").unwrap();
                } else {
                    store.forget("token").unwrap();
                }
                assert_eq!(store.read("token"), Ok(None));
                assert!(!store.has("token") && !store.locked("token"));
                assert_eq!(store.revision(), revision + u64::from(occupied));
            }
            assert_eq!(
                store.writes(),
                vec![
                    StoreWrite {
                        name: "token".into(),
                        value: None,
                        durable
                    };
                    2
                ]
            );
            if !occupied {
                assert_eq!(store.copied_bytes(), 0);
            }
            store.restore(checkpoint);
            assert_eq!(store.snapshot(), before);
            assert_eq!(store.revision(), revision);
            assert!(store.writes().is_empty());
        }
    }
}

#[test]
fn module_mirror_has_only_its_host_endowed_secret_scope() {
    let mut mirror = Store::module_mirror(
        "secret.keep token\nnet.fetch https://example.test",
        vec![
            ("token".into(), "value".into()),
            ("other".into(), "hidden".into()),
        ],
    );
    assert_eq!(mirror.get("token"), Some("value"));
    assert_eq!(mirror.get("other"), None);
    mirror.with_grants("secret.keep other", |s| {
        assert!(s.set("token", "no").is_err())
    });
    assert!(mirror.set("token", "yes").is_ok());
    let mut mirror = Store::module_mirror(
        "secret.keep exact.kept.token",
        vec![("exact.kept.token".into(), "hidden".into())],
    );
    assert_eq!(mirror.get("exact.kept.token"), None);
    assert!(mirror.set("exact.kept.token", "no").is_err());
}

#[test]
fn a_checkpoint_copies_what_the_transaction_writes_not_the_store() {
    let kept = format!("{}answer", Store::KEPT);
    let big = "x".repeat(1 << 20);
    let mut store = Store::new(
        "secret.keep token\n",
        [
            (kept.clone(), big.clone().into_bytes()),
            ("token".into(), "old".into()),
        ],
    );
    let c = store.checkpoint();
    store.set("token", "new").unwrap();
    assert!(store.copied_bytes() < 64, "{}", store.copied_bytes());
    store.restore(c);
    assert_eq!(store.get("token"), Some("old"));
    assert_eq!(store.kept(&kept), Some(big.as_bytes()));
    assert!(store.take_writes().is_empty());
}

#[test]
fn grants_that_do_not_parse_name_no_secret_and_every_refusal_says_why() {
    // Crew's set (the port report of 2026-09-24, F1): one camelCase name
    // among good lines. A native host holds nothing; neither does this.
    let kept = format!("{}answer", Store::KEPT);
    let mut store = Store::new(
        "net.fetch https://crew.test\nsecret.keep crewHost\nsecret.keep token\n",
        [
            ("token".into(), "old".into()),
            ("crewHost".into(), "h".into()),
            (kept.clone(), "seed".into()),
        ],
    );
    assert!(store.granted().is_empty());
    assert_eq!(store.get("token"), None);
    assert_eq!(store.get("crewHost"), None);
    assert_eq!(store.names(), [kept.as_str()], "the runner's own stay");
    let why = "the app's grants did not parse: line 2: `crewHost` is not a secret name ([a-z0-9._-]{1,64})";
    assert_eq!(store.unparsed(), Some(why));
    for refused in [store.set("token", "new"), store.forget("token")] {
        assert_eq!(
            DataError::from(refused.unwrap_err()),
            DataError::Unavailable(format!("secret token is not granted: {why}"))
        );
    }
    assert!(store.take_writes().is_empty());
    // A child's scope reads the same parse.
    let mut parent = Store::new("secret.keep a\nsecret.keep b", []);
    parent.with_grants("secret.keep a\nsecret.keep B", |scope| {
        assert!(scope.set("a", "1").is_err());
    });
    assert_eq!(parent.unparsed(), None);
    assert!(parent.set("a", "1").is_ok());
}

#[test]
fn keeping_what_is_kept_is_no_change() {
    let mut store = Store::new("secret.keep token\n", [("token".into(), "same".into())]);
    let before = store.revision();
    store.set("token", "same").unwrap();
    assert_eq!(store.revision(), before);
    assert!(store.take_writes().is_empty());
    store.set("token", "new").unwrap();
    assert_eq!(store.revision(), before + 1);
    assert_eq!(store.take_writes().len(), 1);
    let revision = store.revision();
    assert_eq!(
        store.refresh_snapshot(store.snapshot(), false),
        StoreChange::default()
    );
    assert_eq!(store.revision(), revision);
    let kept = format!("{}token", Store::KEPT);
    let mut peer = store.snapshot();
    peer.push((kept.clone(), b"answer".to_vec()));
    let change = store.refresh_snapshot(peer, false);
    assert!(
        change.any && !change.read,
        "a kept answer is no reader's input"
    );
    assert_eq!(store.revision(), revision);
    assert!(
        store
            .refresh_snapshot(vec![("token".into(), b"peer".to_vec())], false)
            .read
    );
    assert_eq!(store.revision(), revision + 1);
}

#[test]
fn unreadable_secret_fails_closed_until_unlocked_or_written() {
    let unavailable = format!("{}token", Store::UNAVAILABLE);
    let mut store = Store::new(
        "secret.keep token\n",
        [(unavailable.clone(), b"1".to_vec())],
    );
    assert!(store.has_unavailable());
    assert!(store.opened_with_secrets());
    assert_eq!(
        store.read("token"),
        Err(StoreError::Unavailable("token".into()))
    );
    assert_eq!(
        store.try_has("token"),
        Err(StoreError::Unavailable("token".into()))
    );
    assert_eq!(store.get("token"), None);
    assert_eq!(
        store.take_failed_read(),
        Some(StoreError::Unavailable("token".into()))
    );
    assert!(!store.has("token"));
    assert_eq!(
        store.take_failed_read(),
        Some(StoreError::Unavailable("token".into()))
    );
    let call_snap = store.call_snapshot(&["token".into()]);
    assert_eq!(call_snap, vec![(unavailable.clone(), b"1".to_vec())]);
    // Transitioning from unavailable to confirmed absent must still bump revision
    // so store-reading resources re-ask after unlock.
    let before = store.revision();
    let change = store.refresh_snapshot(Vec::new(), false);
    assert!(change.any && change.read);
    assert_eq!(store.revision(), before + 1);
    assert!(!store.has_unavailable());
    assert_eq!(store.read("token"), Ok(None));
    assert_eq!(store.try_has("token"), Ok(false));
    // Writing over an unavailable secret clears the marker (and restores on rollback).
    let mut store = Store::new("secret.keep token\n", [(unavailable, b"1".to_vec())]);
    let cp = store.checkpoint();
    store.set("token", "fresh").unwrap();
    assert!(!store.has_unavailable());
    assert_eq!(store.read("token"), Ok(Some("fresh")));
    store.restore(cp);
    assert!(store.has_unavailable());
    assert_eq!(
        store.read("token"),
        Err(StoreError::Unavailable("token".into()))
    );
}

#[test]
fn changed_since_scales_with_changes_not_history_and_restores_on_rollback() {
    let n = 1200usize;
    let names: Vec<String> = (0..n).map(|i| format!("sec_{i:04}")).collect();
    let grants: String = names.iter().map(|s| format!("secret.keep {s}\n")).collect();
    let mut store = Store::new(&grants, []);
    let id_of = |s: &Store, idx: usize| s.secret_id(&names[idx]).expect("granted secret id");
    for (i, name) in names.iter().enumerate() {
        store.set(name, &format!("init-{i}")).unwrap();
    }
    let rev_all = store.revision();
    assert_eq!(rev_all, n as u64);

    // Changing one secret after populating history for all N secrets must scan
    // only that one change, not all N names.
    let cp = store.checkpoint();
    store.set(&names[77], "updated-1").unwrap();
    let _ = take_changed_scan_steps();
    let changed: Vec<usize> = store.changed_ids_since(rev_all).collect();
    let steps = take_changed_scan_steps();
    assert_eq!(changed, vec![id_of(&store, 77)]);
    assert_eq!(
        steps, 1,
        "changed_ids_since must inspect only the 1 changed entry, not all {n} names (got {steps})"
    );

    // Multiple writes to the same secret + rollback restore the prior revision index.
    store.set(&names[77], "updated-2").unwrap();
    store.set(&names[5], "five-2").unwrap();
    let _ = take_changed_scan_steps();
    let mut two: Vec<usize> = store.changed_ids_since(rev_all).collect();
    let two_steps = take_changed_scan_steps();
    two.sort_unstable();
    let mut expected_two = vec![id_of(&store, 5), id_of(&store, 77)];
    expected_two.sort_unstable();
    assert_eq!(two, expected_two);
    assert_eq!(two_steps, 2);

    store.restore(cp);
    assert_eq!(store.revision(), rev_all);
    let _ = take_changed_scan_steps();
    assert!(store.changed_ids_since(rev_all).next().is_none());
    assert_eq!(take_changed_scan_steps(), 0);
    // Prior history stays intact after rollback (e.g. secret 77 was written at rev 78).
    let after_last: Vec<usize> = store.changed_ids_since(rev_all - 1).collect();
    assert_eq!(after_last, vec![id_of(&store, n - 1)]);
    assert!(store.stale(&StoreReadSet::Names(vec![names[77].clone()]), 77));
    assert!(!store.stale(&StoreReadSet::Names(vec![names[77].clone()]), 78));

    // Refresh snapshot changing two secrets at the same revision + rollback.
    let cp_snap = store.checkpoint();
    let mut snap = store.snapshot();
    for (k, v) in &mut snap {
        if k == &names[10] {
            *v = b"snap-10".to_vec();
        } else if k == &names[20] {
            *v = b"snap-20".to_vec();
        }
    }
    let ch = store.refresh_snapshot(snap, false);
    assert!(ch.any && ch.read);
    let _ = take_changed_scan_steps();
    let mut from_snap: Vec<usize> = store.changed_ids_since(rev_all).collect();
    let snap_steps = take_changed_scan_steps();
    from_snap.sort_unstable();
    let mut expected_snap = vec![id_of(&store, 10), id_of(&store, 20)];
    expected_snap.sort_unstable();
    assert_eq!(from_snap, expected_snap);
    assert_eq!(snap_steps, 2);
    store.restore(cp_snap);
    assert!(store.changed_ids_since(rev_all).next().is_none());

    // First-ever write to an unwritten secret followed by rollback clears its entry.
    let mut fresh = Store::new("secret.keep a\nsecret.keep b\n", []);
    let cp0 = fresh.checkpoint();
    fresh.set("a", "1").unwrap();
    assert_eq!(
        fresh.changed_ids_since(0).collect::<Vec<_>>(),
        vec![fresh.secret_id("a").unwrap()]
    );
    fresh.restore(cp0);
    assert!(fresh.changed_ids_since(0).next().is_none());
}

#[test]
fn fact_reads_count_in_reads_beside_draws() {
    let store = Store::new("secret.keep token\n", []);
    store.observe_fact();
    store.observe_fact();
    assert_eq!(store.reads(), 2);
    assert_eq!(store.fact_reads(), 2);
    assert_eq!(store.observations(), (2, 0, 0, 0));
    store.observe_entropy();
    assert_eq!(
        (store.reads(), store.fact_reads(), store.entropy_draws()),
        (3, 2, 1)
    );
    assert_eq!(store.take_secret_reads(), StoreReadSet::None);
}
