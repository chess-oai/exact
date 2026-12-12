//! Resource ownership across a screenshot, a resizing canvas and a hidden window.
use super::*;
use exact_ink::device::{Submission, TextureDesc};
use exact_ink::instance::Frame;
use std::collections::HashMap;

type Native = exact_ink::device::Selected;
type Buffer = <Native as Device>::Buffer;

pub struct Counted {
    native: Native,
    textures: HashMap<TextureId, TextureDesc>,
    retired: Vec<(Submission, TextureDesc)>,
    created: usize,
    freed: usize,
    mips_generated: usize,
}

fn bytes(d: TextureDesc) -> u64 {
    (0..d.levels())
        .map(|level| {
            u64::from((d.width >> level).max(1))
                * u64::from((d.height >> level).max(1))
                * u64::from(d.format.channels())
        })
        .sum()
}

impl Counted {
    fn open() -> Option<Self> {
        Some(Self {
            native: crate::test_device(Native::from_env())?,
            textures: HashMap::new(),
            retired: Vec::new(),
            created: 0,
            freed: 0,
            mips_generated: 0,
        })
    }
    fn report(&mut self, phase: &str) -> u64 {
        self.completed().unwrap();
        let live: u64 = self.textures.values().copied().map(bytes).sum();
        let retiring: u64 = self.retired.iter().map(|(_, desc)| bytes(*desc)).sum();
        println!(
            "{phase}: owned={live}, retiring={retiring}, created={}, freed={}",
            self.created, self.freed
        );
        live + retiring
    }
}

macro_rules! forward {
    ($($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty;)+) => {
        $(fn $name(&mut self, $($arg: $ty),*) -> $ret { self.native.$name($($arg),*) })+
    };
}
impl Device for Counted {
    type Buffer = Buffer;
    fn info(&self) -> &Info {
        self.native.info()
    }
    fn max_texture_dimension(&self) -> u32 {
        self.native.max_texture_dimension()
    }
    fn create_buffer(&self, bytes: u64) -> Result<Buffer> {
        self.native.create_buffer(bytes)
    }
    fn last_use(&self, id: TextureId) -> Result<Submission> {
        self.native.last_use(id)
    }
    fn create_texture(&mut self, desc: TextureDesc) -> Result<TextureId> {
        let id = self.native.create_texture(desc)?;
        self.textures.insert(id, desc);
        self.created += 1;
        Ok(id)
    }
    fn resize_target(&mut self, id: TextureId, width: u32, height: u32) -> Result<TextureId> {
        let desc = self.textures[&id];
        if [desc.width, desc.height] == [width, height] {
            return Ok(id);
        }
        let next = self.create_target(width, height)?;
        self.retire_texture(id)?;
        Ok(next)
    }
    fn retire_texture(&mut self, id: TextureId) -> Result<()> {
        let last = self.last_use(id)?;
        self.native.retire_texture(id)?;
        self.retired
            .push((last, self.textures.remove(&id).unwrap()));
        Ok(())
    }
    fn completed(&mut self) -> Result<Submission> {
        let done = self.native.completed()?;
        let before = self.retired.len();
        self.retired.retain(|(last, _)| *last > done);
        self.freed += before - self.retired.len();
        Ok(done)
    }
    fn generate_mips(&mut self, id: TextureId) -> Result<Submission> {
        self.mips_generated += 1;
        self.native.generate_mips(id)
    }
    forward! {
        upload_buffer(buffer: &Buffer, offset: u64, data: &[u8]) -> Result<Submission>;
        upload_texture(id: TextureId, origin: [u32; 2], size: [u32; 2], data: &[u8]) -> Result<Submission>;
        upload_textures(uploads: &[exact_ink::device::TextureUpload]) -> Result<Submission>;
        copy_region(source: TextureId, origin: [u32; 2], target: TextureId, dst: [u32; 2], size: [u32; 2]) -> Result<Submission>;
        render(frame: &Frame, target: TextureId, clear: Option<[f64; 4]>) -> Result<Submission>;
        readback(id: TextureId) -> Result<Vec<u8>>;
        wait(submission: Submission) -> Result<()>;
        trim() -> Result<()>;
    }
}

fn report(ink: &mut Ink, phase: &str) -> u64 {
    assert!(ink.error.is_none(), "{:?}", ink.error);
    let Selected::Counted(d) = &mut ink.device else {
        unreachable!()
    };
    d.report(phase)
}

fn canvas(size: [u32; 2], draw: impl FnOnce(&exact_canvas::Context2d)) -> Arc<Pixmap> {
    let c = exact_canvas::Context2d::new();
    draw(&c);
    crate::canvas2d::replay(
        &c.take_lists(),
        (size[0] as f32, size[1] as f32),
        1.,
        &crate::canvas2d::Env {
            images: &Default::default(),
            text: None,
        },
    )
    .unwrap()
    .unwrap()
}

