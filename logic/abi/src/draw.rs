//! Canvas 2D draws across the module seam (LLP 1056 D1, D4 and LLP 1071 §7).
//! Native hosts with a replaced dylib and the web's JS target ask the module
//! to draw a surface and replay the returned lists. The separate export
//! [`crate::export_draw!`] lets modules without draws omit the recorder.
//!
//! Request (after the ABI header, op 5): `u8` 0 draw / 1 retire, the canvas
//! lifetime (`u64`); a draw adds its generation (`u32`), sequence (`u64`),
//! surface name, arguments (a value list), authored names (a string list),
//! the frame (time, mounted, cause bits, width, height, pixel width and
//! height, scale), the canvas node's `currentColor` (`u8` flag, then r, g,
//! b as `u8` and alpha as `f64`) and a `u8` of flags. Bit 0 is `rtl`,
//! bit 1 is `display-p3`, bit 2 means the host reads the draw's notes, and
//! bit 3 means the host exchanges image handles (the request appends a count
//! of decoded `(src, width, height)` entries, and the reply appends a count
//! of image handle strings the draw asked for).
//!
//! A reply (op 5) carries the lists (a count, then bytes each), a `u8` that
//! is 1 to request another frame and 0 otherwise, and a `u8` indicating a
//! throw, followed by its message if present. If request bit 2 is set, the
//! draw's notes (a count, then strings) follow the throw; if request bit 3 is
//! set, the requested image handles (a count, then strings) follow. Retirement
//! replies carry a zero list count and two zero bytes.

use super::{bytes, end, error, finish, header, read_bytes, reader};
use exact_plan::{bytes::Reader, Value};
use exact_runner::exact_canvas::{
    font::Estimate, Causes, Context2d, Env, Frame, ImageSlot, Images, RawMetrics, Rgba, TextEngine,
    TextRun,
};
use exact_runner::{DataSource, DrawReply, DrawRequest, Drawn};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

/// The draw export's version: 2 keeps the recorders in the session and
/// returns the draw's notes and image requests to a host that asks.
pub const DRAW_ABI: u32 = 2;

const NOTES: u8 = 1 << 2;
const IMAGES: u8 = 1 << 3;
const TEXT_NOTED: u8 = 1;
const IMAGE_NOTED: u8 = 2;
const TEXT_ESTIMATE: &str =
    "the draw measured text by estimate: the module seam carries no platform text engine yet";
const IMAGE_UNAVAILABLE: &str =
    "the draw asked for an image, which the module seam does not carry yet";

/// The recorders a module keeps, one per canvas lifetime, each for the
/// generation it was made in (a context's state persists across draws
/// within a generation, as a canvas element's does). A page has a few
/// canvases: a list, where a map would cost the module its code.
#[derive(Default)]
struct Recorders(Vec<(u64, u32, Context2d, u8)>);

/// The module's text engine. No platform text engine crosses this seam
/// (LLP 1056 D8), so it measures as [`Estimate`] does and records that a
/// draw asked, for the reply to say.
#[derive(Default)]
struct TrackedEstimate(AtomicBool);

impl TextEngine for TrackedEstimate {
    fn measure(&self, run: &TextRun<'_>) -> RawMetrics {
        self.0.store(true, Ordering::Relaxed);
        Estimate.measure(run)
    }
}

/// Host-supplied decoded image sizes for one draw, recording every handle the
/// draw asked for so the host can decode missing handles and renew `app:/`
/// subscriptions.
struct DrawImages {
    known: Vec<(String, (u32, u32))>,
    asked: Mutex<Vec<String>>,
}

impl Images for DrawImages {
    fn size(&self, _canvas: u64, src: &str) -> Option<(u32, u32)> {
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        if !asked.iter().any(|s| s == src) {
            asked.push(src.to_string());
        }
        drop(asked);
        self.known
            .iter()
            .find(|(s, (w, h))| s == src && *w > 0 && *h > 0)
            .map(|(_, size)| *size)
    }
}

/// Encode a draw request that asks for notes.
pub fn draw_request(r: &DrawRequest<'_>) -> Result<Vec<u8>, String> {
    let mut w = header(5);
    w.u8(0);
    w.u64(r.canvas);
    w.u32(r.generation);
    w.u64(r.seq);
    w.string(r.surface);
    Value::list(r.args.to_vec()).encode(&mut w);
    w.u32(r.names.len() as u32);
    for n in r.names {
        w.string(n);
    }
    let f = &r.frame;
    for v in [f.time, f.mounted] {
        w.f64(v);
    }
    w.u8(f.cause.0);
    w.f64(f.width);
    w.f64(f.height);
    w.u32(f.pixel_width);
    w.u32(f.pixel_height);
    w.f64(f.scale);
    match r.current_color {
        Some(c) => {
            w.u8(1);
            for v in [c.r, c.g, c.b] {
                w.u8(v);
            }
            w.f64(c.a);
        }
        None => w.u8(0),
    }
    w.u8(u8::from(r.rtl) | (u8::from(r.p3) << 1) | NOTES);
    finish(w)
}

