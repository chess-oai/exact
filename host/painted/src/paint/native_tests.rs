use super::*;
use crate::image::Bitmap;
use crate::presenter::{PainterChoice, Presenter};
use crate::text::{Paragraph, RunPaint, TextEngine};
use std::cell::RefCell;
use tiny_skia::Pixmap;

/// A backend that keeps the shape each platform element is shown in, and
/// the elements held, shown nowhere.
struct Natives(Rc<RefCell<Vec<Shape>>>, Rc<RefCell<Vec<ViewId>>>, bool);

impl Backend for Natives {
    crate::paints_nothing!();
    fn name(&self) -> &'static str {
        "natives"
    }
    fn hosts_native_elements(&self) -> bool {
        self.2
    }
    fn begin(&mut self, _: f32, _: f32, _: f32) {}
    fn fill(&mut self, _: &Shape, _: [u8; 4], _: Transform) {}
    fn fill_gradient(&mut self, _: &Shape, _: &GradientPaint, _: Transform) {}
    fn fill_border(&mut self, _: &border::BorderFill, _: Transform) {}
    fn image(
        &mut self,
        _: &Arc<Bitmap>,
        _: Rect4,
        _: &[Shape],
        _: Transform,
        _: Option<[u8; 4]>,
        _: exact_kernel::ImageRendering,
    ) {
    }
    fn native(
        &mut self,
        _: ViewId,
        _: NativeKind,
        shape: &Shape,
        _: Transform,
        _: &str,
        _: bool,
    ) -> bool {
        self.0.borrow_mut().push(*shape);
        false
    }
    fn held(&mut self, id: ViewId, _: NativeKind, _: &str) {
        self.1.borrow_mut().push(id);
    }
    fn text(
        &mut self,
        _: &mut TextEngine,
        _: &Paragraph,
        _: &[RunPaint],
        _: (f32, f32),
        _: Transform,
    ) {
    }
    fn push_clip(&mut self, _: &Shape, _: Transform) {}
    fn pop_clip(&mut self) {}
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn pointer(&mut self, _: f32, _: f32) {}
    fn finish(&mut self) -> Result<Pixmap, String> {
        Pixmap::new(1, 1).ok_or_else(|| "no pixmap".into())
    }
}

/// A bordered, rounded video is shown in its content box on the content
/// edge's curve: each radius less the border beside it (CSS Backgrounds 3
/// §5.3), so a 6-point border under radius 8 leaves radius 2.
#[test]
fn a_bordered_video_is_clipped_on_its_content_edge() {
    let source = concat!(
        "component App\n  view\n    column\n",
        "      video \"assets/t.mp4\" width=60 height=60 box-sizing=\"border-box\" ",
        "border-width=6 border-style=\"solid\" border-color=\"#000000\" border-radius=8\n",
    );
    let plan = contract::compile(source).unwrap();
    let (p, error) = Presenter::boot_with(
        &plan.encode(),
        (),
        (100.0, 100.0),
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host().kernel();
    let scene = Scene {
        kernel,
        roots: &kernel.roots(),
        hidden: &|_| false,
        presented: &|_| Presented::IDENTITY,
        transformed_presented: &Default::default(),
        paths: &|_| None,
        filters: &|_| None,
        clips: &|_| None,
        scroll: &BTreeMap::new(),
        page: (0.0, 0.0),
        images: &BTreeMap::new(),
        focus: None,
        selection: None,
        caret_upstream: false,
        pointer: None,
        controls: &BTreeMap::new(),
        chosen: &BTreeMap::new(),
        menu: None,
    };
    let shown = Rc::new(RefCell::new(Vec::new()));
    let mut painter = Painter::new(
        p.text().clone(),
        1.0,
        Box::new(Natives(shown.clone(), Rc::default(), true)),
    );
    painter.paint(&scene, (100.0, 100.0)).unwrap();
    let shown = shown.borrow();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].rect, (6.0, 6.0, 48.0, 48.0));
    assert_eq!(shown[0].radii, [(2.0, 2.0); 4]);
}

