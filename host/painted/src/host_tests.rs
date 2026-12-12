use super::*;

#[cfg(unix)]
#[test]
fn failed_store_writes_retry_on_commits_without_writes() {
    const CHILD: &str = "EXACT_LINUX_STORE_RETRY_TEST";
    if std::env::var_os(CHILD).is_none() {
        let root = std::env::temp_dir().join(format!("exact-painted-retry-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tests::failed_store_writes_retry_on_commits_without_writes",
            ])
            .env(CHILD, "1")
            .env("HOME", &root)
            .env("XDG_DATA_HOME", &root)
            .env_remove("EXACT_AGENT")
            .env_remove("EXACT_STORE")
            .output()
            .unwrap();
        std::fs::remove_dir_all(root).unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    struct Data;
    impl DataSource for Data {
        fn app_id(&self) -> &str {
            "test.exact.retry"
        }
        fn query(
            &mut self,
            _: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            unreachable!()
        }
        fn answer(
            &mut self,
            store: &mut exact_runner::Store,
            _: &str,
            args: &[exact_plan::Value],
        ) -> Result<exact_runner::Answer, exact_runner::DataError> {
            let value = args[0].as_str().unwrap();
            if value.is_empty() {
                store.forget("token")?;
            } else {
                store.set("token", value)?;
            }
            Ok(exact_runner::Answer::Now(exact_plan::Value::str(value)))
        }
        fn grants(&self) -> &'static str {
            "secret.keep token\n"
        }
    }
    let plan = contract::compile(
        r#"component App
  mutation saved as shape string
  action first
    send saved = keep("first")
  action second
    send saved = keep("second")
  action third
    send saved = keep("third")
  action forget
    send saved = keep("")
  view
    column
      button testId="first" press=first
        text "first"
      button testId="second" press=second
        text "second"
      button testId="third" press=third
        text "third"
      button testId="forget" press=forget
        text "forget"
"#,
    )
    .unwrap();
    let (mut host, error) = Host::boot(
        &plan.encode(),
        Data,
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        400.,
        300.,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let root = crate::picker::secret_root(Data.app_id()).unwrap().unwrap();
    let file = root.join("secrets/token");
    std::fs::create_dir_all(&file).unwrap();
    let press = |host: &mut Host<Data>, name: &str| {
        let key = host.kernel().find_by_test_id(name)[0];
        let id = host.kernel().node_by_key(key).unwrap().id;
        assert!(host.dispatch_at(id, Event::Press, 0.).is_none());
    };
    // A commit hands its writes to the store's thread (`store_writer.rs`): each step waits for them to be
    // written, and a commit after it logs what failed.
    let step = |host: &mut Host<Data>, at: f64| {
        host.advance(at);
        assert!(drain_store_writes(std::time::Duration::from_secs(10)));
        host.advance(at + 0.25);
        // (That commit's own retry written too, before the test moves the files or the environment.)
        assert!(drain_store_writes(std::time::Duration::from_secs(10)));
    };
    let warnings = |host: &Host<Data>| {
        exact_runner::agent::logs(host.runner(), 0)
            .to_string()
            .matches("store token failed:")
            .count()
    };
    press(&mut host, "first");
    step(&mut host, 1.);
    step(&mut host, 2.);
    assert_eq!(warnings(&host), 1);
    std::fs::remove_dir(&file).unwrap();
    step(&mut host, 3.);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "first");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    press(&mut host, "second");
    step(&mut host, 4.);
    assert_eq!(warnings(&host), 2);
    press(&mut host, "third");
    step(&mut host, 5.);
    assert_eq!(warnings(&host), 3);
    std::fs::remove_dir(&file).unwrap();
    step(&mut host, 6.);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "third");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    press(&mut host, "first");
    press(&mut host, "forget");
    step(&mut host, 7.);
    assert_eq!(warnings(&host), 5);
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, "old").unwrap();
    step(&mut host, 8.);
    assert!(!file.exists());
    let home = std::env::var_os("HOME").unwrap();
    std::env::remove_var("HOME");
    press(&mut host, "second");
    step(&mut host, 9.);
    assert_eq!(warnings(&host), 6);
    std::env::set_var("HOME", home);
    step(&mut host, 10.);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
    std::env::set_var("EXACT_AGENT", "1");
    std::env::remove_var("EXACT_AGENT_STORAGE");
    press(&mut host, "third");
    step(&mut host, 11.);
    assert_eq!(warnings(&host), 6);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
}

