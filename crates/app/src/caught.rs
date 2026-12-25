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

/// A panic's message without the text it quotes. Older Rust's own message for a text cut in the wrong
/// place ("byte index 5 is not a char boundary; it is inside ... of `...`") holds up to 256 bytes of
/// that text, which can be the name of a person's file: it belongs in no log and no report. The Rust
/// this is built with now quotes one letter at most; nothing says that it stays so.
pub fn unquoted(message: &str) -> std::borrow::Cow<'_, str> {
    let about_text = message.contains("byte index ") || message.contains("when slicing `");
    match (message.find('`'), message.rfind('`')) {
        (Some(from), Some(to)) if about_text && from < to => {
            format!("{}`(left out)`{}", &message[..from], &message[to + 1..]).into()
        }
        _ => message.into(),
    }
}

/// A caught panic's message, when it has one (for the log), [`unquoted`].
pub fn text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .map(|s| unquoted(&s).into_owned())
        .unwrap_or_else(|| "no message".to_string())
}

/// Is a panic on this thread now caught by [`catch`]?
pub fn catching() -> bool {
    CATCHING.with(|c| c.get() > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rust's real messages, made here, lose the text they quote and keep the rest; so do they when a
    /// caught panic is logged. Another message stays whole.
    #[test]
    fn a_message_about_a_text_doesnt_quote_it() {
        // Cut inside the second letter, past the end, and the wrong way round.
        for (name, from, to) in [
            ("Zoé `Lee`.txt", 0, 3),
            ("Zoé `Lee`.txt", 0, 99),
            ("Zoé `Lee`.txt", 4, 1),
        ] {
            let (from, to) = std::hint::black_box((from, to));
            let ended = catch(|| name[from..to].len()).unwrap_err();
            let raw = ended.downcast_ref::<String>().unwrap().clone();
            let said = text(&*ended);
            assert!(
                !said.contains("Lee") && !said.contains("txt"),
                "{raw} -> {said}"
            );
            assert!(said.contains(&raw[..12]), "{raw} -> {said}");
        }
        // As Rust 1.95 said it.
        for (raw, want) in [
            (
                "byte index 3 is not a char boundary; it is inside 'é' (bytes 2..4) of `Zoé `Lee`.txt`",
                "byte index 3 is not a char boundary; it is inside 'é' (bytes 2..4) of `(left out)`",
            ),
            (
                "begin <= end (4 <= 1) when slicing `Zoé `Lee`.txt`",
                "begin <= end (4 <= 1) when slicing `(left out)`",
            ),
        ] {
            assert_eq!(unquoted(raw), want);
            // Today's Rust quotes nothing by itself: this shows that a caught panic goes through it.
            let ended = catch(|| panic!("{raw}")).unwrap_err();
            assert_eq!(text(&*ended), want);
        }
        for other in ["index out of bounds: the len is 3", "no `icon` in the list"] {
            assert_eq!(unquoted(other), other);
        }
    }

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
