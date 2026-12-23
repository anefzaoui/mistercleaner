//! The Storage page's question about BitLocker (storage.rs): Windows takes it to every drive and
//! volume there is. Its one state, from the look at the lists right before it to the answer or
//! the reason why there is none. Whether it may be asked at all is the reader's to say
//! ([`crate::storage::Reader`]).

use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use crate::os::{Encryption, WmiError};
use crate::storage::{CHECK_EVERY, Fact, LIMIT, StorageProbe, Why, came};
use crate::storage_guard::{BITLOCKER, Distrust, LOOK, Whom};

/// Windows' answer: every volume's state.
pub type Answer = Result<Vec<Encryption>, WmiError>;
/// What runs once the connection to Windows' service stands: it asks with what it is given, or
/// says why not.
pub type Asking = Box<dyn FnOnce(&dyn Fn() -> Answer) -> Result<Answer, Why> + Send>;
/// The drives' paths and the volumes' names.
pub(crate) type Known = (BTreeSet<String>, BTreeSet<String>);

#[derive(Default)]
enum State {
    /// Not asked on this visit to the page.
    #[default]
    Idle,
    /// Connecting, then looking at the lists; since when.
    Looking(Duration),
    /// The question itself is out; since when, which is what its time counts from.
    Asked(Duration),
    /// Not asked after all, and since when: tried again later ([`Question::waits`]).
    Waits(Why, Duration),
    Answered(Fact<Vec<Encryption>>),
}

/// What its thread tells.
enum Step {
    Asked,
    Done(Result<Fact<Vec<Encryption>>, Why>),
}

#[derive(Default)]
pub(crate) struct Question {
    state: State,
    /// The volumes there were.
    of: BTreeSet<String>,
    steps: Option<Receiver<Step>>,
}

impl Question {
    /// Whether its thread is still at it.
    pub fn out(&self) -> bool {
        self.steps.is_some()
    }

    /// The page was opened: an answer from before is old.
    pub fn new_visit(&mut self) {
        if matches!(self.state, State::Answered(_)) {
            self.state = State::Idle;
        }
    }

    /// New lists were taken in.
    pub fn listed(&mut self) {
        if matches!(self.state, State::Waits(Why::Reading, _)) {
            self.state = State::Idle;
        }
    }

    /// Why it isn't tried right now: the look showed something else than is known, so not before
    /// the next lists; or a drive slept, or the lists were slow, so not for a while.
    pub fn waits(&self, now: Duration) -> Option<Why> {
        match self.state {
            State::Waits(why, t) if why == Why::Reading || now.saturating_sub(t) < CHECK_EVERY => {
                Some(why)
            }
            _ => None,
        }
    }

    /// Whether it is time: once a visit, and again only for a volume that came since.
    pub fn due(&self, now: Duration, volumes: &BTreeSet<String>) -> bool {
        match self.state {
            State::Idle => true,
            State::Waits(..) => self.waits(now).is_none(),
            State::Answered(_) => !volumes.is_subset(&self.of),
            State::Looking(_) | State::Asked(_) => false,
        }
    }

    /// Asks, on a thread of its own: connects first, then looks whether Windows still lists what
    /// is `known` and whether each drive is awake. Whether that was started. A drive plugged in
    /// after the look is asked with the others: that gap is short, but as long as Windows takes
    /// to start what answers, and nothing can close it.
    pub fn ask<P: StorageProbe>(
        &mut self,
        probe: &P,
        distrust: &Distrust,
        me: u64,
        now: Duration,
        known: Known,
    ) -> bool {
        let Some(out) = distrust.take(vec![LOOK.into()], me) else {
            return false;
        };
        let (tx, rx) = channel();
        (self.state, self.of) = (State::Looking(now), known.1.clone());
        self.steps = Some(rx);
        let (own, record, steps) = (probe.clone(), distrust.clone(), tx.clone());
        let mark = (out.since, me);
        let asking: Asking =
            Box::new(move |ask| look_and_ask(&own, &record, mark, &known, &steps, ask));
        let own = probe.clone();
        let record = distrust.clone();
        probe.spawn(Box::new(move || {
            let answer = own.bitlocker(asking);
            let done = answer.map(|a| {
                a.map_err(|e| match e {
                    WmiError::Missing => Why::Missing,
                    WmiError::Denied => Why::Refused,
                    WmiError::Failed(_) => Why::Failed,
                    WmiError::TimedOut => {
                        // On a drive, but which one isn't known; when it was the connection, no
                        // drive was asked.
                        if record.asking_bitlocker() {
                            record.add(&[BITLOCKER.into()]);
                        }
                        Why::TimedOut
                    }
                })
            });
            drop(out);
            // Nobody waits any more when the page was closed.
            let _ = tx.send(Step::Done(done));
        }));
        true
    }