#[test]
fn visible_trim_preserves_the_compose_target_for_presentation() {
    let Some(device) = Counted::open() else {
        return;
    };
    let mut ink = Ink::from_device(Selected::Counted(Box::new(device)));
    ink.begin(64., 48., 1.);
    ink.push_opacity(0.5);
    ink.fill(
        &Shape::rect((0., 0., 64., 48.)),
        [40, 80, 120, 255],
        Transform::identity(),
    );
    ink.pop_opacity();
    let pixels = ink.finish().unwrap();
    let target = ink.target.unwrap();
    ink.trim(false);
    assert_eq!(
        ink.target,
        Some(target),
        "the visible frame can still repeat"
    );
    assert_eq!(report(&mut ink, "visible after trim"), 64 * 48 * 4);
    assert_eq!(ink.device.readback(target).unwrap(), pixels.data());
}

#[test]
fn large_canvases_release_drawing_storage_when_hidden() {
    let Some(device) = Counted::open() else {
        return;
    };
    let mut ink = Ink::from_device(Selected::Counted(Box::new(device)));
    let desktop = canvas([6000, 1440], |c| {
        let mut pixels = c.create_image_data_with_sw_and_sh(6000., 1440.).unwrap();
        for p in pixels.data.as_chunks_mut::<4>().0 {
            *p = [24, 48, 96, 255];
        }
        c.put_image_data(&pixels, 0., 0.).unwrap();
    });
    let mut overlay = None;
    for frame in 0..16 {
        if frame > 0 {
            let size = [1000 + frame.min(10) * 90, 600 + frame.min(10) * 40];
            overlay = Some(canvas(size, |c| {
                c.clear_rect(0., 0., f64::from(size[0]), f64::from(size[1]));
                if frame > 10 {
                    c.set_stroke_style_str("#ff0000");
                    c.set_line_width(4.);
                    c.stroke_rect(10., 10., 1600., 300.);
                }
            }));
        }
        ink.begin(6000., 1440., 1.);
        ink.canvas(&desktop, (0., 0., 6000., 1440.), &[], Transform::identity());
        if let Some(p) = &overlay {
            ink.canvas(
                p,
                (0., 0., p.width() as f32, p.height() as f32),
                &[],
                Transform::identity(),
            );
        }
        let pixels = ink.finish().unwrap();
        assert_eq!(pixels.pixel(5900, 1300).unwrap().red(), 24);
        if frame > 10 {
            assert_eq!(pixels.pixel(10, 100).unwrap().red(), 255);
        }
        if frame == 0 {
            report(&mut ink, "shown");
        }
    }
    let scene = report(&mut ink, "drawn");
    ink.trim(true);
    let hidden = report(&mut ink, "hidden");
    assert_eq!(scene, (6000 * 1440 * 2 + 1900 * 1000) * 4);
    assert_eq!(hidden, 0, "hidden without another paint");
    // An app can keep its CPU capture while the hidden painter releases its copy.
    assert_eq!(desktop.pixel(5900, 1300).unwrap().red(), 24);
    ink.begin(6000., 1440., 1.);
    ink.fill(
        &Shape::rect((0., 0., 6000., 1440.)),
        [40, 80, 120, 255],
        Transform::identity(),
    );
    assert_eq!(ink.finish().unwrap().pixel(100, 100).unwrap().red(), 40);
}

#[test]
fn large_layers_keep_one_set_of_targets_across_submitted_frames() {
    let Some(device) = Counted::open() else {
        return;
    };
    let mut ink = Ink::from_device(Selected::Counted(Box::new(device)));
    for frame in 0..3 {
        ink.begin(6000., 1440., 1.);
        for layer in 0..6 {
            ink.push_opacity(0.5);
            ink.fill(
                &Shape::rect((0., 0., 6000., 1440.)),
                [frame * 40, layer * 30, 90, 255],
                Transform::identity(),
            );
            ink.pop_opacity();
        }
        ink.flush().unwrap();
        report(&mut ink, "six submitted layers");
    }
    let targets = ink.pool.retained();
    let pixels = ink.finish().unwrap();
    assert!((78..=85).contains(&pixels.pixel(100, 100).unwrap().red()));
    assert_eq!(report(&mut ink, "layers drawn"), 7 * 6000 * 1440 * 4);
    ink.trim(true);
    assert_eq!(report(&mut ink, "layers hidden"), 0);
    assert_eq!(targets, 6);
}

