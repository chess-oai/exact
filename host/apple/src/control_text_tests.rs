//! Native field environment and silent chrome settlement before publication.
use crate::control_text::CControlFont;
use crate::Host;
use exact_kernel::{
    ControlFont, ControlTextStyles, FieldChrome, FieldChromeRequest, FieldKind, FontStyle,
    MonospaceMeasurer, TextMeasureRequest, TextMeasurer, TextMetrics,
};
use std::collections::HashSet;

struct NoData;
impl exact_runner::DataSource for NoData {
    fn query(
        &mut self,
        name: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(name.into()))
    }
}
fn styles(size: f32) -> ControlTextStyles {
    let font = ControlFont {
        family: "UIKit body".into(),
        family_id: 42,
        size,
        weight: 400,
        style: FontStyle::Normal,
    };
    ControlTextStyles {
        field: font.clone(),
        textarea: font.clone(),
        button: font,
    }
}
#[derive(Default)]
struct CachedChrome {
    seen: HashSet<(u8, u32)>,
    forever: bool,
    failure: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    /// A font size whose chrome never settles while set.
    fails_at: Option<std::rc::Rc<std::cell::Cell<Option<f32>>>>,
}
impl TextMeasurer for CachedChrome {
    fn measure(&mut self, request: &TextMeasureRequest<'_>) -> TextMetrics {
        MonospaceMeasurer::default().measure(request)
    }
    fn field_chrome(&mut self, r: &FieldChromeRequest) -> FieldChrome {
        let kind = match r.kind {
            FieldKind::Field => 0,
            FieldKind::SecureField => 1,
            FieldKind::SearchField => 2,
            FieldKind::Textarea => 3,
        };
        let provisional = self.forever
            || self.failure.as_ref().is_some_and(|f| f.get())
            || self
                .fails_at
                .as_ref()
                .is_some_and(|f| f.get() == Some(r.font.size))
            || self.seen.insert((kind, r.font.size.to_bits()));
        FieldChrome {
            top: 6.0,
            right: 8.0,
            bottom: 6.0,
            left: 8.0,
            minimum_height: 34.0,
            provisional,
        }
    }
}
const SOURCE: &str = r#"component Fields
  view
    column font-size=22 font-style="italic" line-height=2 letter-spacing=2 color="red"
      input testId="field" padding="1em" value="hello"
      input testId="bare" appearance="none" value="hello"
      textarea testId="area" rows=2
      view testId="padded" width=200 height=40 box-sizing="border-box" padding-left="5%"
      svg testId="mark" width=150 height=40 box-sizing="border-box" padding-left="10%"
        rect width=10 height=10
"#;
fn field(host: &Host<NoData>, name: &str) -> u32 {
    let kernel = host.runner().kernel();
    kernel
        .node_by_key(kernel.find_by_test_id(name)[0])
        .unwrap()
        .id
}

fn boot(measurer: CachedChrome) -> Result<(Host<NoData>, String), crate::HostError> {
    boot_source(SOURCE, measurer)
}
fn boot_source(
    source: &str,
    measurer: CachedChrome,
) -> Result<(Host<NoData>, String), crate::HostError> {
    let plan = contract::compile(source).unwrap().encode();
    Host::boot_stored_after_decode(
        crate::host::PlanBytes::Copied(&plan),
        NoData,
        Box::new(measurer),
        crate::host::LaunchLayout::NONE,
        exact_runner::Viewport::sized(400.0, 800.0),
        None,
        Vec::new(),
        None,
        None,
        None,
        None,
        "/",
        false,
        None,
        crate::link::Links::ALL,
        None,
        |runner| {
            let mut env = runner.kernel().env();
            env.control_text_styles = Some(styles(17.0));
            runner.kernel_mut().set_env(env).unwrap();
            Ok(())
        },
    )
}

#[test]
fn created_inputs_receive_display_values_and_textareas_keep_line_endings() {
    let (host, batch) = boot_source(
        r#"component Fields
  view
    column
      input testId="field" value="a\nb"
      textarea testId="area" value="a\u{000d}\nb"
"#,
        CachedChrome::default(),
    )
    .unwrap();
    for (name, value) in [("field", "ab"), ("area", "a\r\nb")] {
        let ops = ops_of(&batch, "create", field(&host, name));
        assert_eq!(ops[0]["props"]["value"], value, "{name}");
    }
}

