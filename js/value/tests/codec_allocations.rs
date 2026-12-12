use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::rc::Rc;

use exact_js_value::{from_json_text, json, Shape};
use exact_plan::Value;

#[derive(Clone, Copy, Default, Debug)]
struct Allocations {
    calls: usize,
    bytes: usize,
}

thread_local! {
    static ALLOCATIONS: Cell<Allocations> = const { Cell::new(Allocations { calls: 0, bytes: 0 }) };
}

fn record(bytes: usize) {
    let _ = ALLOCATIONS.try_with(|cell| {
        let mut count = cell.get();
        count.calls += 1;
        count.bytes += bytes;
        cell.set(count);
    });
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            record(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, size) };
        if !next.is_null() {
            record(size);
        }
        next
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn measured<T>(f: impl FnOnce() -> T) -> (T, Allocations) {
    ALLOCATIONS.with(|cell| cell.set(Allocations::default()));
    let result = f();
    let count = ALLOCATIONS.with(Cell::get);
    (result, count)
}

fn feed_fixture(rows: usize) -> (Shape, Value, String) {
    let shape = Shape::List(Box::new(Shape::Record(vec![
        ("id".into(), Shape::Number),
        ("title".into(), Shape::String),
        ("summary".into(), Shape::String),
        ("category".into(), Shape::String),
        ("author".into(), Shape::String),
        ("rank".into(), Shape::Number),
        ("available".into(), Shape::Bool),
        ("annotation".into(), Shape::Option(Box::new(Shape::String))),
    ])));
    let items: Vec<Value> = (0..rows)
        .map(|i| {
            let summary = if i % 10 == 0 {
                "雨の日の便り · café · 😀 detailed summary line"
            } else {
                "The feed describes each item in enough detail to fill out its row."
            };
            Value::record(vec![
                Value::Number(i as f64),
                Value::str(&format!("Feed item {i}")),
                Value::str(summary),
                Value::str("Updates and announcements"),
                Value::str("The news desk"),
                Value::Number((i + 11) as f64),
                Value::Bool(i % 3 == 0),
                Value::Option((i % 5 != 0).then(|| Rc::new(Value::str("Published this week")))),
            ])
        })
        .collect();
    let value = Value::list(items);
    let text = json::encode(&value, &shape).unwrap().text();
    (shape, value, text)
}

#[test]
fn feed_decode_and_encode_stay_within_allocation_ceilings() {
    let (shape, value, text) = feed_fixture(200);

    // Warm once so any one-time allocator setup is excluded.
    let _ = from_json_text(&text, &shape).unwrap();
    let _ = json::encode_text(&value, &shape).unwrap();

    // Direct decode keeps small records on the stack and constructs `Items` without an
    // intermediate `Vec<Value>`, staying at ~928 allocs (the exact live output nodes +
    // outer list growth) instead of >1,320 with per-record slot and value Vecs.
    let (decoded, dec_allocs) = measured(|| from_json_text(&text, &shape).unwrap());
    assert_eq!(decoded, value);
    assert!(
        dec_allocs.calls <= 960,
        "from_json_text allocation regression: {dec_allocs:?}"
    );
    assert!(
        dec_allocs.bytes <= 85 * 1024,
        "from_json_text byte allocation regression: {dec_allocs:?}"
    );

    // Direct text encoding skips intermediate JSON trees and packs pre-quoted keys into
    // one buffer, keeping a 200-row list under 16 allocations instead of >2,600.
    let (encoded, text_allocs) = measured(|| json::encode_text(&value, &shape).unwrap());
    assert_eq!(encoded, text);
    assert!(
        text_allocs.calls <= 16,
        "encode_text allocation regression: {text_allocs:?}"
    );
    assert!(
        text_allocs.bytes <= text.len() * 2 + 4096,
        "encode_text byte allocation regression: {text_allocs:?}"
    );

    // Tree encoding pre-allocates each object's member Vec from precomputed field order
    // (2,761 exact live DOM allocations vs ~2,961 and ~185 KiB with repeated `Object::insert`).
    let (dom, dom_allocs) = measured(|| json::encode(&value, &shape).unwrap());
    assert_eq!(dom.text(), text);
    assert!(
        dom_allocs.calls <= 2_800,
        "encode allocation regression: {dom_allocs:?}"
    );
    assert!(
        dom_allocs.bytes <= 145 * 1024,
        "encode byte allocation regression: {dom_allocs:?}"
    );

    // Envelope reply decode matches direct decode's low allocation budget.
    let envelope = format!("{{\"tag\":0,\"value\":{text}}}");
    let (reply, reply_allocs) =
        measured(|| exact_js_value::reply_from_json_text(&envelope, &shape).unwrap());
    assert_eq!(reply.value.unwrap(), value);
    assert!(
        reply_allocs.calls <= 990,
        "reply_from_json_text allocation regression: {reply_allocs:?}"
    );
}

#[test]
fn short_lists_do_not_reserve_for_later_lists() {
    let (feed, _, page) = feed_fixture(1);
    let shape = Shape::List(Box::new(feed));
    let text = format!("[{}]", vec![page; 512].join(","));
    let (_, used) = measured(|| from_json_text(&text, &shape).unwrap());
    assert!(used.bytes < 512 * 1024, "{used:?}");
}
