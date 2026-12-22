//! Panics Mister Cleaner catches itself (a background task's, answered as a failure the window
//! shows): [`catch`] runs the work and marks its thread meanwhile, so the panic hook (crash.rs)
//! logs such a panic and reports nothing. Mister Cleaner didn't close, and a report saying it did
//! would be wrong; a later panic nothing catches is still reported.

use std::cell::Cell;

thread_local! {
    /// How many [`catch`] calls this thread is inside.
    static CATCHING: Cell<u32> = const { Cell::new(0) };
}

/// Run `work`, catching its panic (`Err`, with the panic's payload).
pub fn catch<T>(work: impl FnOnce() -> T) -> std::thread::Result<T> {
    /// Leaves the count as it was however `work` ends.
    struct Inside;
    impl Drop for Inside {
        fn drop(&mut self) {
            CATCHING.with(|c| c.set(c.get().saturating_sub(1)));
        }
    }
    CATCHING.with(|c| c.set(c.get() + 1));
    let _inside = Inside;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
}

/// The innermost [`catch`] on this thread marks nothing from here on: it still catches a panic,
/// but one that is reported as a crash, for its caller to let go on (nowindow.rs: the window is
/// up).
pub fn let_go() {
    CATCHING.with(|c| c.set(c.get().saturating_sub(1)));
}

/// A caught panic's message, when it has one (for the log).
pub fn text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "no message".to_string())
}

/// Is a panic on this thread now caught by [`catch`]?
pub fn catching() -> bool {
    CATCHING.with(|c| c.get() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mark is on inside the work only, on its own thread only, and off again after a panic.
    #[test]
    fn the_mark_is_on_only_inside_the_work() {
        assert!(!catching());
        let inside = catch(catching).unwrap();
        assert!(inside);
        assert!(!catching());
        let other = catch(|| std::thread::spawn(catching).join().unwrap()).unwrap();
        assert!(!other, "another thread was marked");
        let seen = std::sync::atomic::AtomicBool::new(false);
        let ended = catch(|| {
            seen.store(catching(), std::sync::atomic::Ordering::SeqCst);
            panic!("caught test: on purpose");
        });
        assert!(ended.is_err());
        assert!(seen.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!catching(), "the mark stayed after a panic");
        // Nested: still on after the inner one ends.
        let nested = catch(|| {
            let _ = catch(|| ());
            catching()
        });
        assert!(nested.unwrap());
    }
}