#[test]
fn control_fonts_and_chrome_are_final_before_the_first_batch_and_survive_insets() {
    let (mut host, batch) = boot(CachedChrome::default()).unwrap();
    let native = field(&host, "field");
    let bare = field(&host, "bare");
    let kernel = host.runner().kernel();
    let node = kernel.node(native).unwrap();
    let text = node.text_style();
    assert_eq!(text.font_size, 17.0);
    assert_eq!(text.font_family, 42);
    assert_eq!(text.font_style, FontStyle::Normal);
    assert_eq!(text.used_line_height(), None);
    assert_eq!(text.letter_spacing, 0.0);
    assert_eq!(kernel.node(bare).unwrap().text_style().font_size, 22.0);
    assert_eq!(
        kernel.node(bare).unwrap().text_style().font_style,
        FontStyle::Italic
    );
    let content = node.field_content_rect().unwrap();
    assert_eq!(content.x, 8.0 + 17.0);
    assert_eq!(content.y, 6.0 + 17.0);
    assert!(batch.contains("\"op\":\"fieldContent\""));
    assert_eq!(kernel.provisional_layouts(), 1);
    let updated = host.set_insets(10.0, 0.0, 0.0, 0.0);
    assert!(
        serde_json::from_str::<serde_json::Value>(&updated).unwrap()["error"].is_null(),
        "{updated}"
    );
    assert_eq!(
        host.runner().kernel().env().control_text_styles,
        Some(styles(17.0))
    );
    let changed = host.set_control_text_styles(styles(28.0));
    assert!(
        serde_json::from_str::<serde_json::Value>(&changed).unwrap()["error"].is_null(),
        "{changed}"
    );
    assert_eq!(host.runner().kernel().env().top, 10.0);
    assert_eq!(
        host.runner()
            .kernel()
            .node(native)
            .unwrap()
            .text_style()
            .font_size,
        28.0
    );
    assert_eq!(
        host.runner()
            .kernel()
            .node(native)
            .unwrap()
            .field_content_rect()
            .unwrap()
            .x,
        8.0 + 28.0
    );
    assert!(host
        .agent("{\"op\":\"state\"}")
        .contains("\"provisionalLayouts\":2"));
}
#[test]
fn a_cache_that_never_settles_refuses_the_boot_in_three_passes() {
    let result = boot(CachedChrome {
        forever: true,
        ..Default::default()
    });
    assert!(
        matches!(result, Err(crate::HostError::Layout(ref reason)) if reason == "layout: field chrome remained provisional after three passes; batch refused before presentation")
    );
}

#[test]
fn running_session_chrome_failure_keeps_updates_but_withholds_staged_geometry() {
    let failure = std::rc::Rc::new(std::cell::Cell::new(false));
    let (mut host, _) = boot(CachedChrome {
        failure: Some(failure.clone()),
        ..Default::default()
    })
    .unwrap();
    let native = field(&host, "field");
    let mut batch = crate::batch::Batch::new();
    // Native-region promotion can have written geometry before layout fails.
    batch.frame(native, 10., 20., 30., 40.);
    batch.content(native, 300., 400., None);
    batch.field_content(
        native,
        Some(crate::batch::ContentBox {
            rect: exact_kernel::Frame {
                x: 1.,
                y: 2.,
                width: 3.,
                height: 4.,
            },
            padding: None,
        }),
        false,
    );
    batch.region("{\"op\":\"native-region\",\"origin\":[10,20]}");
    batch.props(native, &[("value", "kept".into())], &[]);
    let receipt = host
        .runner_mut()
        .kernel_mut()
        .apply(
            0,
            10,
            &[exact_kernel::Op::SetStyle {
                id: native,
                patch: Box::new({
                    let mut s = exact_kernel::StyleProps::default();
                    s.set_dynamic(
                        exact_kernel::StyleId::FontSize,
                        &exact_kernel::StyleValue::Number(31.),
                    )
                    .unwrap();
                    s
                }),
            }],
        )
        .unwrap();
    // This font misses forever, while the successfully booted session remains live.
    failure.set(true);
    let wire = host.commit_into(&[exact_runner::Timed { at_ms: 0., receipt }], None, batch);
    let json: serde_json::Value = serde_json::from_str(&wire).unwrap();
    assert_eq!(json["layoutProvisional"], true, "{wire}");
    assert_eq!(json["error"], "layout: field chrome remained provisional after three passes; batch refused before presentation");
    assert!(json["ops"]
        .as_array()
        .unwrap()
        .iter()
        .any(|op| op["op"] == "props" && op["set"]["value"] == "kept"));
    assert_eq!(host.runner().kernel().provisional_layouts(), 4);
    for op in json["ops"].as_array().unwrap() {
        assert!(
            !["frame", "content", "fieldContent", "native-region"]
                .contains(&op["op"].as_str().unwrap()),
            "guessed geometry: {wire}"
        );
    }
    // Promotion may already have memoized this guessed editor rect. A
    // settled answer equal to that guess must still reach the presenter.
    let published = |host: &Host<NoData>, id| {
        let kernel = host.runner().kernel();
        super::layout::published_content_box(&kernel.node(id).unwrap(), kernel)
    };
    let guessed = published(&host, native);
    host.mirror.get_mut(&native).unwrap().field_content = guessed.map(Box::new);
    // As may an ordinary box's content box, which only layout resolves
    let padded = field(&host, "padded");
    let content = published(&host, padded);
    assert_eq!(content.map(|c| c.rect.x), Some(20.));
    host.mirror.get_mut(&padded).unwrap().field_content = content.map(Box::new);
    failure.set(false);
    let settled: serde_json::Value = serde_json::from_str(&host.resize(400., 800.)).unwrap();
    assert!(settled["error"].is_null(), "{settled}");
    assert!(
        settled["ops"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["op"] == "frame" && op["id"] == native),
        "withheld frames must be republished: {settled}"
    );
    assert!(
        settled["ops"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["op"] == "fieldContent" && op["id"] == native),
        "withheld editor rects must be republished: {settled}"
    );
    assert!(
        settled["ops"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["op"] == "fieldContent" && op["id"] == padded),
        "withheld content boxes must be republished: {settled}"
    );
}

