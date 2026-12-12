use super::*;
use crate::Session;
use exact_runner::{
    exact_canvas::{list, DrawError},
    DataError,
};

#[derive(Default)]
struct Painter {
    retired: Vec<(u64, u32)>,
    has_text_engine: bool,
}

const NOTE: &str = "a gradient from another canvas was ignored";

impl DataSource for Painter {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn draw_2d(
        &mut self,
        surface: &str,
        args: &[Value],
        ctx: &Context2d,
        frame: &Frame,
    ) -> Result<bool, DrawError> {
        self.has_text_engine = ctx.env().text.is_some();
        if surface == "square" {
            return Err("no such surface".into());
        }
        ctx.translate(1.0, 0.0)?;
        ctx.set_fill_style_str("#2980e6");
        ctx.fill_rect(0.0, 0.0, frame.width, args.len() as f64);
        if surface == "fill" || surface == "center" {
            if surface == "center" {
                ctx.set_text_align("center");
            }
            ctx.fill_text("text", 1.0, 10.0)?;
        }
        if matches!(surface, "measure" | "both" | "throw") {
            assert_eq!(ctx.measure_text("text")?.width, 20.0);
        }
        if matches!(surface, "image" | "both" | "throw") {
            ctx.draw_image_with_image_handle("station.png", 0.0, 0.0)?;
        }
        if surface == "image-and-pattern" {
            ctx.draw_image_with_image_handle("station.png", 1.0, 2.0)?;
            ctx.draw_image_with_image_handle("station.png", 3.0, 4.0)?;
            if let Some(pattern) = ctx.create_pattern_with_image_handle("tile.png", "repeat")? {
                ctx.set_fill_style_canvas_pattern(&pattern);
                ctx.fill_rect(0.0, 0.0, 8.0, 8.0);
            }
        }
        if matches!(surface, "both" | "throw") {
            let gradient = Context2d::new().create_linear_gradient(0.0, 0.0, 1.0, 1.0)?;
            ctx.set_fill_style_canvas_gradient(&gradient);
        }
        if surface == "throw" {
            return Err("draw stopped".into());
        }
        Ok(true)
    }

    fn canvases_retired(&mut self, retired: &[(u64, u32)]) {
        self.retired.extend_from_slice(retired);
    }
}

fn paint_request(generation: u32, surface: &str) -> Vec<u8> {
    draw_request(&DrawRequest {
        canvas: 7,
        generation,
        seq: 1,
        surface,
        args: &[Value::Number(1.0), Value::str("a")],
        names: &[],
        args_json: "[1,\"a\"]",
        frame: Frame {
            time: 0.0,
            mounted: 0.0,
            cause: Causes::MOUNT,
            width: 40.0,
            height: 20.0,
            pixel_width: 80,
            pixel_height: 40,
            scale: 2.0,
        },
        current_color: None,
        rtl: false,
        p3: false,
    })
    .unwrap()
}

fn paint(session: &mut Session<Painter>, generation: u32, surface: &str) -> DrawReply {
    session.draw(&paint_request(generation, surface)).unwrap();
    read_draw_reply(session.output()).unwrap()
}

#[test]
fn a_session_keeps_a_canvas_recorder_until_resize_or_retirement() {
    let mut session = Session::new(Painter::default());
    let retire = retire_request(7).unwrap();
    session.draw(&retire).unwrap();
    assert!(session.data.retired.is_empty());
    let first = paint(&mut session, 0, "dot");
    assert!(first.wants_frame && first.error.is_none());
    let transforms = |reply: &DrawReply| {
        reply
            .lists
            .iter()
            .flat_map(|l| list::records(l).unwrap())
            .filter(|r| r.op == list::Op::SetTransform)
            .map(|r| r.at(4))
            .collect::<Vec<_>>()
    };
    assert_eq!(transforms(&first), [1.0]);
    assert_eq!(transforms(&paint(&mut session, 0, "dot")), [2.0]);
    assert_eq!(transforms(&paint(&mut session, 1, "dot")), [1.0]);
    assert_eq!(session.data.retired, [(7, 0)]);
    session.draw(&retire).unwrap();
    assert_eq!(
        read_draw_reply(session.output()).unwrap(),
        DrawReply::default()
    );
    session.draw(&retire).unwrap();
    assert_eq!(session.data.retired, [(7, 0), (7, 1)]);
    let thrown = paint(&mut session, 2, "square");
    assert_eq!(thrown.error.as_deref(), Some("no such surface"));
    assert!(!thrown.wants_frame);
}

#[test]
fn a_new_session_starts_with_fresh_recorders() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Session<Painter>>();
    let mut session = Session::new(Painter::default());
    let first = paint(&mut session, 0, "dot");
    assert_ne!(paint(&mut session, 0, "dot"), first);
    drop(session);
    let mut session = Session::new(Painter::default());
    assert_eq!(paint(&mut session, 0, "dot"), first);
}

#[test]
fn notes_require_an_opt_in_on_the_wire() {
    let mut session = Session::new(Painter::default());
    for (surface, frame, thrown) in [("both", 1, None), ("throw", 0, Some("draw stopped"))] {
        let mut request = paint_request(0, surface);
        let flags = request.last_mut().unwrap();
        assert_ne!(*flags & NOTES, 0);
        *flags &= !NOTES;
        session.draw(&request).unwrap();
        let mut wire = reader(session.output()).unwrap();
        assert_eq!(wire.u8().unwrap(), 5);
        let count = wire.count().unwrap();
        assert!(count > 0);
        for _ in 0..count {
            read_bytes(&mut wire).unwrap();
        }
        assert_eq!(wire.u8().unwrap(), frame);
        assert_eq!(wire.u8().unwrap(), u8::from(thrown.is_some()));
        if let Some(thrown) = thrown {
            assert_eq!(wire.string().unwrap(), thrown);
        }
        assert!(wire.is_empty());
        let reply = read_draw_reply(session.output()).unwrap();
        assert_eq!(reply.error.as_deref(), thrown);
        assert_eq!(reply.wants_frame, frame == 1);
        assert!(reply.notes.is_empty());
    }
}