#[cfg(windows)]
#[test]
fn windows_persists_state_and_kept_answers_outside_the_agent_without_plaintext_secrets() {
    const CHILD: &str = "EXACT_WINDOWS_PERSISTED_STATE_TEST";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tests::windows_persists_state_and_kept_answers_outside_the_agent_without_plaintext_secrets",
            ])
            .env(CHILD, "1")
            .env_remove("EXACT_AGENT")
            .env_remove("EXACT_AGENT_STORAGE")
            .env_remove("EXACT_AGENT_STORAGE_FRESH")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let app = format!("test.exact.windows-state-{}", std::process::id());
    let roots = crate::picker::app_dirs(&app).unwrap().unwrap().0;
    let root = roots[0].parent().unwrap();
    assert_eq!(root.file_name().unwrap().to_str(), Some(app.as_str()));
    assert!(!root.exists(), "test needs a new app identity");
    let write = |name: &str, value: Option<&str>| exact_runner::StoreWrite {
        durable: false,
        name: name.into(),
        value: value.map(|v| v.as_bytes().to_vec()),
    };
    let result = std::panic::catch_unwind(|| {
        assert!(crate::picker::secret_root(&app).unwrap().is_none());
        let mut writes = StoreWrites::default();
        assert!(writes
            .flush(
                &app,
                &[
                    write("exact.state.drafts", Some("[\"channel\\tdraft\"]")),
                    write("exact.kept.messages", Some("[]")),
                    write("account.token", Some("test token must not reach disk")),
                ]
            )
            .is_empty());
        let snapshot = store_snapshot(&app, false);
        assert!(
            snapshot.contains(&(
                "exact.state.drafts".into(),
                b"[\"channel\\tdraft\"]".to_vec()
            )),
            "{snapshot:?}"
        );
        assert!(
            snapshot.contains(&("exact.kept.messages".into(), b"[]".to_vec())),
            "{snapshot:?}"
        );
        assert!(!snapshot.iter().any(|(name, _)| name == "account.token"));
        assert!(!root.join("secrets").exists());
        let secret_files = ibex2::secrets::FileStore::new(root.join("secrets"));
        ibex2::secrets::SecretStore::set(&secret_files, "account.token", "test-only old file")
            .unwrap();
        assert!(
            !store_snapshot(&app, false)
                .iter()
                .any(|(name, _)| name == "account.token"),
            "ordinary state storage must not enable reading plaintext secrets"
        );
        assert!(store_snapshot(&app, true).is_empty());
        assert!(writes
            .flush(
                &app,
                &[
                    write("exact.state.drafts", None),
                    write("exact.kept.messages", None),
                ]
            )
            .is_empty());
        assert!(store_snapshot(&app, false).is_empty());
        std::env::set_var("EXACT_AGENT", "1");
        assert!(writes
            .flush(&app, &[write("exact.state.drafts", Some("[]"))])
            .is_empty());
        std::env::remove_var("EXACT_AGENT");
        assert!(
            store_snapshot(&app, false).is_empty(),
            "a nameless drive has no storage"
        );
    });
    if root.exists() {
        std::fs::remove_dir_all(root).unwrap();
    }
    if let Err(error) = result {
        std::panic::resume_unwind(error);
    }
}