#[test]
fn provisional_field_layout_retry_reemits_withheld_plain_and_viewport_translates() {
    let source = r#"component App
  state moved = false
  action moveIt
    moved = true
  view
    column width="100%" height="100%"
      input testId="field" aria-label="field"
      view testId="px" width=40 height=40 translate=(moved ? "0px 35px" : "0px 0px")
      view testId="vh" width=40 height=40 translate=(moved ? "0px 50vh" : "0px 0px")
"#;
    let plan = contract::compile(source).unwrap().encode();
    let failure = std::rc::Rc::new(std::cell::Cell::new(false));
    let (mut host, _) = Host::boot(
        &plan,
        NoData,
        Box::new(CachedChrome {
            failure: Some(failure.clone()),
            ..Default::default()
        }),
        400.,
        200.,
    )
    .unwrap();
    let native = field(&host, "field");
    let px = field(&host, "px");
    let vh = field(&host, "vh");
    // Fail chrome measurement while triggering both a font change (provisional
    // layout) and moving both plain px and viewport vh translates.
    failure.set(true);
    let moved = host.runner_mut().act("moveIt", vec![]).unwrap();
    let resized_font = host
        .runner_mut()
        .kernel_mut()
        .apply(
            0,
            10,
            &[exact_kernel::Op::SetStyle {
                id: native,
                patch: Box::new({
                    let mut s = exact_kernel::StyleProps::default();
                    s.set_dynamic(
                        exact_kernel::StyleId::FontSize,
                        &exact_kernel::StyleValue::Number(31.),
                    )
                    .unwrap();
                    s
                }),
            }],
        )
        .unwrap();
    let provisional: serde_json::Value = serde_json::from_str(&host.commit_into(
        &[
            exact_runner::Timed {
                at_ms: 0.,
                receipt: moved,
            },
            exact_runner::Timed {
                at_ms: 0.,
                receipt: resized_font,
            },
        ],
        None,
        crate::batch::Batch::new(),
    ))
    .unwrap();
    assert_eq!(provisional["layoutProvisional"], true, "{provisional}");
    let has_present = |v: &serde_json::Value, id: u32, y: f64| {
        v["ops"].as_array().unwrap().iter().any(|op| {
            op["op"] == "present"
                && op["id"] == id
                && op["property"] == "translate"
                && op["y"].as_f64().is_some_and(|got| (got - y).abs() < 1e-3)
        })
    };
    assert!(
        !provisional["ops"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["op"] == "present" && op["property"] == "translate"),
        "provisional failure must withhold geometry presents: {provisional}"
    );
    // Once chrome measurement succeeds, the retry must re-emit both withheld translates.
    failure.set(false);
    let settled: serde_json::Value = serde_json::from_str(&host.resize(400., 200.)).unwrap();
    assert!(settled["error"].is_null(), "{settled}");
    assert!(
        has_present(&settled, px, 35.),
        "plain px translate must be re-emitted on retry: {settled}"
    );
    assert!(
        has_present(&settled, vh, 100.),
        "viewport vh translate must be re-emitted on retry: {settled}"
    );
}

#[test]
fn resolved_button_geometry_has_one_measurement_and_presentation_payload() {
    use exact_kernel::{ButtonMeasure, ButtonMeasureRequest, Dimension, StyleId};
    use std::{cell::RefCell, rc::Rc};
    struct Capture(Rc<RefCell<Vec<String>>>);
    #[allow(unsafe_code)] // Borrow the test-owned callback context and request synchronously.
    extern "C" fn measure(
        ctx: *mut std::ffi::c_void,
        r: *const crate::control_text::CButtonMeasureRequest,
    ) -> crate::control_text::CButtonMeasure {
        // This callback borrows the payload only for the synchronous call.
        let (out, r) = unsafe { (&*(ctx as *const RefCell<Vec<String>>), &*r) };
        let face = unsafe { std::slice::from_raw_parts(r.face, r.face_len) };
        out.borrow_mut()
            .push(String::from_utf8(face.to_vec()).unwrap());
        crate::control_text::CButtonMeasure {
            width: r.width,
            height: 60.,
            provisional: 0,
        }
    }
    impl TextMeasurer for Capture {
        fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
            MonospaceMeasurer::default().measure(r)
        }
        fn button_measure(&mut self, r: &ButtonMeasureRequest) -> Option<ButtonMeasure> {
            Some(crate::control_text::button_measure(
                measure,
                Rc::as_ptr(&self.0) as *mut _,
                r,
            ))
        }
    }
    let source = r#"component Buttons
  view
    column width=400
      button testId="resolved" appearance="auto" width=200 padding-top="env(safe-area-inset-top)" padding-left="calc(10% + 2px)" padding-right="5%" border-radius="6px 12px 14px 16px"
        text "Measure"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let captured = Rc::new(RefCell::new(Vec::new()));
    let (mut host, _) = Host::boot(
        &plan,
        NoData,
        Box::new(Capture(captured.clone())),
        400.,
        800.,
    )
    .unwrap();
    host.set_insets(31., 0., 0., 0.);
    let kernel = host.runner().kernel();
    let id = kernel
        .node_by_key(kernel.find_by_test_id("resolved")[0])
        .unwrap()
        .id;
    let rows = kernel.button_face_style(id).unwrap();
    assert_eq!(rows.button.padding_top, Dimension::Points(31.));
    assert_eq!(rows.button.padding_left, Dimension::Points(42.));
    assert_eq!(rows.button.padding_right, Dimension::Points(20.));
    assert!(rows.button.mask.has(StyleId::PaddingTop));
    let presented = crate::button::face_json(kernel.press_face(id).as_ref(), Some(&rows), None);
    assert_eq!(captured.borrow().last().unwrap(), &presented);
    let json: serde_json::Value = serde_json::from_str(&presented).unwrap();
    assert_eq!(json["rows"]["button"]["padding_top"], 31.);
    assert_eq!(json["rows"]["button"]["border_radius_top_left"], 6.);
    assert_eq!(json["rows"]["button"]["border_radius_top_right"], 12.);
}