/// Encode a request to drop a canvas's recorder.
pub fn retire_request(canvas: u64) -> Result<Vec<u8>, String> {
    let mut w = header(5);
    w.u8(1);
    w.u64(canvas);
    finish(w)
}

/// Decode a draw reply's lists, frame request, thrown message and notes.
/// A retirement reply ends after the throw flag.
pub fn read_draw_reply(data: &[u8]) -> Result<DrawReply, String> {
    let mut r = reader(data)?;
    if r.u8().map_err(error)? != 5 {
        return Err("expected a draw reply".into());
    }
    let n = r.count().map_err(error)?;
    let lists = (0..n)
        .map(|_| read_bytes(&mut r).map(<[u8]>::to_vec))
        .collect::<Result<Vec<_>, _>>()?;
    let wants_frame = r.u8().map_err(error)? == 1;
    let message = match r.u8().map_err(error)? {
        0 => None,
        _ => Some(r.string().map_err(error)?),
    };
    let notes = if r.is_empty() {
        Vec::new()
    } else {
        (0..r.count().map_err(error)?)
            .map(|_| r.string().map_err(error))
            .collect::<Result<Vec<_>, _>>()?
    };
    end(&r)?;
    Ok(DrawReply {
        lists,
        wants_frame,
        error: message,
        notes,
    })
}

fn frame(r: &mut Reader<'_>) -> Result<Frame, String> {
    let (time, mounted) = (r.f64().map_err(error)?, r.f64().map_err(error)?);
    let cause = Causes(r.u8().map_err(error)?);
    let (width, height) = (r.f64().map_err(error)?, r.f64().map_err(error)?);
    let (pixel_width, pixel_height) = (r.u32().map_err(error)?, r.u32().map_err(error)?);
    Ok(Frame {
        time,
        mounted,
        cause,
        width,
        height,
        pixel_width,
        pixel_height,
        scale: r.f64().map_err(error)?,
    })
}