#[test]
fn draw_replies_report_each_missing_host_service_once_per_generation() {
    for (surface, notes) in [
        ("fill", &[][..]),
        ("center", &[TEXT_ESTIMATE][..]),
        ("measure", &[TEXT_ESTIMATE][..]),
        ("image", &[IMAGE_UNAVAILABLE][..]),
    ] {
        let mut session = Session::new(Painter::default());
        for (generation, expected) in [(0, notes), (0, &[][..]), (1, notes)] {
            let reply = paint(&mut session, generation, surface);
            assert!(session.data.has_text_engine, "{surface}");
            assert!(!reply.lists.is_empty(), "{surface}");
            if matches!(surface, "fill" | "center") {
                assert!(reply.lists.iter().any(|l| list::draws_text(l)));
            }
            assert!(reply.wants_frame, "{surface}");
            assert_eq!(reply.error, None, "{surface}");
            assert_eq!(reply.notes, expected, "{surface}");
        }
    }
    let mut session = Session::new(Painter::default());
    for notes in [&[NOTE, TEXT_ESTIMATE, IMAGE_UNAVAILABLE][..], &[NOTE][..]] {
        let thrown = paint(&mut session, 0, "throw");
        assert!(!thrown.lists.is_empty());
        assert!(!thrown.wants_frame);
        assert_eq!(thrown.error.as_deref(), Some("draw stopped"));
        assert_eq!(thrown.notes, notes);
    }
}

#[test]
fn draw_image_and_pattern_exchange_handles_over_the_draw_seam() {
    let request_with_images = |generation: u32,
                               surface: &str,
                               with_notes: bool,
                               known: &[(&str, (u32, u32))]|
     -> Vec<u8> {
        let mut bytes = paint_request(generation, surface);
        let flags = bytes.last_mut().unwrap();
        if !with_notes {
            *flags &= !NOTES;
        }
        *flags |= IMAGES;
        let mut w = exact_plan::bytes::Writer::default();
        w.u32(known.len() as u32);
        for &(src, (width, height)) in known {
            w.string(src);
            w.u32(width);
            w.u32(height);
        }
        bytes.extend_from_slice(&w.into_vec());
        bytes
    };
    let read_reply = |data: &[u8], with_notes: bool| -> (DrawReply, Vec<String>) {
        let mut r = reader(data).unwrap();
        assert_eq!(r.u8().unwrap(), 5);
        let lists = (0..r.count().unwrap())
            .map(|_| read_bytes(&mut r).unwrap().to_vec())
            .collect::<Vec<_>>();
        let wants_frame = r.u8().unwrap() == 1;
        let error = match r.u8().unwrap() {
            0 => None,
            _ => Some(r.string().unwrap()),
        };
        let notes = if with_notes {
            (0..r.count().unwrap())
                .map(|_| r.string().unwrap())
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        let images = (0..r.count().unwrap())
            .map(|_| r.string().unwrap())
            .collect::<Vec<_>>();
        end(&r).unwrap();
        (
            DrawReply {
                lists,
                wants_frame,
                error,
                notes,
            },
            images,
        )
    };
    let ops = |reply: &DrawReply| -> Vec<list::Op> {
        reply
            .lists
            .iter()
            .flat_map(|l| list::records(l).unwrap())
            .map(|r| r.op)
            .collect()
    };

    for with_notes in [false, true] {
        let mut session = Session::new(Painter::default());
        // Undecoded handles draw nothing, return deduplicated requests, and do not note unavailability.
        session
            .draw(&request_with_images(
                0,
                "image-and-pattern",
                with_notes,
                &[],
            ))
            .unwrap();
        let (first, asked) = read_reply(session.output(), with_notes);
        assert!(first.error.is_none());
        assert!(first.notes.is_empty(), "{:?}", first.notes);
        assert_eq!(asked, ["station.png", "tile.png"]);
        let first_ops = ops(&first);
        assert!(!first_ops.contains(&list::Op::DrawImage));
        assert!(!first_ops.contains(&list::Op::Pattern));

        // Once the host supplies decoded sizes, drawImage and createPattern both emit their ops.
        session
            .draw(&request_with_images(
                0,
                "image-and-pattern",
                with_notes,
                &[("station.png", (16, 12)), ("tile.png", (4, 4))],
            ))
            .unwrap();
        let (second, asked) = read_reply(session.output(), with_notes);
        assert!(second.error.is_none());
        assert!(second.notes.is_empty(), "{:?}", second.notes);
        assert_eq!(asked, ["station.png", "tile.png"]);
        let second_ops = ops(&second);
        assert!(second_ops.contains(&list::Op::Image));
        assert!(second_ops.contains(&list::Op::DrawImage));
        assert!(second_ops.contains(&list::Op::Pattern));

        // Zero-sized images are treated as undecoded while still reporting the requested handle.
        session
            .draw(&request_with_images(
                1,
                "image-and-pattern",
                with_notes,
                &[("station.png", (0, 0)), ("tile.png", (4, 0))],
            ))
            .unwrap();
        let (third, asked) = read_reply(session.output(), with_notes);
        assert_eq!(asked, ["station.png", "tile.png"]);
        let third_ops = ops(&third);
        assert!(!third_ops.contains(&list::Op::DrawImage));
        assert!(!third_ops.contains(&list::Op::Pattern));
    }
}
