//! Natural-size semantics and allocation lifetime across native consumers.
use exact_kernel::ObjectFit;
use exact_painted::paint::object_fit;

#[test]
fn sampled_raster_does_not_change_object_fit_natural_geometry() {
    // A 100x50 sampled bitmap is still a 4000x2000 natural image.
    let natural = (4000, 2000);
    let content = (10., 20., 200., 200.);
    let position = exact_kernel::object::Position::default();
    let env = exact_kernel::Env::default();
    assert_eq!(
        object_fit(natural, ObjectFit::None, &position, content, &env),
        Some((-1890., -880., 4000., 2000.))
    );
    assert_eq!(
        object_fit(natural, ObjectFit::ScaleDown, &position, content, &env),
        Some((10., 70., 200., 100.))
    );
    assert_eq!(
        object_fit(natural, ObjectFit::Contain, &position, content, &env),
        Some((10., 70., 200., 100.))
    );
    assert_eq!(
        object_fit(natural, ObjectFit::Cover, &position, content, &env),
        Some((-90., 20., 400., 200.))
    );
    assert_eq!(
        object_fit(natural, ObjectFit::Fill, &position, content, &env),
        Some(content)
    );
    assert_eq!(
        object_fit(
            natural,
            ObjectFit::ScaleDown,
            &position,
            (0., 0., 8000., 8000.),
            &env
        ),
        Some((2000., 3000., 4000., 2000.))
    );
}

