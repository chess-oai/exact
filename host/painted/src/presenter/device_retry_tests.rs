//! Refused device report retry (repeat and window change) and Android secondary
//! pointer bitmask differentiation (stylus fine-only vs hovering pointers).
use super::tests::{boot, facts, phone};
use super::*;

const NONE: u8 = 0;
const STYLUS: u8 = exact_runner::Preferences::EXTRA_FINE;
const HOVER_FINE: u8 =
    exact_runner::Preferences::EXTRA_FINE | exact_runner::Preferences::EXTRA_HOVER;

#[test]
fn refused_device_report_is_not_recorded_and_retries_when_resent_unchanged() {
    let source = r#"shape Media
  prefersReducedMotion: bool
  prefersColorScheme: string
component App
  state block: bool = true
  resource media = exactViewport() as shape Media
  derive guard = 1 / (block && media.prefersReducedMotion ? 0 : 1)
  action allow
    block = false
  view
    text `${media.prefersReducedMotion}|${media.prefersColorScheme}|${guard}` testId="facts"
"#;
    let mut p = boot(source);
    p.agent = false;
    let base = phone();
    assert!(p.set_device(&base).is_none());
    assert_eq!(p.device(), Some(&base));
    assert_eq!(facts(&p), "false|light|1");

    let reduced_dark = Device {
        reduced_motion: true,
        night: true,
        font_scale: 1.5,
        ..base.clone()
    };
    assert!(p.set_device(&reduced_dark).is_some());
    assert_eq!(
        p.device(),
        Some(&base),
        "refused device report must not overwrite Presenter::device"
    );
    assert_eq!(p.text_scale(), base.font_scale);
    assert_eq!(facts(&p), "false|light|1");

    // Once the refusal clears, resending the exact same Device commits it.
    p.host.runner_mut().act("allow", vec![]).unwrap();
    assert!(p.set_device(&reduced_dark).is_none());
    assert_eq!(p.device(), Some(&reduced_dark));
    assert_eq!(p.text_scale(), 1.5);
    assert_eq!(facts(&p), "true|dark|1");

    // Same via set_device_with_pointer: refused report is not cached, so repeating it commits.
    let mut p2 = boot(source);
    p2.agent = false;
    assert_eq!(p2.set_device_with_pointer(&base, NONE), (true, None));
    let (changed, err) = p2.set_device_with_pointer(&reduced_dark, STYLUS);
    assert!(!changed && err.is_some(), "{err:?}");
    assert_eq!(p2.device(), Some(&base));
    p2.host.runner_mut().act("allow", vec![]).unwrap();
    assert_eq!(
        p2.set_device_with_pointer(&reduced_dark, STYLUS),
        (true, None)
    );
    assert_eq!(p2.device(), Some(&reduced_dark));
    assert_eq!(facts(&p2), "true|dark|1");
}

#[test]
fn refused_device_report_retries_when_the_window_changes() {
    let source = r#"shape Media
  width: number
  orientationType: string
  prefersColorScheme: string
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.width < 500 && media.orientationType == "landscape-primary" ? 0 : 1)
  view
    text `${media.width}|${media.orientationType}|${media.prefersColorScheme}|${guard}` testId="facts"
