//! A question to Windows Update, or an act, on a thread of its own. It may take minutes, so it has
//! no limit: the page shows how long it has been and offers a stop. A stop, or the page's state
//! going away, is heard by the work itself ([`Job::stop`]). When it isn't ([`Job::is_lost`]), the
//! page lets go of the job: its thread is left behind, and only a few may be.

use std::cell::OnceCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// The most of these threads at once, those left behind among them.
const MOST: usize = 3;

/// This page's threads that haven't ended.
static THREADS: AtomicUsize = AtomicUsize::new(0);

/// The count a page's state goes by. Each test's state has its own: tests run at the same time.
pub fn threads() -> &'static AtomicUsize {
    if cfg!(test) {
        Box::leak(Box::default())
    } else {
        &THREADS
    }
}

pub struct Job<T> {
    answer: Receiver<T>,
    stop: Arc<AtomicBool>,
    since: Instant,
    /// When it was first asked to stop.
    stopped: OnceCell<Instant>,
}

/// How a job stands.
#[derive(Debug, PartialEq)]
pub enum Look<T> {
    Going,
    Done(T),
    /// It broke, by a fault of ours: the log has it.
    Broken,
}

/// One of the threads there are, until it ends, by a panic too.
struct Place(&'static AtomicUsize);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl<T: Send + 'static> Job<T> {
    /// Starts `work`, which gets the question whether to stop. `wake` is called at its end. None
    /// when too many are left behind, or there is no thread.
    pub fn start(
        threads: &'static AtomicUsize,
        work: impl FnOnce(&(dyn Fn() -> bool + Sync)) -> T + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Job<T>> {
        let took = threads.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
            (n < MOST).then_some(n + 1)
        });
        if took.is_err() {
            tracing::warn!("Windows Update: {MOST} questions haven't come back, none is started");
            return None;
        }
        let place = Place(threads);
        let (tell, answer) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let asked = stop.clone();
        std::thread::Builder::new()
            .name("mcl-winupdate".into())
            .spawn(move || {
                let _place = place;
                #[cfg(windows)]
                crate::win32::quiet_thread_errors();
                match crate::caught::catch(|| work(&|| asked.load(Ordering::SeqCst))) {
                    // Nobody may be waiting for it any more.
                    Ok(answer) => drop(tell.send(answer)),
                    Err(_) => tracing::error!("Windows Update: a question broke: a panic"),
                }
                drop(tell);
                wake();
            })
            .map_err(|e| tracing::error!("Windows Update: no thread: {e}"))
            .ok()?;
        Some(Job {
            answer,
            stop,
            since: Instant::now(),
            stopped: OnceCell::new(),
        })
    }

    pub fn look(&self) -> Look<T> {
        match self.answer.try_recv() {
            Ok(answer) => Look::Done(answer),
            Err(TryRecvError::Empty) => Look::Going,
            Err(TryRecvError::Disconnected) => Look::Broken,
        }
    }
}

impl<T> Job<T> {
    /// Asks the work to stop. It ends when it has heard.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.stopped.get_or_init(Instant::now);
    }

    pub fn is_stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Asked to stop longer than `patience` ago, and still not over: a call that never comes back.
    pub fn is_lost(&self, patience: Duration) -> bool {
        self.stopped.get().is_some_and(|s| s.elapsed() > patience)
    }

    pub fn lasted(&self) -> Duration {
        self.since.elapsed()
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looks until the job is over (its thread is another's: seen, not timed).
    fn end<T: Send + 'static>(job: &Job<T>) -> Look<T> {
        loop {
            match job.look() {
                Look::Going => std::thread::sleep(Duration::from_millis(1)),
                over => return over,
            }
        }
    }

    #[test]
    fn a_job_answers_or_says_it_broke() {
        static T: AtomicUsize = AtomicUsize::new(0);
        let job = Job::start(&T, |_| 7, || {}).unwrap();
        assert_eq!(end(&job), Look::Done(7));
        let job = Job::<u8>::start(&T, |_| panic!("made up"), || {}).unwrap();
        assert_eq!(end(&job), Look::Broken);
    }

    #[test]
    fn a_stop_is_heard_by_the_work() {
        static T: AtomicUsize = AtomicUsize::new(0);
        let until_stopped = |stop: &(dyn Fn() -> bool + Sync)| {
            while !stop() {
                std::thread::sleep(Duration::from_millis(1));
            }
            "stopped"
        };
        let job = Job::start(&T, until_stopped, || {}).unwrap();
        assert_eq!(job.look(), Look::Going);
        job.stop();
        assert_eq!(end(&job), Look::Done("stopped"));
        // Let go of, it is stopped too, and its place is free again.
        drop(Job::start(&T, until_stopped, || {}).unwrap());
        while T.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn only_a_few_are_left_behind() {
        static T: AtomicUsize = AtomicUsize::new(0);
        let mut kept = Vec::new();
        for _ in 0..MOST {
            let (go, wait) = mpsc::channel::<()>();
            let job = Job::start(&T, move |_| wait.recv().is_ok(), || {}).unwrap();
            kept.push((go, job));
        }
        assert!(Job::start(&T, |_| {}, || {}).is_none());
        drop(kept);
        while T.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(Job::start(&T, |_| {}, || {}).is_some());
    }
}