#[test]
fn sampled_pixels_keep_natural_auto_axes_and_min_max_layout() {
    use exact_painted::{presenter::PainterChoice, Presenter};

    use std::io::Write;
    use std::time::Duration;
    let dir = std::env::temp_dir().join(format!("exact-natural-layout-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut encoder = png::Encoder::new(
        std::fs::File::create(dir.join("large.png")).unwrap(),
        4000,
        2000,
    );
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    {
        let mut stream = writer.stream_writer().unwrap();
        let row: Vec<u8> = (0..4000).flat_map(|_| [21, 80, 130, 255]).collect();
        for _ in 0..2000 {
            stream.write_all(&row).unwrap();
        }
        stream.finish().unwrap();
    }
    writer.finish().unwrap();
    for (attrs, expected) in [
        ("width=100", (100., 50.)),
        ("height=90", (180., 90.)),
        ("max-width=300", (300., 150.)),
        ("width=100 min-width=180 max-width=250", (180., 90.)),
    ] {
        // A non-stretching flex item tests the image's own natural axes;
        // LLP1011 declares bare block auto-width stretching separately.
        let plan = contract::compile(&format!(
            "component App\n  view\n    column align-items=\"flex-start\"\n      image \"large.png\" {attrs} testId=\"photo\"\n"
        ))
        .unwrap();
        let (mut presenter, error) = Presenter::boot_with(
            &plan.encode(),
            (),
            (800., 600.),
            1.,
            dir.clone(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        presenter.wait_images(Duration::from_secs(3));
        let kernel = presenter.host().kernel();
        let key = kernel.find_by_test_id("photo")[0];
        let node = kernel.node_by_key(key).unwrap();
        assert_eq!((node.frame.width, node.frame.height), expected, "{attrs}");
        let image = &presenter.images().bitmaps[&node.id];
        assert_eq!(image.natural(), (4000, 2000));
        assert!(
            image.width() < 4000,
            "the test must actually use sampled pixels"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_zoomed_image_paints_the_source_pixels_when_they_fit_the_screen_pixels() {
    use exact_painted::{presenter::PainterChoice, Presenter};
    use std::time::Duration;

    let dir = std::env::temp_dir().join(format!("exact-zoom-stripes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut pixels = tiny_skia::Pixmap::new(800, 800).unwrap();
    for (i, pixel) in pixels
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .enumerate()
    {
        let tone = if i % 2 == 0 { 0 } else { 255 };
        *pixel = [tone, tone, tone, 255];
    }
    pixels.save_png(dir.join("stripes.png")).unwrap();
    let plan = contract::compile(
        r#"component App
  state zoom = 1
  action enlarge
    zoom = 4
  view
    column
      scroll width=300 height=300 -exact-max-zoom=4 scrollZoom=zoom
        image "stripes.png" width=200 height=200
      button "Enlarge" testId="enlarge" press=enlarge
"#,
    )
    .unwrap();
    let mut choices = vec![PainterChoice::Cpu];
    if exact_painted::gpu::Gpu::new().is_ok() {
        choices.push(PainterChoice::Gpu);
    }
    if exact_painted::ink::Ink::new().is_ok() {
        choices.push(PainterChoice::Ink);
    }
    let alternates = |frame: &tiny_skia::Pixmap| {
        let row: Vec<_> = (64..96)
            .map(|x| frame.pixel(x, 128).unwrap().demultiply().red())
            .collect();
        row.windows(2)
            .all(|p| p[0].min(p[1]) <= 8 && p[0].max(p[1]) >= 247)
    };
    for choice in choices {
        let (mut p, error) =
            Presenter::boot_with(&plan.encode(), (), (300., 350.), 1., dir.clone(), choice)
                .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.wait_images(Duration::from_secs(30));
        assert!(!alternates(&p.frame()), "{choice:?} at 1×");
        let k = p.host().kernel();
        let id = k.node_by_key(k.find_by_test_id("enlarge")[0]).unwrap().id;
        p.tap(id).unwrap();
        p.frame();
        p.wait_images(Duration::from_secs(30));
        assert!(alternates(&p.frame()), "{choice:?} at 4×");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn raster_tint_preserves_alpha_background_and_border_in_both_painters() {
    use exact_painted::{presenter::PainterChoice, Presenter};

    use std::time::Duration;
    let dir = std::env::temp_dir().join(format!("exact-raster-tint-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut pixels = tiny_skia::Pixmap::new(12, 4).unwrap();
    for row in pixels.data_mut().as_chunks_mut::<{ 12 * 4 }>().0 {
        for (i, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel.copy_from_slice(match i / 4 {
                0 => &[0, 0, 255, 255],
                1 => &[0, 0, 128, 128],
                _ => &[0, 0, 0, 0],
            });
        }
    }
    pixels.save_png(dir.join("alpha.png")).unwrap();
    let plan = contract::compile(
        r##"component App
  state dark = false
  action flip
    dark = not dark
    setScheme(dark ? "light" : "dark")
  view
    column align-items="flex-start"
      image "alpha.png" testId="mark" width=12 height=4 padding=4 border-width=2 border-style="solid" border-color="#00ff00" background-color="#ffffff" -exact-tint-color="light-dark(#ff0000, #00000080)"
      button "Flip" testId="flip" press=flip
"##,
    ).unwrap();
    let mut choices = vec![PainterChoice::Cpu];
    if exact_painted::gpu::Gpu::new().is_ok() {
        choices.push(PainterChoice::Gpu);
    }
    if exact_painted::ink::Ink::new().is_ok() {
        choices.push(PainterChoice::Ink);
    }
    let mut failures = Vec::new();
    for choice in choices {
        let (mut p, error) =
            Presenter::boot_with(&plan.encode(), (), (80., 60.), 1., dir.clone(), choice).unwrap();
        assert!(error.is_none(), "{error:?}");
        p.wait_images(Duration::from_secs(3));
        for (dark, expected) in [
            (false, [[255, 0, 0], [255, 127, 127]]),
            (true, [[127, 127, 127], [191, 191, 191]]),
        ] {
            if dark {
                let k = p.host().kernel();
                let id = k.node_by_key(k.find_by_test_id("flip")[0]).unwrap().id;
                p.tap(id).unwrap();
                p.run_commands(|| ());
            }
            let frame = p.frame();
            for ((x, y), expected) in [
                ((0, 7), [0, 255, 0]),
                ((3, 7), [255; 3]),
                ((7, 7), expected[0]),
                ((11, 7), expected[1]),
                ((15, 7), [255; 3]),
            ] {
                let pixel = frame.pixel(x, y).unwrap().demultiply();
                let actual = [pixel.red(), pixel.green(), pixel.blue()];
                if actual
                    .into_iter()
                    .zip(expected)
                    .any(|(a, b)| a.abs_diff(b) > 1)
                {
                    failures.push(format!(
                        "{choice:?} dark={dark} ({x},{y}): {actual:?} != {expected:?}"
                    ));
                }
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_bordered_rounded_picture_ends_at_the_borders_inner_curve() {
    use exact_painted::{presenter::PainterChoice, Presenter};

    use std::time::Duration;
    // CSS Backgrounds 3 §5.3: replaced content is clipped to the content
    // edge's curve, each radius less the border beside it. The ring is
    // 24 to 30 points from the centre, on the diagonals too.
    let dir = std::env::temp_dir().join(format!("exact-picture-ring-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut pixels = tiny_skia::Pixmap::new(48, 48).unwrap();
    pixels.fill(tiny_skia::Color::from_rgba8(0, 0, 255, 255));
    pixels.save_png(dir.join("blue.png")).unwrap();
    let plan = contract::compile(
        r##"component App
  view
    column align-items="flex-start"
      image "blue.png" width=60 height=60 box-sizing="border-box" border-style="solid" border-width=6 border-color="#ff0000" border-radius="50%"
"##,
    )
    .unwrap();
    let mut choices = vec![PainterChoice::Cpu];
    if exact_painted::gpu::Gpu::new().is_ok() {
        choices.push(PainterChoice::Gpu);
    }
    if exact_painted::ink::Ink::new().is_ok() {
        choices.push(PainterChoice::Ink);
    }
    let mut failures = Vec::new();
    for choice in choices {
        let (mut p, error) =
            Presenter::boot_with(&plan.encode(), (), (80., 80.), 1., dir.clone(), choice).unwrap();
        assert!(error.is_none(), "{error:?}");
        p.wait_images(Duration::from_secs(3));
        let frame = p.frame();
        for ((x, y), expected) in [
            ((30, 3), [255, 0, 0]),
            ((3, 30), [255, 0, 0]),
            ((11, 11), [255, 0, 0]),
            ((49, 11), [255, 0, 0]),
            ((48, 48), [255, 0, 0]),
            ((14, 14), [0, 0, 255]),
            ((30, 30), [0, 0, 255]),
        ] {
            let pixel = frame.pixel(x, y).unwrap().demultiply();
            let actual = [pixel.red(), pixel.green(), pixel.blue()];
            if actual
                .into_iter()
                .zip(expected)
                .any(|(a, b)| a.abs_diff(b) > 8)
            {
                failures.push(format!("{choice:?} ({x},{y}): {actual:?} != {expected:?}"));
            }
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A computed symbol that no role or icon token names (an icon the design
/// does not declare) draws nothing, and the journal says so once for each
/// source, in the words Apple's and the web's hosts use, however many frames
/// paint it. A role, an `sf/` name and an empty source say nothing.
#[test]
fn a_computed_symbol_that_draws_nothing_is_journalled_once_per_source() {
    use exact_painted::{presenter::PainterChoice, Presenter};
    use std::path::PathBuf;

    let source = r#"component App
  state names = ["paperclipx", "add", "icon.stapler", "sf/paperclipx", "", "paperclipx"]
  state step = 0
  action next
    step = step + 1
  view
    column
      image `symbol:${match names.at(step) { case some(n) => n, case none => "" }}` testId="icon"
      button "Next" press=next testId="next"
"#;
    let (mut p, error) = Presenter::boot_with(
        &contract::compile(source).unwrap().encode(),
        (),
        (400., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let next = p.host().kernel().find_by_test_id("next")[0];
    let next = p.host().kernel().node_by_key(next).unwrap().id;
    let said = |p: &mut Presenter<()>| {
        for _ in 0..3 {
            p.frame();
        }
        p.host()
            .runner()
            .journal()
            .filter(|l| l.contains("unknown symbol role"))
            .map(|l| l.split_once(' ').unwrap().1.to_owned())
            .collect::<Vec<_>>()
    };
    let refused = |name: &str| format!("image symbol:{name} refused: unknown symbol role");
    assert_eq!(said(&mut p), [refused("paperclipx")]);
    for _ in 0..5 {
        p.tap(next).unwrap();
    }
    assert_eq!(
        said(&mut p),
        [
            refused("paperclipx"),
            refused("icon.stapler"),
            refused("paperclipx")
        ]
    );
}