impl<D: DataSource> super::Session<D> {
    /// Record a canvas draw or retire its recorder and write the reply to this session's output.
    pub fn draw(&mut self, input: &[u8]) -> Result<(), String> {
        let mut r = reader(input)?;
        if r.u8().map_err(error)? != 5 {
            return Err("expected a draw request".into());
        }
        let kind = r.u8().map_err(error)?;
        let canvas = r.u64().map_err(error)?;
        let mut w = header(5);
        if kind == 1 {
            end(&r)?;
            if let Some(recorders) = &mut self.recorders {
                let recorders = &mut recorders.downcast_mut::<Recorders>().unwrap().0;
                if let Some(at) = recorders.iter().position(|r| r.0 == canvas) {
                    let (_, generation, _, _) = recorders.swap_remove(at);
                    self.data.canvases_retired(&[(canvas, generation)]);
                }
            }
            w.u32(0);
            w.u8(0);
            w.u8(0);
            self.output = finish(w)?;
            return Ok(());
        }
        let generation = r.u32().map_err(error)?;
        let seq = r.u64().map_err(error)?;
        let surface = r.string().map_err(error)?;
        let Value::List(args) = Value::decode(&mut r).map_err(error)? else {
            return Err("arguments must be a list".into());
        };
        let names = (0..r.count().map_err(error)?)
            .map(|_| r.string().map_err(error))
            .collect::<Result<Vec<_>, _>>()?;
        let frame = frame(&mut r)?;
        let current_color = match r.u8().map_err(error)? {
            0 => None,
            _ => Some(Rgba {
                r: r.u8().map_err(error)?,
                g: r.u8().map_err(error)?,
                b: r.u8().map_err(error)?,
                a: r.f64().map_err(error)?,
            }),
        };
        let flags = r.u8().map_err(error)?;
        let (rtl, p3) = (flags & 1 == 1, flags & 2 == 2);
        let wants_notes = flags & NOTES != 0;
        let wants_images = flags & IMAGES != 0;
        let known_images = if wants_images {
            (0..r.count().map_err(error)?)
                .map(|_| {
                    Ok((
                        r.string().map_err(error)?,
                        (r.u32().map_err(error)?, r.u32().map_err(error)?),
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?
        } else {
            Vec::new()
        };
        end(&r)?;
        let recorders = self
            .recorders
            .get_or_insert_with(|| Box::<Recorders>::default())
            .downcast_mut::<Recorders>()
            .unwrap();
        let at = match recorders.0.iter().position(|r| r.0 == canvas) {
            Some(at) => at,
            None => {
                recorders.0.push((canvas, generation, Context2d::new(), 0));
                recorders.0.len() - 1
            }
        };
        let slot = &mut recorders.0[at];
        if slot.1 != generation {
            self.data.canvases_retired(&[(canvas, slot.1)]);
            *slot = (canvas, generation, Context2d::new(), 0);
        }
        let (_, _, ctx, noted) = slot;
        let text = wants_notes.then(|| Arc::new(TrackedEstimate::default()));
        let draw_images = wants_images.then(|| {
            Arc::new(DrawImages {
                known: known_images,
                asked: Mutex::new(Vec::new()),
            })
        });
        let images: ImageSlot = match &draw_images {
            Some(table) => Arc::new(Mutex::new(Some(table.clone() as Arc<dyn Images>))),
            None => ImageSlot::default(),
        };
        ctx.set_env(Env {
            canvas,
            text: text
                .as_ref()
                .map(|text| text.clone() as Arc<dyn TextEngine>),
            images: images.clone(),
            current_color,
            rtl,
            p3,
        });
        // A Rust `draw` takes `args`. No types cross this seam, so the JSON
        // form, which no TypeScript draw reached through it reads, has
        // records by position.
        let mut args_json = String::from(if names.is_empty() { "[" } else { "{" });
        for (i, v) in args.iter().enumerate() {
            if i > 0 {
                args_json.push(',');
            }
            if let Some(name) = names.get(i) {
                exact_runner::json::quote(name, &mut args_json);
                args_json.push(':');
            }
            exact_runner::json::untyped_json(v, &mut args_json);
        }
        args_json.push(if names.is_empty() { ']' } else { '}' });
        let request = DrawRequest {
            canvas,
            generation,
            seq,
            surface: &surface,
            args: &args,
            names: &names,
            args_json: &args_json,
            frame,
            current_color,
            rtl,
            p3,
        };
        let mut reply = match self.data.draw(&request, ctx) {
            Drawn::Now(reply) => reply,
            Drawn::Later | Drawn::Lost => DrawReply {
                error: Some("a module draw answers now".into()),
                ..Default::default()
            },
        };
        w.u32(reply.lists.len() as u32);
        for l in &reply.lists {
            bytes(&mut w, l);
        }
        w.u8(u8::from(reply.wants_frame));
        match &reply.error {
            Some(e) => {
                w.u8(1);
                w.string(e);
            }
            None => w.u8(0),
        }
        if wants_notes {
            if *noted & TEXT_NOTED == 0 && text.is_some_and(|text| text.0.load(Ordering::Relaxed)) {
                *noted |= TEXT_NOTED;
                reply.notes.push(TEXT_ESTIMATE.into());
            }
            if !wants_images
                && *noted & IMAGE_NOTED == 0
                && images.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            {
                *noted |= IMAGE_NOTED;
                reply.notes.push(IMAGE_UNAVAILABLE.into());
            }
            w.u32(reply.notes.len() as u32);
            for note in &reply.notes {
                w.string(note);
            }
        }
        if let Some(table) = draw_images {
            let asked = table.asked.lock().unwrap_or_else(|e| e.into_inner());
            w.u32(asked.len() as u32);
            for src in asked.iter() {
                w.string(src);
            }
        }
        self.output = finish(w)?;
        Ok(())
    }
}

/// Export this module's Canvas 2D draws, beside [`crate::export!`]'s
/// exports for the same `$data`: `exact_logic_draw(session, ptr, len)`,
/// whose reply is read with `exact_logic_output` as a call's is.
#[macro_export]
macro_rules! export_draw {
    ($data:ty) => {
        #[no_mangle]
        pub extern "C" fn exact_logic_draw_abi() -> u32 {
            $crate::draw::DRAW_ABI
        }

        #[no_mangle]
        #[allow(clippy::missing_safety_doc)]
        pub unsafe extern "C" fn exact_logic_draw(session: usize, ptr: usize, len: u32) -> u32 {
            if session == 0 || ptr == 0 || len as usize > $crate::MAX_MESSAGE {
                return 1;
            }
            let input = std::slice::from_raw_parts(ptr as *const u8, len as usize);
            u32::from(
                (&mut *(session as *mut $crate::Session<$data>))
                    .draw(input)
                    .is_err(),
            )
        }
    };
}

#[cfg(test)]
#[path = "draw_tests.rs"]
mod tests;