    /// Takes in what came by `deadline`; whether an end did.
    pub fn take(&mut self, now: Duration, deadline: Instant, distrust: &Distrust) -> bool {
        while let Some(steps) = &self.steps {
            let left = deadline.saturating_duration_since(Instant::now());
            let (state, came) = match steps.recv_timeout(left) {
                Ok(Step::Asked) => {
                    self.state = State::Asked(now);
                    continue;
                }
                Ok(Step::Done(Ok(answer))) => (State::Answered(answer), true),
                Ok(Step::Done(Err(why))) => (State::Waits(why, now), true),
                // Its thread ended without an answer.
                Err(RecvTimeoutError::Disconnected) => (State::Answered(Err(Why::Failed)), false),
                Err(RecvTimeoutError::Timeout) => {
                    if let State::Asked(t) = self.state
                        && now.saturating_sub(t) >= LIMIT
                    {
                        distrust.add(&[BITLOCKER.into()]);
                    }
                    return false;
                }
            };
            (self.state, self.steps) = (state, None);
            return came;
        }
        false
    }

    /// The volume's state as Windows gave it, or why there is none; none when it wasn't asked
    /// for this volume.
    pub fn answer(&self, id: &str, now: Duration) -> Option<Fact<Encryption>> {
        if !self.of.contains(id) {
            return None;
        }
        let late = |t: Duration| {
            let late = now.saturating_sub(t) >= LIMIT;
            Err(if late { Why::TimedOut } else { Why::Reading })
        };
        Some(match &self.state {
            State::Idle | State::Waits(..) => return None,
            State::Looking(t) | State::Asked(t) => late(*t),
            State::Answered(Err(why)) => Err(*why),
            State::Answered(Ok(all)) => {
                let own = |e: &&Encryption| {
                    let of = e.volume.as_ref();
                    of.is_some_and(|v| v.eq_ignore_ascii_case(id))
                };
                all.iter().find(own).cloned().ok_or(Why::LeftOut)
            }
        })
    }
}

/// Looks, and asks if nothing speaks against it.
fn look_and_ask<P: StorageProbe>(
    p: &P,
    distrust: &Distrust,
    mark: (Instant, u64),
    known: &Known,
    steps: &Sender<Step>,
    ask: &dyn Fn() -> Answer,
) -> Result<Answer, Why> {
    let start = Instant::now();
    // The drives last: nearest to the question.
    let look = || {
        let volumes = p.volumes();
        (p.disks(), volumes)
    };
    let (disks, volumes) = distrust.question(p, Whom::Lists, "listed again", look, |l| {
        came(l.0.is_some() && l.1.is_some())
    });
    // One that took longer may tell what was there before.
    if start.elapsed() >= distrust.soon() {
        return Err(Why::SlowList);
    }
    let disks = disks.map(|all| all.into_iter().map(|d| d.path).collect());
    let volumes = volumes.map(|all| all.into_iter().collect());
    if disks.as_ref() != Some(&known.0) || volumes.as_ref() != Some(&known.1) {
        return Err(Why::Reading);
    }
    // Not either once the page was closed.
    if !distrust.look_is_over(mark.0, mark.1) || steps.send(Step::Asked).is_err() {
        return Err(Why::Reading);
    }
    // What isn't told counts as asleep.
    if !known.0.iter().all(|d| distrust.awake(p, d) == Some(true)) {
        return Err(Why::AllAsleep);
    }
    let said = |a: &Answer| came(a.is_ok());
    Ok(distrust.question(p, Whom::Every, "BitLocker", ask, said))
}
