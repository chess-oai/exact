use super::*;
use exact_plan::{builder::PlanBuilder, Plan};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

fn empty_env<'a>(plan: &'a Plan, strings: &'a crate::vm::Strings) -> Env<'a> {
    Env {
        plan,
        strings,
        router: None,
        traversal: None,
        lists: None,
        format: None,
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots: &[],
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
        child_derives: None,
    }
}

struct Counting;
thread_local! {
    static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
    static PEAK_BYTES: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
}

fn note_alloc(bytes: usize) {
    let _ = ALLOCATIONS.try_with(|count| {
        if let Some(n) = count.get() {
            count.set(Some(n + 1));
        }
    });
    let _ = PEAK_BYTES.try_with(|peak| {
        if let Some((cur, max)) = peak.get() {
            let next = cur.saturating_add(bytes);
            peak.set(Some((next, max.max(next))));
        }
    });
}

fn note_dealloc(bytes: usize) {
    let _ = PEAK_BYTES.try_with(|peak| {
        if let Some((cur, max)) = peak.get() {
            peak.set(Some((cur.saturating_sub(bytes), max)));
        }
    });
}

#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_alloc(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note_dealloc(layout.size());
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note_dealloc(layout.size());
        note_alloc(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

pub(crate) fn count_allocations<T>(run: impl FnOnce() -> T) -> (T, usize) {
    assert_eq!(ALLOCATIONS.replace(Some(0)), None);
    let result = run();
    (result, ALLOCATIONS.replace(None).unwrap())
}

pub(crate) fn peak_allocation_bytes<T>(run: impl FnOnce() -> T) -> (T, usize) {
    assert_eq!(PEAK_BYTES.replace(Some((0, 0))), None);
    let result = run();
    (result, PEAK_BYTES.replace(None).unwrap().1)
}

#[test]
fn child_array_construction_reuses_the_update_buffer() {
    let mut builder = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let leaf = builder.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let plan = builder.finish().unwrap();
    let sites = SiteIndex::new(&plan);
    let mut ids = Ids::default();
    let strings = crate::vm::Strings::of([]);
    let mut update = Update::new(empty_env(&plan, &strings), &sites, &mut ids);
    let child = Child::Node(NodeInst::create(&mut update, leaf, &[]).unwrap());

    let calls = [0, 1, 2, 3, 3].map(|width| {
        let (children, calls) =
            count_allocations(|| Children::realize_n(&mut update, width, |_| Ok(child.clone())));
        assert_eq!(std::hint::black_box(children.unwrap()).len(), width);
        calls
    });
    // The first wide array also grows the scratch buffer.
    assert_eq!(calls, [0, 1, 1, 2, 1]);
}

#[test]
fn reused_frames_preserve_nested_scopes_and_release_rows_on_error() {
    let plan = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1)
        .finish()
        .unwrap();
    let sites = SiteIndex::new(&plan);
    let mut ids = Ids::default();
    let strings = crate::vm::Strings::of([]);
    let env = empty_env(&plan, &strings);
    let mut update = Update::new(env, &sites, &mut ids);
    let owned = |v: f64| crate::vm::Owned {
        slots: BTreeMap::from([(0, Value::Number(v))]),
        ..Default::default()
    };
    let outer = Rc::new(RefCell::new(owned(7.0)));
    let inner = Rc::new(RefCell::new(owned(9.0)));
    let released = [Rc::downgrade(&outer), Rc::downgrade(&inner)];
    let frame = |row, item| Frame {
        row: Some(row),
        region: Some(5),
        item: Some(Value::Number(item)),
        ..Frame::default()
    };
    let result: Result<(), _> = update.with_frame(&[], frame(outer, 1.0), |update, frames| {
        assert_eq!(frames.len(), 1);
        assert_eq!(
            Frame::row_of(frames, 5).unwrap().borrow().slots[&0],
            Value::Number(7.0)
        );
        update.with_frame(frames, frame(inner, 2.0), |_, frames| {
            assert_eq!(frames.len(), 2);
            assert_eq!(frames[0].item, Some(Value::Number(1.0)));
            assert_eq!(frames[1].item, Some(Value::Number(2.0)));
            assert_eq!(
                Frame::row_of(frames, 5).unwrap().borrow().slots[&0],
                Value::Number(9.0)
            );
            Err(InstanceError::List("nested failure"))
        })
    });
    assert_eq!(result, Err(InstanceError::List("nested failure")));
    assert!(released.iter().all(|row| row.upgrade().is_none()));

    // The next sibling must see its own scope, without either failed row.
    update
        .with_frame(&[], Frame::default(), |_, frames| {
            assert_eq!(frames, &[Frame::default()]);
            assert!(Frame::row_of(frames, 5).is_none());
            Ok(())
        })
        .unwrap();
}

#[test]
fn site_index_keeps_parent_arm_and_stable_mixed_order() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let root = b.node(NodeType::View as u8, None, None, 0, &[], &[], None);
    let late = b.node(NodeType::Text as u8, Some(root), None, 5, &[], &[], None);
    let early = b.node(NodeType::Text as u8, Some(root), None, 1, &[], &[], None);
    let yes = b.constant(&Value::Bool(true));
    let unit = b.constant(&Value::Unit);
    let (first, arms) = b.region(RegionKind::When, Some(root), None, 5, yes, unit, 2);
    let (second, _) = b.region(RegionKind::When, Some(root), None, 5, yes, unit, 2);
    let left = b.node(NodeType::Text as u8, None, Some(arms[0]), 0, &[], &[], None);
    let right = b.node(NodeType::Text as u8, None, Some(arms[1]), 0, &[], &[], None);
    let nested = b.node(
        NodeType::Text as u8,
        Some(left),
        Some(arms[0]),
        0,
        &[],
        &[],
        None,
    );
    let plan = b.finish().unwrap();
    let sites = SiteIndex::new(&plan);
    assert_eq!(sites.children(None, None), &[(0, Site::Node(root))]);
    assert_eq!(
        sites.children(Some(root), None),
        &[
            (1, Site::Node(early)),
            (5, Site::Region(first)),
            (5, Site::Node(late)),
            (5, Site::Region(second)),
        ]
    );
    assert_eq!(
        sites.children(None, Some(arms[0])),
        &[(0, Site::Node(left))]
    );
    assert_eq!(
        sites.children(None, Some(arms[1])),
        &[(0, Site::Node(right))]
    );
    assert_eq!(
        sites.children(Some(left), Some(arms[0])),
        &[(0, Site::Node(nested))]
    );
    assert!(sites.children(Some(left), Some(arms[1])).is_empty());
    assert!(sites.children(Some(right), Some(arms[1])).is_empty());
}

/// A realized child fits Apple's allocator's 112-byte size class, as does a
/// `Vec` of one; the next class is 128 bytes.
#[test]
fn a_child_fits_in_112_bytes() {
    assert!(
        std::mem::size_of::<Child>() <= 112,
        "{}",
        std::mem::size_of::<Child>()
    );
}
