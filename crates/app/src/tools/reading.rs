//! A list's reading, on a thread of its own: the rows first, then what each row's file tells. The
//! window looks once a frame and never waits. A call to Windows can't be ended from outside, so a
//! reading that stops answering is left behind and the page goes on with what it has; only a few
//! may be left behind before no new one is started.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// How long a reading may be silent before the page goes on without it.
pub const LIMIT: Duration = Duration::from_secs(10);

/// The most readings at once, those left behind among them.
const MOST: usize = 3;

/// The readings of the window's pages that haven't ended.
pub static THREADS: AtomicUsize = AtomicUsize::new(0);

/// What the thread has to tell.
#[derive(Debug, PartialEq)]
pub enum News<R, D> {
    Rows(R),
    /// Row number (as in the rows given) and what its file tells.
    Detail(usize, D),
}

/// How a reading stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    Reading,
    Done,
    /// No news for [`LIMIT`]: left behind.
    Late,
    /// It ended in a failure of ours (the log has it), or couldn't start.
    Failed,
}

pub struct Reading<R, D> {
    news: Receiver<Option<News<R, D>>>,
    last: Instant,
    limit: Duration,
}

/// One of the threads there are, until it ends, by a panic too.
struct Place(&'static AtomicUsize);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl<R: Send + 'static, D: Send + 'static> Reading<R, D> {
    /// Starts `work` on a thread, which tells its news through what it is given; that says
    /// `false` once nobody listens any more. `wake` is called after each piece of news. None
    /// when too many are left behind, or there is no thread.
    pub fn start(
        threads: &'static AtomicUsize,
        now: Instant,
        work: impl FnOnce(&dyn Fn(News<R, D>) -> bool) + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Reading<R, D>> {
        let took = threads.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
            (n < MOST).then_some(n + 1)
        });
        if took.is_err() {
            tracing::warn!("Tools: {MOST} readings haven't come back, no new one is started");
            return None;
        }
        let place = Place(threads);
        let (tell, news) = mpsc::channel();
        std::thread::Builder::new()
            .name("mcl-tools".into())
            .spawn(move || {
                let _place = place;
                #[cfg(windows)]
                crate::win32::quiet_thread_errors();
                let done = crate::caught::catch(|| {
                    work(&|n| {
                        let heard = tell.send(Some(n)).is_ok();
                        wake();
                        heard
                    })
                });
                match done {
                    Ok(()) => drop(tell.send(None)),
                    // The sender goes with the thread: the page reads that as a failure.
                    Err(_) => tracing::error!("Tools: the reading failed: a panic"),
                }
                drop(tell);
                wake();
            })
            .map_err(|e| tracing::error!("Tools: no thread for the reading: {e}"))
            .ok()?;
        Some(Reading {
            news,
            last: now,
            limit: LIMIT,
        })
    }

    /// The same, waiting `limit` for each piece of news: for questions Windows itself takes
    /// longer to give up on.
    pub fn waiting(self, limit: Duration) -> Reading<R, D> {
        Reading { limit, ..self }
    }

    /// The news since the last look, at `now`, and how the reading stands.
    pub fn look(&mut self, now: Instant) -> (Vec<News<R, D>>, Stands) {
        let mut out = Vec::new();
        loop {
            match self.news.try_recv() {
                Ok(Some(n)) => {
                    self.last = now;
                    out.push(n);
                }
                Ok(None) => return (out, Stands::Done),
                Err(TryRecvError::Disconnected) => return (out, Stands::Failed),
                Err(TryRecvError::Empty) => break,
            }
        }
        if now.saturating_duration_since(self.last) >= self.limit {
            tracing::warn!(
                "Tools: no answer in {} s, going on without it",
                self.limit.as_secs()
            );
            return (out, Stands::Late);
        }
        (out, Stands::Reading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    type R = Reading<Vec<u8>, char>;

    /// Looks until the reading is over (its thread is another's: seen, not timed).
    fn all(r: &mut R, now: Instant) -> (Vec<News<Vec<u8>, char>>, Stands) {
        let mut out = Vec::new();
        loop {
            let (news, stands) = r.look(now);
            out.extend(news);
            if stands != Stands::Reading {
                return (out, stands);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn rows_then_details_then_done() {
        static T: AtomicUsize = AtomicUsize::new(0);
        let now = Instant::now();
        let work = |tell: &dyn Fn(News<Vec<u8>, char>) -> bool| {
            tell(News::Rows(vec![1, 2]));
            tell(News::Detail(1, 'b'));
        };
        let mut r = R::start(&T, now, work, || {}).unwrap();
        assert_eq!(
            all(&mut r, now),
            (
                vec![News::Rows(vec![1, 2]), News::Detail(1, 'b')],
                Stands::Done
            )
        );
    }

    #[test]
    fn a_panic_is_a_failure_not_a_wait() {
        static T: AtomicUsize = AtomicUsize::new(0);
        let now = Instant::now();
        let mut r = R::start(&T, now, |_| panic!("made up"), || {}).unwrap();
        assert_eq!(all(&mut r, now), (vec![], Stands::Failed));
    }

    #[test]
    fn a_reading_waits_as_long_as_it_is_given() {
        static T: AtomicUsize = AtomicUsize::new(0);
        let now = Instant::now();
        let (go, wait) = channel::<()>();
        let work = move |_: &dyn Fn(News<Vec<u8>, char>) -> bool| {
            let _ = wait.recv();
        };
        let r = R::start(&T, now, work, || {}).unwrap();
        let mut r = r.waiting(LIMIT * 4);
        assert_eq!(r.look(now + LIMIT * 3).1, Stands::Reading);
        assert_eq!(r.look(now + LIMIT * 4).1, Stands::Late);
        drop(go);
    }

    /// A reader that never answers: late after the limit, with what it told before; and no
    /// fourth thread while three are left behind.
    #[test]
    fn a_reading_without_an_answer_is_left_behind() {
        static T: AtomicUsize = AtomicUsize::new(0);
        let now = Instant::now();
        let mut kept = Vec::new();
        for _ in 0..MOST {
            let (go, wait) = channel::<()>();
            let (told, seen) = channel::<()>();
            let work = move |tell: &dyn Fn(News<Vec<u8>, char>) -> bool| {
                tell(News::Rows(vec![7]));
                told.send(()).unwrap();
                let _ = wait.recv();
            };
            let mut r = R::start(&T, now, work, || {}).unwrap();
            seen.recv().unwrap();
            assert_eq!(r.look(now), (vec![News::Rows(vec![7])], Stands::Reading));
            assert_eq!(r.look(now + LIMIT / 2).1, Stands::Reading);
            assert_eq!(r.look(now + LIMIT).1, Stands::Late);
            kept.push(go);
        }
        assert!(R::start(&T, now, |_| {}, || {}).is_none());
        // They come back in the end: their places are free again.
        drop(kept);
        while T.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(R::start(&T, now, |_| {}, || {}).is_some());
    }
}