#[test]
fn idle_bitmaps_stay_bounded_drop_with_their_decodes_and_clear_on_trim() {
    let Some(device) = Counted::open() else {
        return;
    };
    let session = exact_raster::Gate::new().session();
    let make = || {
        let [w, h] = [256u32, 192];
        let charge = u64::from(w) * u64::from(h) * 4;
        let reservation = session.reserve_allocation(charge).unwrap();
        let picture = Arc::new(Bitmap::new(
            Pixmap::new(w, h).unwrap(),
            (w, h),
            reservation.charge(),
        ));
        reservation.commit(charge).unwrap();
        picture
    };
    let mip_bytes = bytes(TextureDesc {
        mipmapped: true,
        ..TextureDesc::rgba(256, 192)
    });
    let mut ink = Ink::from_device(Selected::Counted(Box::new(device)));
    let mut pictures: Vec<_> = (0..36).map(|_| make()).collect();
    for picture in &pictures {
        ink.begin(64., 48., 1.);
        ink.image(
            picture,
            (0., 0., 64., 48.),
            &[],
            Transform::identity(),
            None,
            exact_kernel::ImageRendering::Auto,
        );
        ink.finish().unwrap();
    }
    let compose = 64 * 48 * 4;
    // Empty frame moves the last active bitmap into idle, capped at 8 MiB (32 x 256x192 mips).
    ink.begin(64., 48., 1.);
    ink.finish().unwrap();
    let capped = report(&mut ink, "idle capped");
    assert_eq!(capped, compose + 32 * mip_bytes);

    // Dropping external Arcs retires their idle GPU textures on the next frame begin.
    pictures.clear();
    ink.begin(64., 48., 1.);
    ink.finish().unwrap();
    assert_eq!(report(&mut ink, "after decode drop"), compose);

    // Visible and hidden trims both clear idle textures immediately.
    let kept = make();
    ink.begin(64., 48., 1.);
    ink.image(
        &kept,
        (0., 0., 64., 48.),
        &[],
        Transform::identity(),
        None,
        exact_kernel::ImageRendering::Auto,
    );
    ink.finish().unwrap();
    ink.begin(64., 48., 1.);
    ink.finish().unwrap();
    assert_eq!(report(&mut ink, "one idle"), compose + mip_bytes);
    ink.trim(false);
    assert_eq!(report(&mut ink, "visible trim"), compose);

    ink.begin(64., 48., 1.);
    ink.image(
        &kept,
        (0., 0., 64., 48.),
        &[],
        Transform::identity(),
        None,
        exact_kernel::ImageRendering::Auto,
    );
    ink.finish().unwrap();
    ink.trim(true);
    assert_eq!(report(&mut ink, "hidden trim"), 0);
}

#[test]
fn non_minified_bitmaps_skip_mips_and_upgrade_when_minified() {
    let Some(device) = Counted::open() else {
        return;
    };
    let session = exact_raster::Gate::new().session();
    let [w, h] = [256u32, 192];
    let charge = u64::from(w) * u64::from(h) * 4;
    let reservation = session.reserve_allocation(charge).unwrap();
    let mut pix = Pixmap::new(w, h).unwrap();
    pix.fill(tiny_skia::Color::from_rgba8(40, 120, 200, 255));
    let picture = Arc::new(Bitmap::new(pix, (w, h), reservation.charge()));
    reservation.commit(charge).unwrap();

    let mut ink = Ink::from_device(Selected::Counted(Box::new(device)));
    let mips = |ink: &Ink| match &ink.device {
        Selected::Counted(d) => d.mips_generated,
        _ => unreachable!(),
    };
    // Drawn at >= 0.5x on both axes: no mip chain generated.
    ink.begin(256., 192., 1.);
    ink.image(
        &picture,
        (0., 0., 200., 150.),
        &[],
        Transform::identity(),
        None,
        exact_kernel::ImageRendering::Auto,
    );
    let out = ink.finish().unwrap();
    assert_eq!(mips(&ink), 0);
    assert_eq!(out.pixel(50, 50).unwrap().green(), 120);

    // Drawn at < 0.5x: upgrades to a mipmapped texture once.
    ink.begin(256., 192., 1.);
    ink.image(
        &picture,
        (0., 0., 64., 48.),
        &[],
        Transform::identity(),
        None,
        exact_kernel::ImageRendering::Auto,
    );
    let out = ink.finish().unwrap();
    assert_eq!(mips(&ink), 1);
    assert_eq!(out.pixel(16, 16).unwrap().green(), 120);

    // Drawing full-size again reuses the existing mipmapped texture with no extra upload.
    ink.begin(256., 192., 1.);
    ink.image(
        &picture,
        (0., 0., 200., 150.),
        &[],
        Transform::identity(),
        None,
        exact_kernel::ImageRendering::Auto,
    );
    let _ = ink.finish().unwrap();
    assert_eq!(mips(&ink), 1);
}
