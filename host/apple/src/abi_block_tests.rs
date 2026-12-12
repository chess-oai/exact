use super::*;

#[test]
fn block_axis_records_distinguish_size_maximum_and_route_fitting() {
    use exact_kernel::{BlockAxis, HostBlock};
    let plan = contract::compile(
        "component Page\n  view\n    column\n      box testId=\"route\" width=480 height=300\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, StorageModule::default(), Hooks::none(), 800.0, 600.0);
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    let id = k.node_by_key(k.find_by_test_id("route")[0]).unwrap().id;
    for (width, height, expected, size) in [
        (
            2.0_f32,
            2.0_f32,
            HostBlock {
                tactic: Default::default(),
                width: BlockAxis::Fit(400.0),
                height: BlockAxis::Fit(200.0),
            },
            (480.0, 300.0),
        ),
        (
            1.0,
            1.0,
            HostBlock {
                tactic: Default::default(),
                width: BlockAxis::AtMost(400.0),
                height: BlockAxis::AtMost(200.0),
            },
            (400.0, 200.0),
        ),
        (
            2.0,
            1.0,
            HostBlock {
                tactic: Default::default(),
                width: BlockAxis::Fit(400.0),
                height: BlockAxis::AtMost(200.0),
            },
            (480.0, 200.0),
        ),
        (
            0.0,
            0.0,
            HostBlock {
                tactic: Default::default(),
                width: BlockAxis::Is(400.0),
                height: BlockAxis::Is(200.0),
            },
            (400.0, 200.0),
        ),
    ] {
        let bytes: Vec<_> = [
            id,
            4,
            400.0_f32.to_bits(),
            200.0_f32.to_bits(),
            width.to_bits(),
            height.to_bits(),
            228,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
        bridge.input_write(&bytes);
        let len = bridge.covers(bytes.len());
        let batch = std::str::from_utf8(bridge.output_bytes(len as usize)).unwrap();
        assert!(batch.contains("\"error\":null"), "{batch}");
        let k = bridge.host.as_ref().unwrap().runner().kernel();
        assert_eq!(k.host_block(id), Some(expected));
        assert_eq!(k.host_block_size(id), Some(size));
    }
}

#[test]
fn a_blocks_tactic_reaches_the_trial_and_the_layout_through_the_abi() {
    let plan = contract::compile(
        "component Page\n  view\n    column\n      box testId=\"pop\" popover=\"manual\" width=60 height=180 margin-top=4 margin-right=\"5%\" margin-bottom=8 margin-left=\"10%\"\n",
    ).unwrap().encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, StorageModule::default(), Hooks::none(), 400.0, 600.0);
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    let id = k.node_by_key(k.find_by_test_id("pop")[0]).unwrap().id;
    // flip-start: left, bottom, right, top become top, right, bottom, left.
    let tactic = 3 | (2 << 2) | (1 << 4);
    assert_eq!(bridge.measure_block(id, [260.0, 100.0], [3, 3], tactic), 32);
    let measured: Vec<_> = bridge
        .output
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    assert_eq!(&measured[2..], &[180.0, 60.0, 26.0, 8.0, 13.0, 4.0]);
    let record = |tactic| {
        [
            id,
            4,
            260.0_f32.to_bits(),
            100.0_f32.to_bits(),
            3.0_f32.to_bits(),
            3.0_f32.to_bits(),
            tactic,
        ]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>()
    };
    let bytes = record(tactic);
    bridge.input_write(&bytes);
    bridge.covers(bytes.len());
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    let frame = k.node(id).unwrap().frame;
    assert_eq!(
        (frame.x, frame.y, frame.width, frame.height),
        (4.0, 26.0, 180.0, 60.0)
    );
    assert_eq!(k.host_block_size(id), Some((measured[0], measured[1])));
    let held = k.host_block(id);
    for invalid in [0, 256, u32::MAX] {
        assert_eq!(bridge.measure_block(id, [260.0, 100.0], [3, 3], invalid), 0);
        let bytes = record(invalid);
        bridge.input_write(&bytes);
        bridge.covers(bytes.len());
        assert!(String::from_utf8_lossy(&bridge.output).contains("invalid try tactic"));
        assert_eq!(
            bridge
                .host
                .as_ref()
                .unwrap()
                .runner()
                .kernel()
                .host_block(id),
            held
        );
    }
}

#[path = "abi_owner_update_tests.rs"]
mod owner_update;

#[test]
fn a_split_says_how_each_block_shows_against_its_stacks_top() {
    use exact_kernel::BlockShown;
    let plan = contract::compile(
        "component Page\n  view\n    column\n      box testId=\"route\" width=480 height=300\n      box testId=\"loose\" width=10 height=10\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, StorageModule::default(), Hooks::none(), 800.0, 600.0);
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    let id = |test_id: &str| k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
    let (route, loose) = (id("route"), id("loose"));
    let send = |bridge: &mut Bridge<StorageModule>, words: Vec<u32>| {
        let bytes: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        bridge.input_write(&bytes);
        let len = bridge.covers(bytes.len());
        let batch = std::str::from_utf8(bridge.output_bytes(len as usize)).unwrap();
        assert!(batch.contains("\"error\":null"), "{batch}");
    };
    // A block first, as a split's column gives its route one
    let size = |v: f32| v.to_bits();
    send(
        &mut bridge,
        vec![
            route,
            4,
            size(400.0),
            size(200.0),
            size(0.0),
            size(0.0),
            228,
        ],
    );
    let shown = |bridge: &Bridge<StorageModule>, view| {
        bridge
            .host
            .as_ref()
            .unwrap()
            .runner()
            .kernel()
            .host_block_shown(view)
    };
    assert_eq!(shown(&bridge, route), BlockShown::InStack);
    for (float, expected) in [
        (1.0_f32, BlockShown::Beside),
        (2.0, BlockShown::Under),
        (3.0, BlockShown::Hidden),
        (0.0, BlockShown::InStack),
    ] {
        send(&mut bridge, vec![route, 23, size(float), 0, 0, 0]);
        assert_eq!(shown(&bridge, route), expected, "{float}");
    }
    // A box with no block takes what is said of it too: a native search's results cover an in-flow subtree that
    // has no block of its own, which goes inactive meanwhile
    send(&mut bridge, vec![loose, 23, size(1.0), 0, 0, 0]);
    assert_eq!(shown(&bridge, loose), BlockShown::Beside);
    send(&mut bridge, vec![loose, 23, size(0.0), 0, 0, 0]);
    assert_eq!(shown(&bridge, loose), BlockShown::InStack);
}

/// Record kind 30 is the room a native bar keeps in place of a box
/// (`HostCover::Room`), not a grouped list's margins, which are kind 31: a
/// room sent beside a list's margins is the bar's cover and gives the list none.
#[test]
fn a_bars_room_is_not_a_grouped_lists_margins() {
    use exact_kernel::HostCover;
    let plan = contract::compile(
        "component Page\n  view\n    column\n      box testId=\"bar\" width=480 height=40\n      box testId=\"list\" width=480 height=300\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, StorageModule::default(), Hooks::none(), 800.0, 600.0);
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    let id = |test_id: &str| k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
    let (bar, list) = (id("bar"), id("list"));
    let f = |v: f32| v.to_bits();
    let room = [bar, 30, f(49.0), 0, 0, 0];
    let margins = [list, 31, f(16.0), f(20.0), f(20.0), f(448.0)];
    let bytes: Vec<_> = room
        .into_iter()
        .chain(margins)
        .flat_map(u32::to_le_bytes)
        .collect();
    bridge.input_write(&bytes);
    let len = bridge.covers(bytes.len());
    let batch = std::str::from_utf8(bridge.output_bytes(len as usize)).unwrap();
    assert!(batch.contains("\"error\":null"), "{batch}");
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    let cover = |view| {
        k.arena()
            .slot_of(view)
            .and_then(|slot| k.arena().cover(slot))
    };
    assert_eq!(cover(bar), Some(HostCover::Room(49.0)));
    assert_eq!(cover(list), None, "a list's margins are no cover");
}

/// LLP 1141.004 D3: a block the host says is a navigation bar's item
/// (record kind 27) is a readout in the bar's type, and the host sends its
/// subtree's rows again when that changes, outside any commit.
#[test]
fn a_bar_item_is_sent_again_in_the_bars_type() {
    let plan = contract::compile(
        "component Page\n  view\n    column font-size=30\n      header testId=\"head\"\n        row role=\"status\" testId=\"readout\"\n          text \"Updating\" testId=\"word\"\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, StorageModule::default(), Hooks::none(), 400.0, 600.0);
    let host = bridge.host.as_mut().unwrap();
    let mut env = host.runner().kernel().env();
    env.bar_item_font = Some(exact_kernel::ControlFont {
        family: "system-ui".into(),
        family_id: 0,
        size: 17.0,
        weight: 500,
        style: exact_kernel::FontStyle::Normal,
    });
    host.runner_mut().kernel_mut().set_env(env).unwrap();
    let k = host.runner().kernel();
    let id = |test_id: &str| k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
    let (head, readout, word) = (id("head"), id("readout"), id("word"));
    let send = |bridge: &mut Bridge<StorageModule>, words: Vec<u32>| -> String {
        let bytes: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        bridge.input_write(&bytes);
        let len = bridge.covers(bytes.len());
        let batch = std::str::from_utf8(bridge.output_bytes(len as usize))
            .unwrap()
            .to_owned();
        assert!(batch.contains("\"error\":null"), "{batch}");
        batch
    };
    let f = |v: f32| v.to_bits();
    let block = vec![readout, 4, f(300.0), f(44.0), f(1.0), f(1.0), 228];
    let given = send(&mut bridge, [vec![head, 26, 0, 0, 0, 0], block].concat());
    assert!(
        !given.contains("\"font_size\":17"),
        "a block alone is no bar item: {given}"
    );
    let item = send(&mut bridge, vec![readout, 27, f(1.0), 0, 0, 0]);
    let sent = |batch: &str, size: &str| {
        batch.split("{\"op\"").any(|op| {
            op.contains(&format!("\"id\":{word},")) && op.contains(&format!("\"font_size\":{size}"))
        })
    };
    assert!(
        sent(&item, "17"),
        "the word is sent in the bar's size: {item}"
    );
    let page = send(&mut bridge, vec![readout, 27, f(0.0), 0, 0, 0]);
    assert!(
        sent(&page, "30"),
        "and in the page's once it is no item: {page}"
    );
}

#[test]
fn a_batch_carries_owner_cleared_and_withdraws_it_with_its_block() {
    use exact_kernel::OwnerUpdate;
    let plan = contract::compile(
        "component Page\n  state mode = 0\n  action step\n    mode = mode + 1\n  view\n    main width=\"100%\" height=\"100%\"\n      column navigationKey=\"home\" testId=\"route\" navigationBar=(mode == 1 ? \"transparent\" : \"auto\") -exact-safe-area-ignore=(mode == 2 ? \"container top\" : \"none\") margin-left=80 width=310 height=\"100%\"\n        button testId=\"step\" aria-label=\"Step\" press=step height=40\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.set_launch_modes(2);
    bridge.boot(&plan, StorageModule::default(), Hooks::none(), 390.0, 844.0);
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    let id = |test_id: &str| k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
    let (route, step) = (id("route"), id("step"));
    let cleared_ops = |batch: &str| -> Vec<serde_json::Value> {
        let batch: serde_json::Value = serde_json::from_str(batch).unwrap();
        assert!(batch["error"].is_null(), "{batch}");
        let ops = batch["ops"].as_array().cloned().unwrap_or_default();
        ops.into_iter()
            .filter(|op| op["op"] == "ownerCleared")
            .collect()
    };
    let send = |bridge: &mut Bridge<StorageModule>, bytes: &[u8]| -> String {
        bridge.input_write(bytes);
        let len = bridge.covers(bytes.len());
        String::from_utf8_lossy(bridge.output_bytes(len as usize)).into_owned()
    };
    let block: Vec<u8> = [
        route,
        4,
        390.0_f32.to_bits(),
        844.0_f32.to_bits(),
        0,
        0,
        228,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let update = OwnerUpdate {
        band: Some([98.0, 20.0, 34.0, 16.0]),
        ..OwnerUpdate::default()
    }
    .encode();
    let mut record: Vec<u8> = [route, 21, update.len() as u32]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    record.extend(&update);

    // Block + band emits `ownerCleared` from allocation edges (independent of route's 80pt left margin).
    let first = send(&mut bridge, &[block, record.clone()].concat());
    assert_eq!(
        cleared_ops(&first),
        vec![serde_json::json!({"op": "ownerCleared", "id": route, "cleared": [98, 20, 34, 16]})]
    );
    // Identical update again skips duplicate emission.
    assert!(cleared_ops(&send(&mut bridge, &record)).is_empty());

    // Mode 1: `navigationBar="transparent"` updates `ownerCleared` top to 0.
    let len = bridge.dispatch(step, 0, 0, 0.0);
    let mode1 = String::from_utf8_lossy(bridge.output_bytes(len as usize)).into_owned();
    assert_eq!(
        cleared_ops(&mode1),
        vec![serde_json::json!({"op": "ownerCleared", "id": route, "cleared": [0, 20, 34, 16]})]
    );

    // Mode 2: back to `"auto"` bar with `-exact-safe-area-ignore="container top"` keeps top at 0 (no redundant op).
    let len = bridge.dispatch(step, 0, 0, 0.0);
    let mode2 = String::from_utf8_lossy(bridge.output_bytes(len as usize)).into_owned();
    assert!(cleared_ops(&mode2).is_empty(), "{mode2}");

    // Mode 3: neither transparent nor ignored restores full top clearance `[98, 20, 34, 16]`.
    let len = bridge.dispatch(step, 0, 0, 0.0);
    let mode3 = String::from_utf8_lossy(bridge.output_bytes(len as usize)).into_owned();
    assert_eq!(
        cleared_ops(&mode3),
        vec![serde_json::json!({"op": "ownerCleared", "id": route, "cleared": [98, 20, 34, 16]})]
    );

    // Taking the block back withdraws `ownerCleared`.
    let none: Vec<u8> = [route, 5, 0, 0, 0, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    assert_eq!(
        cleared_ops(&send(&mut bridge, &none)),
        vec![serde_json::json!({"op": "ownerCleared", "id": route})]
    );
}

#[test]
fn session_keyboard_resizes_an_open_top_layer_dialog_through_the_apple_bridge() {
    use exact_kernel::{Keyboard, KeyboardPolicy, KeyboardReport, SessionUpdate};

    let plan = contract::compile(
        r#"component Page
  view
    main width="100%" height="100%"
      dialog id="sheet" testId="sheet" margin=0 width="100%" height="100%" max-width="100%" max-height="100%" box-sizing="border-box" background-color="transparent" border-width=0 display="flex" flex-direction="column"
        box flex=1
        box testId="card" height=100
"#,
    )
    .unwrap()
    .encode();

    let mut bridge = Bridge::new();
    bridge.boot(&plan, StorageModule::default(), Hooks::none(), 390.0, 844.0);
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    let id = |test_id: &str| k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
    let (sheet, card) = (id("sheet"), id("card"));

    let send = |bridge: &mut Bridge<StorageModule>, bytes: &[u8]| -> serde_json::Value {
        bridge.input_write(bytes);
        let len = bridge.covers(bytes.len());
        let batch: serde_json::Value =
            serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
        assert!(batch["error"].is_null(), "{batch}");
        batch
    };
    let session = |update: &SessionUpdate| -> Vec<u8> {
        let bytes = update.encode();
        let mut framed: Vec<u8> = [0, 29, bytes.len() as u32]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        framed.extend(bytes);
        framed
    };
    let frame_of = |batch: &serde_json::Value, view: u32| -> Option<(f64, f64)> {
        batch["ops"]
            .as_array()?
            .iter()
            .find(|op| op["op"] == "frame" && op["id"] == view)
            .and_then(|op| Some((op["y"].as_f64()?, op["h"].as_f64()?)))
    };

    // Ensure the top-layer dialog is measured and starts at full viewport height (844pt).
    let _ = bridge
        .host
        .as_mut()
        .unwrap()
        .runner_mut()
        .kernel_mut()
        .measure_dialog(sheet, true);
    let _ = send(
        &mut bridge,
        &session(&SessionUpdate {
            keyboard: KeyboardReport::Dismissed,
            keyboard_policy: Some(KeyboardPolicy::ResizesContent),
            ..Default::default()
        }),
    );
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    assert_eq!(k.node(sheet).unwrap().frame.height, 844.0);
    assert_eq!(k.node(card).unwrap().frame.y, 744.0);

    // Docked software keyboard under `resizes-content`: dialog shrinks to 544pt and card lifts to y=444.
    let docked = Keyboard {
        frame: [0.0, 544.0, 390.0, 300.0],
        docked: true,
    };
    let shown = send(
        &mut bridge,
        &session(&SessionUpdate {
            keyboard: KeyboardReport::Shown(docked),
            keyboard_policy: Some(KeyboardPolicy::ResizesContent),
            ..Default::default()
        }),
    );
    assert_eq!(frame_of(&shown, sheet), Some((0.0, 544.0)));
    assert_eq!(frame_of(&shown, card), Some((444.0, 100.0)));

    // Switching to `overlays-content` restores 844pt while keyboard stays shown.
    let overlays = send(
        &mut bridge,
        &session(&SessionUpdate {
            keyboard: KeyboardReport::Shown(docked),
            keyboard_policy: Some(KeyboardPolicy::OverlaysContent),
            ..Default::default()
        }),
    );
    assert_eq!(frame_of(&overlays, sheet), Some((0.0, 844.0)));
    assert_eq!(frame_of(&overlays, card), Some((744.0, 100.0)));

    // Back to `resizes-content`, then dismissing the keyboard restores 844pt cleanly.
    let resized = send(
        &mut bridge,
        &session(&SessionUpdate {
            keyboard: KeyboardReport::Shown(docked),
            keyboard_policy: Some(KeyboardPolicy::ResizesContent),
            ..Default::default()
        }),
    );
    assert_eq!(frame_of(&resized, sheet), Some((0.0, 544.0)));
    let hidden = send(
        &mut bridge,
        &session(&SessionUpdate {
            keyboard: KeyboardReport::Dismissed,
            keyboard_policy: Some(KeyboardPolicy::ResizesContent),
            ..Default::default()
        }),
    );
    assert_eq!(frame_of(&hidden, sheet), Some((0.0, 844.0)));
    assert_eq!(frame_of(&hidden, card), Some((744.0, 100.0)));
}

#[test]
fn anchor_popover_bridge_places_flips_and_retains_inset_block() {
    let source = r#"
component App
  view
    column width="100%" height="100%"
      column id="card" testId="card" popover="auto" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" height=80 margin-top=6 position-try-fallbacks="flip-block"
        box height=40
      column id="dual" testId="dual" popover="auto" padding=0 border-width=0 left=14 right=14 top="anchor(bottom)" bottom=14 justify-content="flex-end"
        box testId="foot" height=24 flex-shrink=0
"#;
    let plan = contract::compile(source).unwrap().encode();
    let mut bridge = Bridge::new();
    let boot = bridge.boot(&plan, StorageModule::default(), Hooks::none(), 400.0, 600.0);
    let boot_batch: serde_json::Value =
        serde_json::from_slice(bridge.output_bytes(boot as usize)).unwrap();
    assert!(boot_batch["error"].is_null(), "{boot_batch}");
    let find = |b: &Bridge<StorageModule>, tid: &str| {
        let k = b.host.as_ref().unwrap().runner().kernel();
        k.node_by_key(k.find_by_test_id(tid)[0]).unwrap().id
    };
    let card = find(&bridge, "card");
    let dual = find(&bridge, "dual");
    let foot = find(&bridge, "foot");

    let place = |b: &mut Bridge<StorageModule>,
                 view: u32,
                 src: Option<(f32, f32, f32, f32)>,
                 vp: (f32, f32),
                 flipped: bool| {
        let mut payload = Vec::with_capacity(32);
        let (has, sx, sy, sw, sh) = src.map_or((0u32, 0.0, 0.0, 0.0, 0.0), |(x, y, w, h)| {
            (1u32, x, y, w, h)
        });
        for w in [
            has,
            sx.to_bits(),
            sy.to_bits(),
            sw.to_bits(),
            sh.to_bits(),
            vp.0.to_bits(),
            vp.1.to_bits(),
            u32::from(flipped),
        ] {
            payload.extend_from_slice(&w.to_le_bytes());
        }
        b.input_write(&payload);
        let n = b.measure_block(view, [0.0, 0.0], [8, payload.len() as u32], 0);
        assert_eq!(n, 44);
        let out = b.output_bytes(44);
        let u = |i: usize| u32::from_le_bytes(out[4 * i..4 * i + 4].try_into().unwrap());
        let f = |i: usize| f32::from_bits(u(i));
        (
            [f(0), f(1), f(2), f(3)],
            (f(4), u(5)),
            (f(6), f(7), u(8)),
            u(9),
            u(10) != 0,
        )
    };

    // Single inset below source (y=260+20+6=286, w=372, h=80, Region height policy=3).
    let (rect, bw, bh, tactic, flipped) = place(
        &mut bridge,
        card,
        Some((100.0, 260.0, 40.0, 20.0)),
        (400.0, 600.0),
        false,
    );
    assert_eq!(rect, [14.0, 286.0, 372.0, 80.0]);
    assert_eq!(bw, (400.0, 2));
    assert_eq!(bh, (600.0, 0.0, 3));
    assert_eq!(tactic, 228);
    assert!(!flipped);

    // Near bottom edge: flips above source (y=540-6-80=454) with flip-block tactic (230).
    let (rect, _, _, tactic, flipped) = place(
        &mut bridge,
        card,
        Some((100.0, 540.0, 40.0, 20.0)),
        (400.0, 600.0),
        false,
    );
    assert_eq!(rect, [14.0, 454.0, 372.0, 80.0]);
    assert_eq!(tactic, 2 | (1 << 2) | (0 << 4) | (3 << 6));
    assert!(flipped);

    // Unanchored fallback: top becomes auto -> y=6 (margin-top), x=14, w=372, h=80.
    let (rect, _, _, _, flipped) = place(&mut bridge, card, None, (400.0, 600.0), false);
    assert_eq!(rect, [14.0, 6.0, 372.0, 80.0]);
    assert!(!flipped);

    // Dual block insets: room = 600 - 280 - 14 = 306, height policy = 7 (Inset).
    let (rect, bw, bh, tactic, flipped) = place(
        &mut bridge,
        dual,
        Some((100.0, 260.0, 40.0, 20.0)),
        (400.0, 600.0),
        false,
    );
    assert_eq!(rect, [14.0, 280.0, 372.0, 306.0]);
    assert_eq!(bw, (400.0, 2));
    assert_eq!(bh, (600.0, 306.0, 7));
    assert!(!flipped);

    // Retain BlockAxis::Inset via exact_host_covers record kind 35 and verify child lays out at bottom.
    let mut rec = Vec::with_capacity(36);
    for w in [
        dual,
        35u32,
        bw.0.to_bits(),
        bh.0.to_bits(),
        bh.1.to_bits(),
        (bw.1 as f32).to_bits(),
        (bh.2 as f32).to_bits(),
        tactic,
        0u32,
    ] {
        rec.extend_from_slice(&w.to_le_bytes());
    }
    bridge.input_write(&rec);
    let len = bridge.covers(rec.len());
    let batch: serde_json::Value =
        serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
    assert!(batch["error"].is_null(), "{batch}");
    let k = bridge.host.as_ref().unwrap().runner().kernel();
    assert_eq!(k.node(dual).unwrap().frame.height, 306.0);
    assert_eq!(k.node(foot).unwrap().frame.y, 282.0);
}