"#;
    let portrait = Device {
        orientation: Some(exact_runner::ScreenOrientation::rotated(true, 0)),
        ..phone()
    };
    let landscape_dark = Device {
        orientation: Some(exact_runner::ScreenOrientation::rotated(true, 1)),
        night: true,
        ..portrait.clone()
    };

    // 1. Mobile shell window change (`set_window`) retries the refused device report.
    let mut p = boot(source);
    p.agent = false;
    assert!(p
        .set_window(Window {
            size: (360.0, 800.0),
            ..Default::default()
        })
        .is_none());
    assert!(p.set_device(&portrait).is_none());
    assert_eq!(facts(&p), "360|portrait-primary|light|1");

    assert!(p.set_device(&landscape_dark).is_some());
    assert_eq!(p.device(), Some(&portrait));
    assert_eq!(facts(&p), "360|portrait-primary|light|1");

    assert!(p
        .set_window(Window {
            size: (800.0, 360.0),
            ..Default::default()
        })
        .is_none());
    assert_eq!(p.device(), Some(&landscape_dark));
    assert!(p.dark());
    assert_eq!(facts(&p), "800|landscape-primary|dark|1");

    // 2. Desktop resize (`resize`) also retries a refused device report.
    let mut p2 = boot(source);
    p2.agent = false;
    assert!(p2.resize(360.0, 800.0).is_none());
    assert!(p2.set_device(&portrait).is_none());
    assert!(p2.set_device(&landscape_dark).is_some());
    assert_eq!(p2.device(), Some(&portrait));
    assert!(p2.resize(800.0, 360.0).is_none());
    assert_eq!(p2.device(), Some(&landscape_dark));
    assert_eq!(facts(&p2), "800|landscape-primary|dark|1");

    // 3. Reverting to the committed device clears the pending refused report so a later
    // window change does not resurrect the abandoned orientation.
    let mut p3 = boot(source);
    p3.agent = false;
    assert!(p3
        .set_window(Window {
            size: (360.0, 800.0),
            ..Default::default()
        })
        .is_none());
    assert!(p3.set_device(&portrait).is_none());
    assert!(p3.set_device(&landscape_dark).is_some());
    assert!(p3.set_device(&portrait).is_none());
    assert!(p3
        .set_window(Window {
            size: (800.0, 360.0),
            ..Default::default()
        })
        .is_none());
    assert_eq!(p3.device(), Some(&portrait));
    assert_eq!(facts(&p3), "800|portrait-primary|light|1");
}

#[test]
fn stylus_reports_fine_any_pointer_without_hover_and_transitions_cleanly_with_hovering_pointers() {
    let source = r#"shape Media
  pointer: string
  hover: string
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  view
    text `${media.pointer}|${media.hover}|${media.anyPointer.includes("coarse")}|${media.anyPointer.includes("fine")}|${media.anyHover}` testId="facts"
"#;
    // Launch with stylus only (EXTRA_FINE): fine pointer without hover.
    let mut config = crate::app::Config::from_env(&crate::test_plan(source), "{}");
    config.preferences = Some(phone().launch_preferences(STYLUS, false));
    let (mut p, error) = crate::app::boot_presenter_with_painter::<()>(
        &mut config,
        (400., 500.),
        PainterBoot::cpu(),
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.agent = false;
    assert_eq!(facts(&p), "coarse|none|true|true|none");
    assert_eq!(p.set_device_with_pointer(&phone(), STYLUS), (true, None));
    assert_eq!(facts(&p), "coarse|none|true|true|none");

    // Attaching a trackball/mouse alongside the stylus adds hover in one commit.
    let epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(HOVER_FINE), (true, None));
    assert_eq!(p.host().kernel().epoch(), epoch + 1);
    assert_eq!(facts(&p), "coarse|none|true|true|hover");

    // Unplugging the trackball/mouse while the stylus stays drops hover while keeping fine.
    let epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(STYLUS), (true, None));
    assert_eq!(p.host().kernel().epoch(), epoch + 1);
    assert_eq!(facts(&p), "coarse|none|true|true|none");

    // Removing the stylus returns to coarse-only.
    let epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert_eq!(p.host().kernel().epoch(), epoch + 1);
    assert_eq!(facts(&p), "coarse|none|true|false|none");

    // TV suppresses stylus EXTRA_FINE just like hovering pointers.
    let tv = Device {
        tv: true,
        touch: false,
        ..phone()
    };
    assert_eq!(p.set_device_with_pointer(&tv, STYLUS), (true, None));
    assert_eq!(facts(&p), "none|none|false|false|none");
    assert_eq!(p.set_fine_pointer(STYLUS), (false, None));
    assert_eq!(facts(&p), "none|none|false|false|none");
}