/// A named agent drive keeps `secret.keep` in its scratch tree, and a
/// fresh launch reads nothing back (platformer R10). A child, so the
/// environment stays off this process.
#[test]
fn named_agent_storage_keeps_a_secret_across_a_relaunch() {
    const CHILD: &str = "EXACT_LINUX_SECRET_KEEP_TEST";
    if std::env::var_os(CHILD).is_none() {
        let home =
            std::env::temp_dir().join(format!("exact-painted-secrets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tests::named_agent_storage_keeps_a_secret_across_a_relaunch",
            ])
            .env(CHILD, "1")
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", &home)
            .env("EXACT_AGENT", "1")
            .env("EXACT_AGENT_STORAGE", "s1")
            .env_remove("EXACT_AGENT_STORAGE_FRESH")
            .env_remove("EXACT_STORE")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&home);
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let app = "test.exact.keep";
    let write = |name: &str, value: Option<&str>| exact_runner::StoreWrite {
        durable: false,
        name: name.into(),
        value: value.map(|v| v.as_bytes().to_vec()),
    };
    assert!(StoreWrites::default()
        .flush(app, &[write("platformer.best", Some("22050"))])
        .is_empty());
    assert!(StoreWrites::default()
        .flush(app, &[write("exact.kept.score", Some("9"))])
        .is_empty());
    // A persisted state (LLP 1116 D5) is a preference in its own kv scope.
    let tip = write("exact.state.tipPercent", Some("22"));
    assert!(StoreWrites::default().flush(app, &[tip]).is_empty());
    let again = store_snapshot(app, false);
    assert!(
        again.contains(&("exact.state.tipPercent".into(), "22".into())),
        "{again:?}"
    );
    let secrets = crate::picker::secret_root(app)
        .unwrap()
        .unwrap()
        .join("secrets");
    assert!(
        !secrets.join("exact.state.tipPercent").exists(),
        "never a secret"
    );
    assert!(
        again.contains(&("platformer.best".into(), "22050".into())),
        "{again:?}"
    );
    assert!(
        again.contains(&("exact.kept.score".into(), "9".into())),
        "{again:?}"
    );
    let file = crate::picker::secret_root(app)
        .unwrap()
        .unwrap()
        .join("secrets")
        .join("platformer.best");
    assert!(file.is_file(), "{}", file.display());
    std::env::set_var(
        "EXACT_AGENT_STORED",
        r##"[["runText","\"2:15\""],["#window.draft","\"mine\""]]"##,
    );
    // A carried reload does not wipe, even while a fresh flag is set.
    std::env::set_var("EXACT_AGENT_STORAGE_FRESH", "1");
    assert!(store_snapshot(app, true).is_empty());
    assert!(file.is_file(), "a carried reload leaves the scratch files");
    assert_eq!(
        store_snapshot(app, false),
        vec![
            ("exact.state.#window.draft".into(), br#""mine""#.to_vec()),
            ("exact.state.runText".into(), br#""2:15""#.to_vec()),
        ],
        "the first window receives both authored settings"
    );
    assert_eq!(
        store_snapshot(app, false),
        vec![("exact.state.runText".into(), br#""2:15""#.to_vec())]
    );
    assert!(!file.exists());
    // A commit after that boot outlives the activation's storage
    // configuration and a second boot here: the tree is emptied once.
    assert!(StoreWrites::default()
        .flush(app, &[write("platformer.best", Some("7"))])
        .is_empty());
    crate::picker::empty_fresh_tree(app, "").unwrap();
    assert!(store_snapshot(app, false).contains(&("platformer.best".into(), "7".into())));
    std::env::remove_var("EXACT_AGENT_STORAGE_FRESH");
    assert!(StoreWrites::default()
        .flush(app, &[write("platformer.best", Some("22050"))])
        .is_empty());
    std::env::remove_var("EXACT_AGENT_STORAGE");
    assert!(StoreWrites::default()
        .flush(app, &[write("platformer.best", Some("x"))])
        .is_empty());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "22050");
}

/// b6 review C1: a fresh drive whose scratch tree cannot be emptied boots
/// with nothing, not with the secret the last drive left. A child, as
/// above. Unix only: it makes the tree unwritable with mode bits.
#[cfg(unix)]
#[test]
fn a_fresh_tree_that_cannot_be_emptied_is_not_read() {
    const CHILD: &str = "EXACT_LINUX_FRESH_WIPE_TEST";
    if std::env::var_os(CHILD).is_none() {
        let home = std::env::temp_dir().join(format!("exact-painted-wipe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tests::a_fresh_tree_that_cannot_be_emptied_is_not_read",
            ])
            .env(CHILD, "1")
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", &home)
            .env("EXACT_AGENT", "1")
            .env("EXACT_AGENT_STORAGE", "s2")
            .env_remove("EXACT_AGENT_STORAGE_FRESH")
            .env_remove("EXACT_STORE")
            .output()
            .unwrap();
        let _ = std::process::Command::new("chmod")
            .args(["-R", "u+w"])
            .arg(&home)
            .status();
        let _ = std::fs::remove_dir_all(&home);
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let app = "test.exact.wipe";
    let write = exact_runner::StoreWrite {
        durable: false,
        name: "platformer.best".into(),
        value: Some("22050".into()),
    };
    assert!(StoreWrites::default().flush(app, &[write]).is_empty());
    let secrets = crate::picker::secret_root(app)
        .unwrap()
        .unwrap()
        .join("secrets");
    std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o555)).unwrap();
    std::env::set_var("EXACT_AGENT_STORAGE_FRESH", "1");
    assert!(
        crate::picker::empty_fresh_tree(app, "").is_err(),
        "the wipe fails"
    );
    assert!(
        store_snapshot(app, false).is_empty(),
        "nothing the last drive left"
    );
    std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// LLP 1027.007 D13: outside the agent, a secret is kept across a relaunch in
/// the app's own data root, `0600` in a `0700` directory. A child, so the
/// environment stays off this process.
#[cfg(unix)]
#[test]
fn an_app_keeps_a_secret_across_a_relaunch_outside_the_agent() {
    use std::os::unix::fs::PermissionsExt;
    const CHILD: &str = "EXACT_LINUX_SECRET_APP_TEST";
    if std::env::var_os(CHILD).is_none() {
        let home =
            std::env::temp_dir().join(format!("exact-painted-app-secrets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tests::an_app_keeps_a_secret_across_a_relaunch_outside_the_agent",
            ])
            .env(CHILD, "1")
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data-home"))
            .env("XDG_CACHE_HOME", home.join("cache-home"))
            .env_remove("EXACT_AGENT")
            .env_remove("EXACT_AGENT_STORAGE")
            .env_remove("EXACT_AGENT_STORAGE_FRESH")
            .env_remove("EXACT_STORE")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&home);
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let app = "test.exact.session";
    let write = |name: &str, value: Option<&str>| exact_runner::StoreWrite {
        durable: false,
        name: name.into(),
        value: value.map(|v| v.as_bytes().to_vec()),
    };
    assert!(StoreWrites::default()
        .flush(app, &[write("supabase.session", Some("{\"t\":1}"))])
        .is_empty());
    assert!(StoreWrites::default()
        .flush(app, &[write("exact.kept.items", Some("[]"))])
        .is_empty());
    let again = store_snapshot(app, false);
    assert!(
        again.contains(&("supabase.session".into(), "{\"t\":1}".into())),
        "{again:?}"
    );
    assert!(
        again.contains(&("exact.kept.items".into(), "[]".into())),
        "{again:?}"
    );
    let root = crate::picker::secret_root(app).unwrap().unwrap();
    let data_home = std::path::PathBuf::from(std::env::var_os("XDG_DATA_HOME").unwrap());
    assert_eq!(
        root,
        data_home.join("exact").join(app),
        "the app's own data root"
    );
    let file = root.join("secrets").join("supabase.session");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "the file is the user's alone");
    let dir = std::fs::metadata(root.join("secrets"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir, 0o700, "so is the directory");
    assert!(StoreWrites::default()
        .flush(app, &[write("supabase.session", None)])
        .is_empty());
    assert!(!store_snapshot(app, false)
        .iter()
        .any(|(name, _)| name == "supabase.session"));
}

/// Set positions and real-table row numbers boot on painted hosts; box-built
/// grid row numbers are still refused by name, as the bake refuses them
/// (LLP 1166.001 D3).
#[test]
fn a_written_aria_number_is_refused_at_boot() {
    let native = contract::compile(
        "component A\n  view\n    column\n      table aria-rowcount=100\n        tr aria-rowindex=40\n          td\n            text \"Row 40\"\n      column role=\"listbox\" aria-label=\"Fruits\"\n        text \"Apple\" role=\"option\" aria-posinset=4 aria-setsize=10\n",
    )
    .unwrap()
    .encode();
    assert!(Host::boot(
        &native,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        200.,
    )
    .is_ok());

    let grid = contract::compile(
        "component A\n  view\n    column role=\"grid\" aria-rowcount=100\n      row role=\"row\" aria-rowindex=4\n        text \"Cell\" role=\"gridcell\"\n",
    )
    .unwrap()
    .encode();
    let refused = Host::boot(
        &grid,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        200.,
    )
    .map(|_| ());
    let host = std::env::consts::OS;
    let says = format!("`aria-rowcount`, `aria-rowindex` are unavailable on the {host} host: a native host presents only a real `table`");
    assert!(
        matches!(&refused, Err(HostError::Unsupported(why)) if why.starts_with(&says)),
        "{refused:?}"
    );
}

#[test]
fn select_and_input_control_size_boot_on_painted_hosts_alongside_buttons_and_segments() {
    let src = r##"component A
  state n = 1
  view
    column
      select -exact-control-size="small"
        option "One"
      input -exact-control-size="mini" value=""
      input type=(true ? "text" : "color") -exact-control-size="small" value=""
      input type="color" value="#000000" -exact-control-size=(range(n).length > 0 ? "unset" : "unset")
      input type="search" -exact-control-size="large" value=""
      input type="checkbox" -exact-control-size="small" checked=false aria-label="Check"
      input type="range" -exact-control-size="small" value=50 min=0 max=100 aria-label="Range"
      button "Go" appearance="auto" -exact-control-size="small"
      row role="tablist" -exact-control-size="large"
        button role="tab" "A"
      list appearance="auto"
        section
          row
            text "Wi-Fi"
            input type="checkbox" switch checked=false aria-label="Wi-Fi"
"##;
    let bytes = contract::compile(src).unwrap().encode();
    assert!(crate::Host::boot(
        &bytes,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        200.,
    )
    .is_ok());

    // Painted hosts present no native color well, so `-exact-control-size` on
    // `input type="color"` is refused at boot.
    let color_bytes = contract::compile(
        "component A\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=\"small\"\n",
    )
    .unwrap()
    .encode();
    let refused = crate::Host::boot(
        &color_bytes,
        (),
        Box::new(exact_kernel::MonospaceMeasurer::default()),
        300.,
        200.,
    )
    .map(|_| ());
    assert!(
        matches!(&refused, Err(crate::HostError::Unsupported(why))
            if why.contains("-exact-control-size") && why.contains("color") && why.contains("painted hosts")),
        "{refused:?}"
    );
}

#[cfg(unix)]
#[test]
fn persisted_state_is_absent_until_changed_and_forget_removes_it() {
    const CHILD: &str = "EXACT_PAINTED_PERSIST_FORGET_TEST";
    if std::env::var_os(CHILD).is_none() {
        let home =
            std::env::temp_dir().join(format!("exact-painted-persist-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tests::persisted_state_is_absent_until_changed_and_forget_removes_it",
            ])
            .env(CHILD, "1")
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data-home"))
            .env("XDG_CACHE_HOME", home.join("cache-home"))
            .env_remove("EXACT_AGENT")
            .env_remove("EXACT_AGENT_STORAGE")
            .env_remove("EXACT_AGENT_STORAGE_FRESH")
            .env_remove("EXACT_STORE")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&home);
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    struct Data;
    impl DataSource for Data {
        fn app_id(&self) -> &str {
            "test.exact.persist.forget"
        }
        fn query(
            &mut self,
            _: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            unreachable!()
        }
    }
    let build = |initial: &str| {
        contract::compile(&format!(
            r#"component App
  state theme = "{initial}" persist
  state a = 1
  state b = a persist
  state n = 0
  action bump
    n = n + 1
  action dark
    theme = "dark"
  action light
    theme = "light"
  action resetTheme
    forget theme
  action bumpA
    a = a + 1
  action setB
    b = 9
  action resetB
    forget b
  view
    column
      text `${{theme}}:${{a}}:${{b}}:${{n}}` testId="out"
      button "Bump" testId="bump" press=bump
      button "Dark" testId="dark" press=dark
      button "Light" testId="light" press=light
      button "ResetTheme" testId="reset-theme" press=resetTheme
      button "BumpA" testId="bump-a" press=bumpA
      button "SetB" testId="set-b" press=setB
      button "ResetB" testId="reset-b" press=resetB
"#
        ))
        .unwrap()
        .encode()
    };
    let boot = |plan: &[u8]| {
        let (host, error) = Host::boot(
            plan,
            Data,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            400.,
            300.,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        host
    };
    let press = |host: &mut Host<Data>, id: &str| {
        let key = host.kernel().find_by_test_id(id)[0];
        let node_id = host.kernel().node_by_key(key).unwrap().id;
        assert!(host.dispatch_at(node_id, Event::Press, 0.).is_none());
        assert!(drain_store_writes(std::time::Duration::from_secs(10)));
    };
    let has = |key: &str| {
        store_snapshot(Data.app_id(), false)
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| String::from_utf8(v).unwrap())
    };
    let v1 = build("light");
    let v2 = build("system");

    // 1. Untouched persisted state stays absent on disk even after unrelated commits and `a` changing.
    let mut host = boot(&v1);
    press(&mut host, "bump");
    press(&mut host, "bump-a");
    assert_eq!(
        host.runner().slot("theme"),
        Some(&exact_plan::Value::str("light"))
    );
    assert_eq!(
        host.runner().slot("a"),
        Some(&exact_plan::Value::Number(2.0))
    );
    assert_eq!(
        host.runner().slot("b"),
        Some(&exact_plan::Value::Number(1.0))
    );
    assert_eq!(has("exact.state.theme"), None);
    assert_eq!(has("exact.state.b"), None);

    // 2. Change, quit, launch: restored. Return to initial, quit, launch v2: chosen value wins.
    press(&mut host, "dark");
    assert_eq!(has("exact.state.theme").as_deref(), Some("\"dark\""));
    drop(host);
    let mut host = boot(&v1);
    assert_eq!(
        host.runner().slot("theme"),
        Some(&exact_plan::Value::str("dark"))
    );
    press(&mut host, "light");
    assert_eq!(has("exact.state.theme").as_deref(), Some("\"light\""));
    drop(host);
    let mut host = boot(&v2);
    assert_eq!(
        host.runner().slot("theme"),
        Some(&exact_plan::Value::str("light")),
        "returning to the old initializer is a choice that beats a newer initializer"
    );

    // 3. `forget` removes the key from the kv store and restores the captured initial value.
    press(&mut host, "reset-theme");
    assert_eq!(
        host.runner().slot("theme"),
        Some(&exact_plan::Value::str("system"))
    );
    assert_eq!(has("exact.state.theme"), None);

    // 4. `state b = a persist` captures `1` at boot; after `a` changes to `2`, `forget b` restores `1`.
    press(&mut host, "bump-a");
    press(&mut host, "set-b");
    assert_eq!(has("exact.state.b").as_deref(), Some("9"));
    press(&mut host, "reset-b");
    assert_eq!(
        host.runner().slot("b"),
        Some(&exact_plan::Value::Number(1.0))
    );
    assert_eq!(has("exact.state.b"), None);
}
