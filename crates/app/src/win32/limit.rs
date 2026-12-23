//! One time limit for the file steps of a start (#184). A program that holds an opportunistic lock
//! on a file, and doesn't answer when Windows asks it to let go, keeps whoever opens, reads, writes
//! or replaces that file waiting for ever, unless the wait is cancelled. No window would open, and
//! nothing would say why.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::IO::CancelSynchronousIo;
use windows_sys::Win32::System::Threading::{GetCurrentThreadId, OpenThread, THREAD_TERMINATE};

/// The start's: about five seconds in all, not for each file.
static START: Limit = Limit::new(Duration::from_secs(5), Duration::from_millis(250));

/// [`Limit::within`] the start's limit.
pub fn within<T>(what: &'static str, step: impl FnOnce() -> T) -> T {
    START.within(what, step)
}

/// The start's steps that were cut short since the last call, for the log.
pub fn cut_short() -> Vec<&'static str> {
    std::mem::take(&mut lock(&START.spent).cut)
}

/// What several steps may take together.
struct Limit {
    all: Duration,
    /// What each step has all the same once that is used up: a step on a file nobody holds takes
    /// far less, so one held file doesn't cost the others.
    least: Duration,
    spent: Mutex<Spent>,
}

struct Spent {
    time: Duration,
    cut: Vec<&'static str>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Limit {
    const fn new(all: Duration, least: Duration) -> Limit {
        let spent = Spent {
            time: Duration::ZERO,
            cut: Vec::new(),
        };
        Limit {
            all,
            least,
            spent: Mutex::new(spent),
        }
    }

    /// What `step` gives, run on this thread. Once the time is up, each call to Windows it waits in
    /// is cancelled, so it fails as any file step can ("the I/O operation has been aborted", 995)
    /// and `step` goes on from there. Only file steps belong in it: whatever else it waits for in
    /// Windows would be cut short too. Nothing is cancelled once this has returned.
    fn within<T>(&self, what: &'static str, step: impl FnOnce() -> T) -> T {
        let Some(me) = this_thread() else {
            return step();
        };
        let time = self.all.saturating_sub(lock(&self.spent).time);
        let time = time.max(self.least);
        let began = Instant::now();
        let (done, over) = channel::<()>();
        // The scope ends once the thread has, so no cancel can come later.
        let got = std::thread::scope(|s| {
            let watch = std::thread::Builder::new().spawn_scoped(s, move || {
                let mut wait = time;
                // `done` dropped: the step is over.
                while over.recv_timeout(wait) == Err(RecvTimeoutError::Timeout) {
                    // Again and again: the step may be between two waits now.
                    // SAFETY: a thread's handle with the right this call asks for.
                    unsafe { CancelSynchronousIo(me.as_raw_handle()) };
                    wait = Duration::from_millis(10);
                }
            });
            if let Err(e) = watch {
                tracing::warn!("no limit on {what}: no thread for it ({e})");
            }
            let _done = done;
            step()
        });
        let took = began.elapsed();
        let mut spent = lock(&self.spent);
        spent.time += took;
        if took >= time {
            spent.cut.push(what);
        }
        got
    }
}

/// This thread, for [`CancelSynchronousIo`].
fn this_thread() -> Option<OwnedHandle> {
    // SAFETY: this thread's own id; the handle is checked, then owned once.
    unsafe {
        let h = OpenThread(THREAD_TERMINATE, 0, GetCurrentThreadId());
        (!h.is_null()).then(|| OwnedHandle::from_raw_handle(h))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ALL, Oplock, READING};
    use super::*;

    const ABORTED: i32 = windows_sys::Win32::Foundation::ERROR_OPERATION_ABORTED as i32;

    /// Every kind of step on a held file ends, the file as it was; the time is one for all of them,
    /// and a file nobody holds is still read once it is used up.
    #[test]
    fn steps_on_a_held_file_end_and_the_others_still_work() {
        let tmp = tempfile::tempdir().unwrap();
        let at = |name: &str| tmp.path().join(name);
        let (held, free) = (at("held"), at("free"));
        std::fs::write(&held, b"old").unwrap();
        std::fs::write(&free, b"free").unwrap();
        std::fs::write(at("new"), b"new").unwrap();
        let limit = Limit::new(Duration::from_millis(600), Duration::from_millis(200));
        type Step<'a> = &'a (dyn Fn() -> std::io::Result<()> + Sync);
        let steps: [(&'static str, Step<'_>); 5] = [
            ("read", &|| std::fs::read(&held).map(drop)),
            ("write", &|| std::fs::write(&held, b"x")),
            ("append", &|| {
                use std::io::Write;
                let file = std::fs::File::options().append(true).open(&held);
                file.and_then(|mut f| f.write_all(b"x"))
            }),
            ("replace", &|| std::fs::rename(at("new"), &held)),
            ("remove", &|| std::fs::remove_file(&held)),
        ];
        let oplock = Oplock::on(&held, READING, ALL, 1 | 2 | 4);
        let took = oplock.held_while("the steps", || {
            let began = Instant::now();
            for (what, step) in steps {
                let e = limit.within(what, step).expect_err(what);
                assert_eq!(e.raw_os_error(), Some(ABORTED), "{what}: {e}");
                assert_eq!(
                    limit.within("free", || std::fs::read(&free)).unwrap(),
                    b"free"
                );
            }
            began.elapsed()
        });
        assert!(took >= limit.all, "{took:?}");
        assert!(took < Duration::from_secs(10), "{took:?}");
        let cut = std::mem::take(&mut lock(&limit.spent).cut);
        assert_eq!(cut, ["read", "write", "append", "replace", "remove"]);
        assert_eq!(std::fs::read(&held).unwrap(), b"old");
        assert!(at("new").exists());
    }

    /// Nothing is cancelled after a step, or when it panics.
    #[test]
    fn a_step_that_panics_leaves_no_limit_behind() {
        let limit = Limit::new(Duration::ZERO, Duration::from_millis(1));
        let step = || limit.within("a panic", || panic!("of the test's"));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(step)).is_err());
        let tmp = tempfile::tempdir().unwrap();
        for _ in 0..50 {
            std::fs::write(tmp.path().join("x"), b"x").unwrap();
        }
    }
}