#[test]
fn control_size_fonts_feed_em_resolution_and_the_shared_face_payload() {
    extern "C" fn font(_: *mut std::ffi::c_void, kind: u8, _: u16) -> CControlFont {
        CControlFont {
            family: std::ptr::null(),
            family_len: 0,
            size: 17. + 10. * f32::from(kind),
            weight: 400,
            italic: 0,
        }
    }
    let fonts = crate::control_text::button_fonts(font, std::ptr::null_mut());
    let platform = crate::control_text::text_styles(font, std::ptr::null_mut());
    assert_eq!(
        platform
            .button_font(exact_kernel::ControlSize::Large, Some(&fonts))
            .size,
        57.
    );
    let plan = contract::compile(
        r#"component Buttons
  view
    column
      button appearance="auto" testId="em" -exact-control-size="large" font-size="1em"
        text "Large"
"#,
    )
    .unwrap()
    .encode();
    let (host, _) = Host::boot_stored_after_decode(
        crate::host::PlanBytes::Copied(&plan),
        NoData,
        Box::new(MonospaceMeasurer::default()),
        crate::host::LaunchLayout::NONE,
        exact_runner::Viewport::sized(400., 800.),
        None,
        Vec::new(),
        None,
        None,
        None,
        None,
        "/",
        false,
        None,
        crate::link::Links::ALL,
        None,
        |runner| {
            let mut env = runner.kernel().env();
            env.control_text_styles = Some(platform);
            env.button_fonts = Some(fonts);
            runner.kernel_mut().set_env(env).unwrap();
            Ok(())
        },
    )
    .unwrap();
    let kernel = host.runner().kernel();
    let id = kernel
        .node_by_key(kernel.find_by_test_id("em")[0])
        .unwrap()
        .id;
    let rows = kernel.button_face_style(id).unwrap();
    assert_eq!(rows.title.font_size, 57.);
    let json: serde_json::Value = serde_json::from_str(&crate::button::face_json(
        kernel.press_face(id).as_ref(),
        Some(&rows),
        None,
    ))
    .unwrap();
    assert_eq!(json["rows"]["title"]["font_size"], 57.);
}

extern "C" fn platform_font(_: *mut std::ffi::c_void, _: u8, _: u16) -> CControlFont {
    CControlFont {
        family: std::ptr::null(),
        family_len: 0,
        size: 17.0,
        weight: 400,
        italic: 0,
    }
}

