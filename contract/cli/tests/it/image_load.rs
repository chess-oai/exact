//! An `image`'s `load` hands its action the source's natural size, an
//! `ImageLoadEvent`, when the action declares one more parameter; an
//! `iframe`'s hands none (LLP 1011 §2).

use crate::source::{boxed, Source};
use exact_kernel::{Kernel, ViewId};
use exact_plan::Value;
use exact_runner::{Event, Runner, RunnerError};

const APP: &str = r#"component App
  state seen = ""
  state bare = 0
  action loaded(which: string, e: ImageLoadEvent)
    seen = `${seen}${which} ${e.naturalWidth}x${e.naturalHeight};`
  action counted
    bare = bare + 1
  view
    column
      image "https://example.com/photo.png" load=loaded("photo") testId="photo"
      image "https://example.com/icon.png" load=counted testId="icon"
"#;

fn boot(src: &str) -> Runner<Source> {
    let plan = contract::compile(src).unwrap_or_else(|e| panic!("{e}"));
    Runner::boot(
        plan,
        boxed(()),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn view(r: &Runner<Source>, test_id: &str) -> ViewId {
    let key = r.kernel().find_by_test_id(test_id)[0];
    r.kernel().node_by_key(key).unwrap().id
}

#[test]
fn an_image_load_hands_the_natural_size_its_host_laid_the_image_out_by() {
    let mut r = boot(APP);
    let photo = view(&r, "photo");
    // The web lays the image out itself and hands the browser's size.
    r.dispatch(photo, Event::of_host_kind(8, "640,480").unwrap())
        .unwrap();
    // A native host reported it to the kernel before the load.
    r.kernel_mut()
        .set_intrinsic_size(photo, Some((32.0, 16.5)))
        .unwrap();
    r.dispatch(photo, Event::of_host_kind(8, "").unwrap())
        .unwrap();
    // None reported: HTML's `naturalWidth` of an image with no natural size.
    r.kernel_mut().set_intrinsic_size(photo, None).unwrap();
    r.dispatch(photo, Event::Load(None)).unwrap();
    assert_eq!(
        r.slot("seen"),
        Some(&Value::str("photo 640x480;photo 32x16.5;photo 0x0;"))
    );
    // An action that takes no record still runs.
    let icon = view(&r, "icon");
    r.dispatch(icon, Event::Load(None)).unwrap();
    assert_eq!(r.slot("bare"), Some(&Value::Number(1.0)));
    for bad in ["-1,2", "NaN,1", "1,Infinity", "1", "1,2,3", "a,b", ","] {
        assert!(Event::of_host_kind(8, bad).is_err(), "{bad:?}");
    }
}

#[test]
fn only_an_image_load_offers_the_record() {
    let taking = |tag: &str| {
        format!("component App\n  action got(e: ImageLoadEvent)\n    let w = e.naturalWidth\n  view\n    {tag} load=got\n")
    };
    let iframe = contract::compile(&taking("iframe src=\"https://example.com/\"")).unwrap_err();
    assert_eq!(iframe.id, "analyze-handler-arity", "{iframe}");
    assert!(iframe.message.contains("declare `action got`"), "{iframe}");
    assert!(!iframe.message.contains("ImageLoadEvent`"), "{iframe}");
    // The issue's case: a string where the record goes is named, with the fix.
    let wrong = "component App\n  state w = \"\"\n  action loaded(e: string)\n    w = e\n  view\n    image \"https://example.com/x.png\" load=loaded\n";
    let e = contract::compile(wrong).unwrap_err();
    assert_eq!(e.id, "analyze-handler-arity", "{e}");
    assert!(
        e.message.ends_with("declare `action loaded`, or `action loaded(event: ImageLoadEvent)` for its `ImageLoadEvent`"),
        "{e}"
    );
    contract::compile(&taking("image \"https://example.com/x.png\""))
        .unwrap_or_else(|e| panic!("{e}"));
}

/// A natural size carried to a `load` that is no image's is refused by name,
/// in a debug build as in a release one, and no action runs.
#[test]
fn a_natural_size_on_a_load_that_is_no_images_is_refused() {
    let mut r = boot("component App\n  state loads = 0\n  action loaded\n    loads = loads + 1\n  view\n    iframe src=\"https://example.com/\" load=loaded testId=\"frame\"\n");
    let frame = view(&r, "frame");
    let sized = r.dispatch(frame, Event::of_host_kind(8, "4,3").unwrap());
    assert!(
        matches!(sized, Err(RunnerError::InvalidEvent { event: "load" })),
        "{sized:?}"
    );
    assert_eq!(r.slot("loads"), Some(&Value::Number(0.0)));
    r.dispatch(frame, Event::of_host_kind(8, "").unwrap())
        .unwrap();
    assert_eq!(r.slot("loads"), Some(&Value::Number(1.0)));
}
