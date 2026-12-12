//! Pre-read observation of filesystem paths a compile consults.
//!
//! A resident dev session installs an observer during compilation so each path
//! is marked and stamped strictly before the compiler reads or probes it,
//! reusing the compiler's own input walk instead of discovering the source
//! graph separately.

use std::cell::{Cell, RefCell};
use std::path::Path;

/// How a compiler pass reads a path it depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InputRead {
    /// A file (or missing path probed by name), read by its bytes and identity.
    Bytes,
    /// A directory whose entries affect compilation, read by listing.
    Listing,
}

type Observer = Box<dyn FnMut(&Path, InputRead)>;

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

/// Run `f` with `observer` notified before every recorded filesystem read or
/// probe on this thread. Restores any outer observer on return or unwind.
pub fn with_observer<R>(
    observer: impl FnMut(&Path, InputRead) + 'static,
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<Observer>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let has_prev = self.0.is_some();
            OBSERVER.with(|slot| *slot.borrow_mut() = self.0.take());
            ACTIVE.with(|active| active.set(has_prev));
        }
    }
    let previous = OBSERVER.with(|slot| slot.borrow_mut().replace(Box::new(observer)));
    ACTIVE.with(|active| active.set(true));
    let _restore = Restore(previous);
    f()
}

/// Record that the compiler is about to read, probe, or list `path` as `read`.
///
/// No-op when no observer is installed on this thread. Re-entrant calls made
/// from inside the observer itself are ignored rather than borrowing twice.
#[inline]
pub fn observe(path: &Path, read: InputRead) {
    if !ACTIVE.with(Cell::get) {
        return;
    }
    let Some(observer) = OBSERVER.with(|slot| slot.borrow_mut().take()) else {
        return;
    };
    ACTIVE.with(|active| active.set(false));
    struct PutBack(Option<Observer>);
    impl Drop for PutBack {
        fn drop(&mut self) {
            if let Some(observer) = self.0.take() {
                OBSERVER.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    if slot.is_none() {
                        *slot = Some(observer);
                        ACTIVE.with(|active| active.set(true));
                    }
                });
            }
        }
    }
    let mut guard = PutBack(Some(observer));
    if let Some(f) = guard.0.as_mut() {
        f(path, read);
    }
}

#[cfg(test)]
mod tests {
    use super::{observe, with_observer, InputRead};
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    #[test]
    fn nested_observe_does_not_reenter_and_restores_after_panic() {
        let seen = Rc::new(RefCell::new(Vec::<(PathBuf, InputRead)>::new()));
        let outer = Rc::clone(&seen);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_observer(
                move |path, read| {
                    outer.borrow_mut().push((path.to_path_buf(), read));
                    // Re-entrant observe from inside the observer must be ignored.
                    observe(Path::new("/reentrant"), InputRead::Listing);
                },
                || {
                    observe(Path::new("/a"), InputRead::Bytes);
                    panic!("unwind");
                },
            );
        }));
        assert!(result.is_err());
        observe(Path::new("/after-panic"), InputRead::Bytes);
        assert_eq!(
            *seen.borrow(),
            vec![(PathBuf::from("/a"), InputRead::Bytes)]
        );
    }
}