#[test]
fn control_font_stack_is_not_in_the_runtime_catalog() {
    use crate::abi::{Bridge, Hooks};
    use crate::measure::CFontCatalog;
    use exact_plan::HOST_FONT_STACK;
    use serde_json::Value;
    use std::{cell::RefCell, ffi::c_void};

    #[allow(unsafe_code)] // The catalog and context are borrowed for this synchronous call.
    extern "C" fn record_stacks(ctx: *mut c_void, catalog: *const CFontCatalog) {
        let (stacks, catalog) = unsafe { (&*ctx.cast::<RefCell<Vec<u16>>>(), &*catalog) };
        let faces = unsafe { std::slice::from_raw_parts(catalog.faces, catalog.count) };
        stacks
            .borrow_mut()
            .extend(faces.iter().map(|face| face.stack));
    }

    thread_local! {
        static ASKED: RefCell<Vec<(u8, u16)>> = const { RefCell::new(Vec::new()) };
    }
    extern "C" fn record_asks(ctx: *mut c_void, kind: u8, family: u16) -> CControlFont {
        ASKED.with_borrow_mut(|asked| asked.push((kind, family)));
        platform_font(ctx, kind, family)
    }

    let plan = contract::compile(include_str!(
        "../../../scripts/fixtures/control-font-family.contract"
    ))
    .unwrap();
    let stacks = RefCell::new(Vec::<u16>::new());
    let mut bridge = Bridge::new();
    bridge.set_fonts(
        Some(record_stacks),
        std::ptr::from_ref(&stacks).cast_mut().cast(),
    );
    bridge.set_control_text(Some(record_asks), None);
    let len = bridge.boot(&plan.encode(), NoData, Hooks::none(), 400., 800.);
    let batch: Value = serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
    assert!(batch["error"].is_null(), "{batch}");
    let mut asked = ASKED.take();
    asked.sort_unstable();
    asked.dedup();
    assert_eq!(
        asked,
        [0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map(|kind| (kind, HOST_FONT_STACK))
    );
    let view = |test_id: &str| {
        batch["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "create" && op["props"]["testId"] == test_id)
            .unwrap()["id"]
            .as_u64()
            .unwrap() as u32
    };
    let len = bridge.dispatch(view("pick"), 0, 0, 0.);
    let pressed: Value = serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
    assert!(pressed["error"].is_null(), "{pressed}");
    let mut family = |test_id| {
        let len = bridge.input_write(format!(r#"{{"id":{}}}"#, view(test_id)).as_bytes());
        let len = bridge.node(len);
        let node: Value = serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
        node["style"][exact_kernel::StyleId::FontFamily.name()]["value"].as_u64()
    };
    let sample = u16::try_from(plan.stacks.len()).unwrap();
    assert_eq!(family("field"), Some(HOST_FONT_STACK.into()));
    assert_eq!(family("sample"), Some(sample.into()));
    assert!(stacks.borrow().contains(&sample));
    assert!(!stacks.borrow().contains(&HOST_FONT_STACK));
}

#[test]
fn trait_notification_remeasures_buttons_when_control_fonts_are_unchanged() {
    use std::cell::Cell;
    thread_local! {
        static SCALE: Cell<f32> = const { Cell::new(1.0) };
        static CALLS: Cell<usize> = const { Cell::new(0) };
    }
    extern "C" fn text(
        _: *mut std::ffi::c_void,
        _: *const crate::measure::CRequest,
    ) -> crate::measure::CMetrics {
        crate::measure::CMetrics {
            width: 50.0,
            height: 17.0,
            baseline: 14.0,
        }
    }
    extern "C" fn button(
        _: *mut std::ffi::c_void,
        _: *const crate::control_text::CButtonMeasureRequest,
    ) -> crate::control_text::CButtonMeasure {
        CALLS.set(CALLS.get() + 1);
        let scale = SCALE.get();
        crate::control_text::CButtonMeasure {
            width: 100.0,
            height: (30.2 * scale).ceil() / scale,
            provisional: 0,
        }
    }
    let plan = contract::compile(
        "component Buttons\n  view\n    button \"Measure\" appearance=\"auto\" testId=\"button\"\n",
    )
    .unwrap()
    .encode();
    let hooks = crate::abi::Hooks {
        measure: Some(text),
        ..crate::abi::Hooks::none()
    };
    let mut bridge = crate::abi::Bridge::new();
    bridge.set_control_text(Some(platform_font), None);
    bridge.set_button_measure(Some(button));
    SCALE.set(1.0);
    let n = bridge.boot(&plan, NoData, hooks, 400.0, 800.0);
    assert!(String::from_utf8_lossy(bridge.output_bytes(n as usize)).contains("\"error\":null"));
    assert!(CALLS.get() > 0, "the fixture must boot a native button");
    CALLS.set(0);
    let n = bridge.control_text_changed(hooks);
    assert!(
        CALLS.get() > 0,
        "a measuring-trait notification must reach the button cache even with identical fonts"
    );
    assert!(String::from_utf8_lossy(bridge.output_bytes(n as usize)).contains("\"error\":null"));
    CALLS.set(0);
    SCALE.set(2.0);
    let n = bridge.control_text_changed(hooks);
    let batch = String::from_utf8_lossy(bridge.output_bytes(n as usize));
    assert!(CALLS.get() > 0, "scale-only changes must measure again");
    assert!(batch.contains("\"h\":30.5"), "{batch}");
    CALLS.set(0);
    bridge.resize(400.0, 800.0);
    assert_eq!(CALLS.get(), 0, "ordinary layouts reuse the new revision");
}

/// LLP 1116.005 D2: a native field in a grouped list's row asks UIKit for
/// the field in a list's cell (the kind's cell bit, 4) and is published as
/// one (`"cell":true` beside its editor box), so iOS draws it borderless,
/// the cell being the field. A field outside the list is neither.
#[test]
fn a_field_in_a_grouped_row_is_asked_for_and_published_as_the_cells_field() {
    use std::{cell::RefCell, rc::Rc};
    struct Kinds(Rc<RefCell<Vec<u8>>>);
    #[allow(unsafe_code)] // Borrow the test-owned callback context and request synchronously.
    extern "C" fn chrome(
        ctx: *mut std::ffi::c_void,
        r: *const crate::control_text::CFieldChromeRequest,
    ) -> crate::control_text::CFieldChrome {
        // This callback borrows the request only for the synchronous call.
        let (out, r) = unsafe { (&*(ctx as *const RefCell<Vec<u8>>), &*r) };
        out.borrow_mut().push(r.kind);
        crate::control_text::CFieldChrome::default()
    }
    impl TextMeasurer for Kinds {
        fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
            MonospaceMeasurer::default().measure(r)
        }
        fn field_chrome(&mut self, r: &FieldChromeRequest) -> FieldChrome {
            crate::control_text::chrome(chrome, Rc::as_ptr(&self.0) as *mut _, r)
        }
    }
    let source = r#"component Form
  view
    column
      list appearance="auto" listStyle="inset-grouped"
        section
          row
            column flex=1 min-width=0
              input testId="in-row" value="a" placeholder="Name"
              textarea testId="area-in-row" value="b"
      input testId="outside" value="c"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let kinds = Rc::new(RefCell::new(Vec::new()));
    let (host, batch) =
        crate::Host::boot(&plan, NoData, Box::new(Kinds(kinds.clone())), 400., 800.).unwrap();
    let asked = kinds.borrow().clone();
    assert!(
        asked.contains(&4) && asked.contains(&(3 | 4)) && asked.contains(&0),
        "{asked:?}"
    );
    assert!(!asked.contains(&3), "{asked:?}");
    let ops: serde_json::Value = serde_json::from_str(&batch).unwrap();
    let content = |name: &str| {
        let id = field(&host, name);
        ops["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "fieldContent" && op["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("{name}: no editor box in {batch}"))
    };
    assert_eq!(content("in-row")["cell"], true);
    assert_eq!(content("area-in-row")["cell"], true);
    assert!(content("outside")["cell"].is_null());
    assert!(host
        .runner()
        .kernel()
        .node(field(&host, "in-row"))
        .unwrap()
        .is_cell_field());
}

/// The ops of `batch` for `id` named `name`.
fn ops_of(batch: &str, name: &str, id: u32) -> Vec<serde_json::Value> {
    let v: serde_json::Value = serde_json::from_str(batch).unwrap();
    v["ops"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|op| op["op"] == name && op["id"] == id)
        .cloned()
        .collect()
}

/// A failed layout's guessed scene reaches the presenter in no batch, the
/// failed one or one a later turn makes: the layout that settles sends it.
#[test]
fn a_failed_layout_holds_its_scenes_until_one_settles() {
    let source = r#"component Fields
  state narrow = false
  state big = false
  action shrink
    narrow = true
    big = true
  view
    column width=(narrow ? 300 : 400)
      button press=shrink testId="shrink"
        text "Narrow"
      input testId="field" value="hello" font-size=(big ? 31 : 22)
      svg testId="mark" width=150 height=40 box-sizing="border-box" padding-left="10%"
        rect width=10 height=10
        rect width=10 height=10 translate=(big ? "20px 0px" : "0px 0px") transition="translate 300ms"
"#;
    let fails_at = std::rc::Rc::new(std::cell::Cell::new(Some(31.)));
    let (mut host, _) = boot_source(
        source,
        CachedChrome {
            fails_at: Some(fails_at.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let mark = field(&host, "mark");
    let failed = host.dispatch_at(field(&host, "shrink"), exact_runner::Event::Press, 0.);
    assert!(failed.contains("\"layoutProvisional\":true"), "{failed}");
    assert!(
        ops_of(&failed, "svg", mark).is_empty(),
        "a guessed scene: {failed}"
    );
    let tick = host.tick(16.);
    assert!(
        ops_of(&tick, "svg", mark).is_empty(),
        "a guessed scene later: {tick}"
    );
    fails_at.set(None);
    let settled = host.resize(400., 800.);
    let scene = ops_of(&settled, "svg", mark);
    assert_eq!(
        scene.last().map(|op| op["scene"]["box"].clone()),
        Some(serde_json::json!([30, 0, 120, 40])),
        "{settled}"
    );
}

/// A boot whose first layout settles and whose resize handler's layout does
/// not: what the boot batch held, the layout that settles sends.
#[test]
fn a_boot_whose_resize_round_fails_sends_its_held_geometry_on_recovery() {
    let source = r#"component Fields
  state big = false
  action grow(w: number, h: number, r: DOMRectReadOnly)
    big = true
  view
    column testId="page" width=400 resize=grow
      input testId="field" value="hello" font-size=(big ? 31 : 22)
      view testId="padded" width=200 height=40 box-sizing="border-box" padding-left="5%"
"#;
    let fails_at = std::rc::Rc::new(std::cell::Cell::new(Some(31.)));
    let (mut host, first) = boot_source(
        source,
        CachedChrome {
            fails_at: Some(fails_at.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let padded = field(&host, "padded");
    assert!(first.contains("\"layoutProvisional\":true"), "{first}");
    assert!(ops_of(&first, "frame", padded).is_empty(), "{first}");
    fails_at.set(None);
    let settled = host.resize(400., 800.);
    assert!(!ops_of(&settled, "frame", padded).is_empty(), "{settled}");
    assert!(
        !ops_of(&settled, "fieldContent", padded).is_empty(),
        "{settled}"
    );
}

/// LLP 1069.011.001 D8 (#3641): `field_fonts` reads kinds 6–9 (returning `None`
/// when a host like iOS returns size 0), `CFieldChromeRequest.control_size`
/// forwards the single-line field's size while keeping `textarea` at `2`, and
/// clearing `-exact-control-size` via `unset` omits `"control_size"` on the wire.
#[test]
fn field_fonts_and_chrome_request_carry_control_size_for_single_line_fields() {
    use std::{cell::RefCell, ffi::c_void, rc::Rc};

    extern "C" fn mac_fonts(
        _ctx: *mut c_void,
        kind: u8,
        _family: u16,
    ) -> crate::control_text::CControlFont {
        static NAME: &[u8] = b".AppleSystemUIFont";
        let size = match kind {
            6 => 9.0,
            7 => 11.0,
            8 => 13.0,
            9 => 13.0,
            _ => 13.0,
        };
        crate::control_text::CControlFont {
            family: NAME.as_ptr(),
            family_len: NAME.len(),
            size,
            weight: 400,
            italic: 0,
        }
    }
    extern "C" fn ios_fonts(
        _ctx: *mut c_void,
        kind: u8,
        _family: u16,
    ) -> crate::control_text::CControlFont {
        static NAME: &[u8] = b".AppleSystemUIFont";
        if kind >= 6 {
            return crate::control_text::CControlFont {
                family: std::ptr::null(),
                family_len: 0,
                size: 0.0,
                weight: 0,
                italic: 0,
            };
        }
        crate::control_text::CControlFont {
            family: NAME.as_ptr(),
            family_len: NAME.len(),
            size: 17.0,
            weight: 400,
            italic: 0,
        }
    }

    let mac = crate::control_text::field_fonts(mac_fonts, std::ptr::null_mut())
        .expect("macOS supplies per-size field fonts");
    assert_eq!(mac.mini.as_ref().map(|f| f.size), Some(9.0));
    assert_eq!(mac.small.as_ref().map(|f| f.size), Some(11.0));
    assert_eq!(mac.medium.as_ref().map(|f| f.size), Some(13.0));
    assert_eq!(mac.large.as_ref().map(|f| f.size), Some(13.0));
    assert!(
        crate::control_text::field_fonts(ios_fonts, std::ptr::null_mut()).is_none(),
        "iOS returns size 0 for kinds 6..=9 so UITextField stays at body"
    );

    struct Capture(Rc<RefCell<Vec<(u8, u8)>>>);
    #[allow(unsafe_code)]
    extern "C" fn record(
        ctx: *mut c_void,
        r: *const crate::control_text::CFieldChromeRequest,
    ) -> crate::control_text::CFieldChrome {
        let (out, r) = unsafe { (&*(ctx as *const RefCell<Vec<(u8, u8)>>), &*r) };
        out.borrow_mut().push((r.kind, r.control_size));
        crate::control_text::CFieldChrome::default()
    }
    impl TextMeasurer for Capture {
        fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
            MonospaceMeasurer::default().measure(r)
        }
        fn field_chrome(&mut self, r: &FieldChromeRequest) -> FieldChrome {
            crate::control_text::chrome(record, Rc::as_ptr(&self.0) as *mut _, r)
        }
    }

    let src = r#"component App
  state cleared = false
  action toggle
    cleared = !cleared
  view
    column
      input testId="mini" value="" -exact-control-size="mini"
      input testId="search" type="search" value="" -exact-control-size="large"
      input testId="toggleable" value="" -exact-control-size=(cleared ? "unset" : "small")
      textarea testId="area" value=""
      button "Toggle" press=toggle testId="btn"
"#;
    let plan = contract::compile(src).unwrap().encode();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let (mut host, first) =
        crate::Host::boot(&plan, NoData, Box::new(Capture(seen.clone())), 400., 600.).unwrap();
    let asked = seen.borrow().clone();
    assert!(asked.contains(&(0, 0)), "mini text input: {asked:?}");
    assert!(asked.contains(&(2, 3)), "large search input: {asked:?}");
    assert!(asked.contains(&(0, 1)), "small text input: {asked:?}");
    assert!(asked.contains(&(3, 2)), "textarea stays medium: {asked:?}");

    let toggleable = field(&host, "toggleable");
    let first_ops: serde_json::Value = serde_json::from_str(&first).unwrap();
    let initial_size = first_ops["ops"]
        .as_array()
        .unwrap()
        .iter()
        .find(|op| op["id"] == toggleable && op["style"].is_object())
        .and_then(|op| op["style"]["control_size"].as_str());
    assert_eq!(initial_size, Some("small"));

    let btn = field(&host, "btn");
    let after = host.dispatch(btn, exact_runner::Event::Press);
    let after_ops: serde_json::Value = serde_json::from_str(&after).unwrap();
    let cleared_style = after_ops["ops"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|op| op["op"] == "style" && op["id"] == toggleable)
        .expect("style op after unset");
    assert!(
        cleared_style["style"].get("control_size").is_none(),
        "unset control_size must be omitted on the wire so Swift restores pristine size: {cleared_style}"
    );
}

/// Review #3641 round 3 (findings 2 & 3):
/// - On macOS (`Column::Mac`), `-exact-control-size` on `select` and `input type="date"`
///   sets the kernel's computed font size from `env.field_fonts` so `1em` lengths match
///   AppKit's displayed title size (9 pt for `mini`), while authored `font-size` wins and
///   clearing restores parent inheritance.
/// - `set_control_text_styles` updates unsized single-line `input` alongside sibling
///   `textarea` even when `env.field_fonts` carries a different `medium` entry, while
///   explicitly sized inputs still read `env.field_fonts`.
#[test]
fn mac_control_size_em_and_unsized_field_styles_update_consistently() {
    let src = r#"component App
  state cleared = false
  action clear
    cleared = true
  view
    column font-size=32
      select testId="sel" -exact-control-size=(cleared ? "unset" : "mini") margin-left="1em"
        option "One"
      select testId="sel-authored" -exact-control-size="mini" font-size=20 margin-left="1em"
        option "One"
      input testId="date" type="date" value="2026-12-07" -exact-control-size=(cleared ? "unset" : "mini") margin-left="1em"
      input testId="unsized" value=""
      input testId="medium" value="" -exact-control-size="medium"
      input testId="mini" value="" -exact-control-size="mini"
      textarea testId="area" value=""
      button "Clear" press=clear testId="clear"
"#;
    let plan = contract::compile(src).unwrap().encode();
    let (mut host, _) =
        crate::Host::boot(&plan, NoData, Box::new(CachedChrome::default()), 400., 600.).unwrap();
    let sized = |px| ControlFont {
        family: "Platform 42".into(),
        family_id: 42,
        size: px,
        weight: 400,
        style: FontStyle::Normal,
    };
    let field_fonts = exact_kernel::ButtonFonts {
        mini: Some(sized(9.0)),
        small: Some(sized(11.0)),
        medium: Some(sized(13.0)),
        large: Some(sized(13.0)),
    };
    let installed = host.measuring_traits_changed(Some(crate::control_text::ControlFonts {
        styles: styles(13.0),
        button_fonts: None,
        field_fonts: Some(field_fonts),
        bar_item_font: None,
    }));
    assert!(
        serde_json::from_str::<serde_json::Value>(&installed).unwrap()["error"].is_null(),
        "{installed}"
    );

    let sel = field(&host, "sel");
    let sel_authored = field(&host, "sel-authored");
    let date = field(&host, "date");
    let plain = field(&host, "unsized");
    let medium = field(&host, "medium");
    let mini = field(&host, "mini");
    let area = field(&host, "area");

    if cfg!(target_os = "macos") {
        let k = host.runner().kernel();
        assert_eq!(
            k.node(sel).unwrap().style.margin_left,
            exact_kernel::Dimension::Points(9.0),
            "mini select 1em must follow AppKit's 9 pt mini font, not the 32 pt parent"
        );
        assert_eq!(
            k.node(date).unwrap().style.margin_left,
            exact_kernel::Dimension::Points(9.0),
            "mini date input 1em must follow AppKit's 9 pt mini font, not the 32 pt parent"
        );
        assert_eq!(
            k.node(sel_authored).unwrap().style.margin_left,
            exact_kernel::Dimension::Points(20.0),
            "authored font-size on mini select must win for 1em"
        );
    }

    // Changing default control text styles to 28 pt must update unsized single-line input
    // alongside sibling textarea, even while field_fonts still holds a 13 pt medium entry.
    let updated = host.set_control_text_styles(styles(28.0));
    assert!(
        serde_json::from_str::<serde_json::Value>(&updated).unwrap()["error"].is_null(),
        "{updated}"
    );
    let k = host.runner().kernel();
    assert_eq!(
        k.node(area).unwrap().text_style().font_size,
        28.0,
        "textarea updates to 28 pt"
    );
    assert_eq!(
        k.node(plain).unwrap().text_style().font_size,
        28.0,
        "unsized single-line input must follow ControlTextStyles::field (28 pt), not field_fonts.medium (13 pt)"
    );
    assert_eq!(
        k.node(medium).unwrap().text_style().font_size,
        13.0,
        "explicitly medium-sized input consults field_fonts.medium"
    );
    assert_eq!(
        k.node(mini).unwrap().text_style().font_size,
        9.0,
        "explicitly mini-sized input consults field_fonts.mini"
    );

    if cfg!(target_os = "macos") {
        let clear = field(&host, "clear");
        let after = host.dispatch(clear, exact_runner::Event::Press);
        assert!(
            serde_json::from_str::<serde_json::Value>(&after).unwrap()["error"].is_null(),
            "{after}"
        );
        let k = host.runner().kernel();
        assert_eq!(
            k.node(sel).unwrap().style.margin_left,
            exact_kernel::Dimension::Points(32.0),
            "clearing -exact-control-size on select restores parent inheritance"
        );
        assert_eq!(
            k.node(date).unwrap().style.margin_left,
            exact_kernel::Dimension::Points(32.0),
            "clearing -exact-control-size on date restores parent inheritance"
        );
    }
}