/// A radius that reads the safe area where the box is (LLP 1123 D9) is its
/// route's, not the document's 0.
#[test]
fn a_radius_reads_its_routes_inset() {
    let source = concat!(
        "component App\n  view\n    column navigationKey=\"home\" testId=\"route\"\n",
        "      video \"assets/t.mp4\" width=60 height=60 ",
        "border-radius=\"var(--exact-safe-area-inset-top)\"\n",
    );
    let plan = contract::compile(source).unwrap();
    let (mut p, error) = Presenter::boot_with(
        &plan.encode(),
        (),
        (100.0, 100.0),
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host.runner_mut().kernel_mut();
    kernel.set_session_band([12.0, 0.0, 0.0, 0.0]).unwrap();
    p.host.layout().unwrap();
    let kernel = p.host().kernel();
    let scene = Scene {
        kernel,
        roots: &kernel.roots(),
        hidden: &|_| false,
        presented: &|_| Presented::IDENTITY,
        transformed_presented: &Default::default(),
        paths: &|_| None,
        filters: &|_| None,
        clips: &|_| None,
        scroll: &BTreeMap::new(),
        page: (0.0, 0.0),
        images: &BTreeMap::new(),
        focus: None,
        selection: None,
        caret_upstream: false,
        pointer: None,
        controls: &BTreeMap::new(),
        chosen: &BTreeMap::new(),
        menu: None,
    };
    let shown = Rc::new(RefCell::new(Vec::new()));
    let mut painter = Painter::new(
        p.text().clone(),
        1.0,
        Box::new(Natives(shown.clone(), Rc::default(), true)),
    );
    painter.paint(&scene, (100.0, 100.0)).unwrap();
    let shown = shown.borrow();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert_eq!(shown[0].radii, [(12.0, 12.0); 4]);
}

/// A module view is made whatever its box, as iOS makes its view at a zero
/// frame and the web its element (expo/exact#1467): one with an empty box is
/// shown in it, and one hidden or in a subtree that paints nothing is held.
#[test]
fn a_module_view_is_named_whatever_its_box() {
    let source = concat!(
        "component App\n  view\n    column\n",
        "      x-holder width=0 height=0\n      x-holder width=40 height=0\n",
        "      column display=\"none\"\n        x-holder width=40 height=40 testId=\"none\"\n",
        "      x-holder width=40 height=40 visibility=\"hidden\" testId=\"hidden\"\n",
    );
    let plan = contract::compile(source).unwrap();
    let (p, error) = Presenter::boot_with(
        &plan.encode(),
        (),
        (100.0, 100.0),
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host().kernel();
    let scene = Scene {
        kernel,
        roots: &kernel.roots(),
        hidden: &|_| false,
        presented: &|_| Presented::IDENTITY,
        transformed_presented: &Default::default(),
        paths: &|_| None,
        filters: &|_| None,
        clips: &|_| None,
        scroll: &BTreeMap::new(),
        page: (0.0, 0.0),
        images: &BTreeMap::new(),
        focus: None,
        selection: None,
        caret_upstream: false,
        pointer: None,
        controls: &BTreeMap::new(),
        chosen: &BTreeMap::new(),
        menu: None,
    };
    let (shown, held) = (Rc::new(RefCell::new(Vec::new())), Rc::default());
    let natives = Natives(shown.clone(), Rc::clone(&held), true);
    let mut painter = Painter::new(p.text().clone(), 1.0, Box::new(natives));
    painter.paint(&scene, (100.0, 100.0)).unwrap();
    let rects: Vec<_> = shown.borrow().iter().map(|s| s.rect).collect();
    assert_eq!(rects, [(0.0, 0.0, 0.0, 0.0), (0.0, 0.0, 40.0, 0.0)]);
    let id = |name| {
        kernel
            .node_by_key(kernel.find_by_test_id(name)[0])
            .unwrap()
            .id
    };
    assert_eq!(*held.borrow(), [id("none"), id("hidden")]);

    let ignored = Rc::default();
    let mut painter = Painter::new(
        p.text().clone(),
        1.0,
        Box::new(Natives(Rc::default(), Rc::clone(&ignored), false)),
    );
    painter.paint(&scene, (100.0, 100.0)).unwrap();
    assert!(
        ignored.borrow().is_empty(),
        "a non-hosting backend receives no held records"
    );
}

#[test]
fn an_iframe_carries_its_test_id_in_webview_props() {
    struct Capturing(Rc<RefCell<Vec<(NativeKind, serde_json::Value)>>>);
    impl Backend for Capturing {
        crate::paints_nothing!();
        fn name(&self) -> &'static str {
            "capturing"
        }
        fn hosts_native_elements(&self) -> bool {
            true
        }
        fn begin(&mut self, _: f32, _: f32, _: f32) {}
        fn fill(&mut self, _: &Shape, _: [u8; 4], _: Transform) {}
        fn fill_gradient(&mut self, _: &Shape, _: &GradientPaint, _: Transform) {}
        fn fill_border(&mut self, _: &border::BorderFill, _: Transform) {}
        fn image(
            &mut self,
            _: &Arc<Bitmap>,
            _: Rect4,
            _: &[Shape],
            _: Transform,
            _: Option<[u8; 4]>,
            _: exact_kernel::ImageRendering,
        ) {
        }
        fn native(
            &mut self,
            _: ViewId,
            kind: NativeKind,
            _: &Shape,
            _: Transform,
            props: &str,
            _: bool,
        ) -> bool {
            self.0
                .borrow_mut()
                .push((kind, serde_json::from_str(props).unwrap()));
            false
        }
        fn text(
            &mut self,
            _: &mut TextEngine,
            _: &Paragraph,
            _: &[RunPaint],
            _: (f32, f32),
            _: Transform,
        ) {
        }
        fn push_clip(&mut self, _: &Shape, _: Transform) {}
        fn pop_clip(&mut self) {}
        fn push_opacity(&mut self, _: f32) {}
        fn pop_opacity(&mut self) {}
        fn pointer(&mut self, _: f32, _: f32) {}
        fn finish(&mut self) -> Result<Pixmap, String> {
            Pixmap::new(1, 1).ok_or_else(|| "no pixmap".into())
        }
    }

    let source = concat!(
        "component App\n  view\n    column\n",
        "      iframe src=\"https://example.com/a\" testId=\"deck-frame\" width=200 height=80\n",
        "      iframe src=\"https://example.com/b\" width=200 height=80\n",
        "      iframe src=\"https://example.com/c\" testId=\"\" width=200 height=80\n",
    );
    let plan = contract::compile(source).unwrap();
    let (p, error) = Presenter::boot_with(
        &plan.encode(),
        (),
        (240.0, 260.0),
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let kernel = p.host().kernel();
    let scene = Scene {
        kernel,
        roots: &kernel.roots(),
        hidden: &|_| false,
        presented: &|_| Presented::IDENTITY,
        transformed_presented: &Default::default(),
        paths: &|_| None,
        filters: &|_| None,
        clips: &|_| None,
        scroll: &BTreeMap::new(),
        page: (0.0, 0.0),
        images: &BTreeMap::new(),
        focus: None,
        selection: None,
        caret_upstream: false,
        pointer: None,
        controls: &BTreeMap::new(),
        chosen: &BTreeMap::new(),
        menu: None,
    };
    let records = Rc::new(RefCell::new(Vec::new()));
    let mut painter = Painter::new(
        p.text().clone(),
        1.0,
        Box::new(Capturing(Rc::clone(&records))),
    );
    painter.paint(&scene, (240.0, 260.0)).unwrap();
    let records = records.borrow();
    assert_eq!(records.len(), 3, "{records:?}");
    assert_eq!(records[0].0, NativeKind::WebView);
    assert_eq!(records[0].1["testId"], serde_json::json!("deck-frame"));
    assert_eq!(records[1].1["testId"], serde_json::Value::Null);
    assert_eq!(records[2].1["testId"], serde_json::Value::Null);
}
