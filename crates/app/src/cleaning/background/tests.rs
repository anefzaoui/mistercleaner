use std::cell::Cell;

use super::*;

const EDGE: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
const BETA: &str = r"C:\Program Files (x86)\Microsoft\Edge Beta\Application\msedge.exe";
const WEBVIEW: &str =
    r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\159.0.0.0\msedgewebview2.exe";

fn process(id: u32) -> Process {
    Process {
        id,
        started: 1_000 + u64::from(id),
    }
}

fn program(id: u32, path: &str) -> Program {
    Program {
        process: process(id),
        path: Some(path.into()),
        ours: true,
        window: false,
    }
}

/// The lock file held by the first of `programs`.
fn held(programs: Vec<Program>) -> Now {
    Now {
        lock: Lock::Held,
        holders: vec![programs[0].process],
        programs,
    }
}

/// Edge as the test machine showed it 45 seconds after its last window closed: 5 programs, none with
/// a window, one with the lock file.
fn background(id: u32) -> Now {
    held((id..id + 5).map(|n| program(n, EDGE)).collect())
}

fn with_window(mut now: Now, at: usize) -> Now {
    now.programs[at].window = true;
    now
}

fn closed() -> Now {
    Now {
        lock: Lock::NotThere,
        holders: vec![],
        programs: vec![],
    }
}

/// A made-up PC: one look after the other, the last one for ever.
struct Made {
    looks: Vec<Option<Now>>,
    at: usize,
    asked: Vec<Process>,
    /// How many looks had been taken when it was asked.
    asked_at: usize,
    can_ask: bool,
    waited: Duration,
}

fn made(looks: Vec<Now>) -> Made {
    Made {
        looks: looks.into_iter().map(Some).collect(),
        at: 0,
        asked: vec![],
        asked_at: 0,
        can_ask: true,
        waited: Duration::ZERO,
    }
}

impl Pc for Made {
    fn now(&mut self) -> Option<Now> {
        let now = self.looks[self.at.min(self.looks.len() - 1)].clone();
        self.at += 1;
        now
    }

    fn ask(&mut self, process: Process) -> bool {
        self.asked.push(process);
        self.asked_at = self.at;
        self.can_ask
    }

    fn wait(&mut self, time: Duration) {
        self.waited += time;
    }
}

fn yes(pc: &mut Made) -> Ended {
    end_it(pc, process(10), Answer::End, &|| false)
}

#[test]
fn an_edge_without_a_window_is_its_background_part() {
    assert_eq!(judge(&background(10)), Found::Background(process(10)));
    // An account's own copy, and other letters.
    let own = r"C:\Users\someone\AppData\Local\microsoft\EDGE\Application\MSEDGE.EXE";
    let now = held(vec![program(10, own)]);
    assert_eq!(judge(&now), Found::Background(process(10)));
}

#[test]
fn a_window_of_any_edge_is_someones_work() {
    for at in 0..5 {
        assert_eq!(judge(&with_window(background(10), at)), Found::Open, "{at}");
    }
    // One whose file Windows doesn't tell may be Edge's.
    let mut now = background(10);
    now.programs[3].path = None;
    assert_eq!(judge(&now), Found::Background(process(10)));
    assert_eq!(judge(&with_window(now, 3)), Found::Open);
    // Another program's window isn't.
    let mut now = background(10);
    now.programs.push(program(40, BETA));
    assert_eq!(judge(&with_window(now, 5)), Found::Background(process(10)));
}

#[test]
fn a_free_lock_file_means_closed() {
    for lock in [Lock::Free, Lock::NotThere] {
        let now = Now { lock, ..closed() };
        assert_eq!(judge(&now), Found::Closed);
    }
}

#[test]
fn only_edges_own_program_file_counts() {
    for other in [
        WEBVIEW,
        BETA,
        r"C:\Tools\msedge.exe",
        r"C:\Tools\backup.exe",
        r"C:\Edge\Application\msedge.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe\x.exe",
    ] {
        assert_eq!(
            judge(&held(vec![program(10, other)])),
            Found::Other,
            "{other}"
        );
    }
    // Edge and another program have it open.
    let mut now = background(10);
    now.programs.push(program(40, r"C:\Tools\backup.exe"));
    now.holders.push(process(40));
    assert_eq!(judge(&now), Found::Other);
}

#[test]
fn what_cant_be_told_is_never_the_background_part() {
    let unknown = |change: &dyn Fn(&mut Now)| {
        let mut now = background(10);
        change(&mut now);
        judge(&now)
    };
    let changes: [&dyn Fn(&mut Now); 7] = [
        &|n| n.lock = Lock::Unknown,
        &|n| n.holders.clear(),
        &|n| n.holders = vec![process(99)],
        // The number is there, but it is another program's by now.
        &|n| n.holders[0].started += 1,
        &|n| n.programs[0].path = None,
        &|n| n.programs[0].ours = false,
        &|n| n.holders.push(process(11)),
    ];
    for (at, change) in changes.iter().enumerate() {
        assert_eq!(unknown(change), Found::Unknown, "{at}");
    }
    let mut pc = made(vec![]);
    pc.looks = vec![None];
    assert_eq!(look(&mut pc), Found::Unknown);
}

#[test]
fn it_is_asked_once_and_waited_for() {
    let mut pc = made(vec![
        background(10),
        background(10),
        background(10),
        closed(),
    ]);
    assert_eq!(yes(&mut pc), Ended::Closed);
    assert_eq!(pc.asked, [process(10)]);
    // Two looks more that found it running, then as many free ones as it takes.
    assert_eq!(pc.at, 1 + 2 + SETTLED as usize);
}

#[test]
fn leaving_it_is_the_answer_beforehand_and_asks_nobody() {
    assert_eq!(Answer::default(), Answer::Leave);
    let mut pc = made(vec![background(10)]);
    let left = end_it(&mut pc, process(10), Answer::default(), &|| false);
    assert_eq!(left, Ended::Left);
    assert_eq!((pc.asked.len(), pc.at), (0, 0));
}

#[test]
fn a_window_that_opened_since_the_question_stops_it() {
    let mut pc = made(vec![with_window(background(10), 0)]);
    assert_eq!(yes(&mut pc), Ended::WindowOpened);
    assert!(pc.asked.is_empty());
    // While it is waited for: the person has opened Edge again.
    let mut pc = made(vec![background(10), with_window(background(30), 0)]);
    assert_eq!(yes(&mut pc), Ended::WindowOpened);
    assert_eq!(pc.asked, [process(10)]);
}

#[test]
fn another_one_than_the_question_was_about_is_not_asked() {
    let mut other_start = background(10);
    other_start.programs[0].process.started += 1;
    other_start.holders[0].started += 1;
    for now in [
        background(30),
        other_start,
        held(vec![program(10, WEBVIEW)]),
    ] {
        let mut pc = made(vec![now.clone()]);
        assert_eq!(yes(&mut pc), Ended::NotAsked, "{now:?}");
        assert!(pc.asked.is_empty());
    }
    let mut pc = made(vec![]);
    pc.looks = vec![None];
    assert_eq!(yes(&mut pc), Ended::NotAsked);
    assert!(pc.asked.is_empty());
}

#[test]
fn it_is_asked_only_after_the_last_look() {
    let mut pc = made(vec![background(10), closed()]);
    yes(&mut pc);
    assert_eq!(pc.asked_at, 1);
}

#[test]
fn one_that_stays_is_left_after_thirty_seconds() {
    let mut pc = made(vec![background(10)]);
    assert_eq!(yes(&mut pc), Ended::Stays);
    assert_eq!(pc.asked, [process(10)], "never asked again");
    assert_eq!(pc.waited, Duration::from_secs(30));
}

/// It is never said to have been asked: not waited for either.
#[test]
fn one_that_cant_be_asked_is_not_said_to_have_been() {
    let mut pc = made(vec![background(10)]);
    pc.can_ask = false;
    assert_eq!(yes(&mut pc), Ended::CantAsk);
    assert_eq!(pc.waited, Duration::ZERO);
    let words = Ended::CantAsk.words().unwrap();
    assert!(!words.contains("was asked"), "{words}");
}

/// Asked, and then nobody can tell: it isn't said to run still.
#[test]
fn what_cant_be_told_afterwards_is_said_so() {
    for last in [None, Some(held(vec![program(40, r"C:\Tools\backup.exe")]))] {
        let mut pc = made(vec![background(10)]);
        pc.looks.push(last.clone());
        assert_eq!(yes(&mut pc), Ended::Unclear, "{last:?}");
        assert_eq!(pc.asked, [process(10)]);
    }
    let words = Ended::Unclear.words().unwrap();
    assert!(!words.contains("still runs"), "{words}");
}

/// The three quiet seconds hold at the end of the thirty too.
#[test]
fn a_lock_file_free_at_the_last_look_is_still_watched() {
    for first_free in LOOKS - SETTLED + 2..=LOOKS {
        let mut looks = vec![background(10); first_free as usize];
        // It stays free.
        let mut pc = made([looks.clone(), vec![closed()]].concat());
        assert_eq!(yes(&mut pc), Ended::Closed, "{first_free}");
        assert_eq!(pc.at, (first_free + SETTLED) as usize);
        // Edge comes back before the three seconds are over.
        looks.extend(vec![closed(); SETTLED as usize - 1]);
        looks.push(background(30));
        let mut pc = made(looks);
        assert_eq!(yes(&mut pc), Ended::CameBack, "{first_free}");
    }
}

#[test]
fn a_new_background_part_is_told_and_not_asked() {
    // At once, and after the lock file was free for a moment.
    for free in 0..SETTLED as usize {
        let mut looks = vec![background(10)];
        looks.extend(vec![closed(); free]);
        looks.push(background(30));
        let mut pc = made(looks);
        assert_eq!(yes(&mut pc), Ended::CameBack, "{free}");
        assert_eq!(pc.asked, [process(10)]);
    }
}

#[test]
fn one_that_ended_by_itself_needs_no_asking() {
    let mut pc = made(vec![closed()]);
    assert_eq!(yes(&mut pc), Ended::Closed);
    assert!(pc.asked.is_empty());
}

#[test]
fn waiting_can_be_stopped() {
    let looks = Cell::new(0);
    let stop = || {
        looks.set(looks.get() + 1);
        looks.get() > 3
    };
    let mut pc = made(vec![background(10)]);
    assert_eq!(
        end_it(&mut pc, process(10), Answer::End, &stop),
        Ended::Stopped
    );
    assert_eq!(pc.waited, STEP * 3);
}

/// The act is off: whoever calls it, nobody is asked, and the PC isn't even looked at.
#[test]
fn while_the_ability_is_off_nobody_is_asked() {
    let mut pc = made(vec![background(10), closed()]);
    let ended = end(&mut pc, process(10), Answer::End, &|| false);
    if abilities::END_EDGE_BACKGROUND {
        assert_eq!(ended, Ended::Closed);
    } else {
        assert_eq!(ended, Ended::Off);
        assert_eq!((pc.asked.len(), pc.at), (0, 0));
    }
}

#[test]
fn the_words_say_what_ends_and_promise_nothing() {
    let q = Question::new(812, 340 << 20);
    let all = q.lines.join("\n");
    for word in [
        "812 files",
        "stay.",
        "notifications",
        "sign you out",
        "never forces",
        "No setting",
        "without a window",
    ] {
        assert!(all.contains(word), "{word}: {all}");
    }
    assert!(Question::new(1, 10).lines[0].contains("1 file ("));
    assert!(Question::new(1, 10).lines[0].ends_with("stays."));
    for ended in [
        Ended::WindowOpened,
        Ended::Stays,
        Ended::CantAsk,
        Ended::Unclear,
        Ended::CameBack,
        Ended::NotAsked,
        Ended::Stopped,
    ] {
        let words = ended.words().unwrap();
        assert!(words.contains("files stay"), "{words}");
        assert!(!ended.look_again());
    }
    assert!(Ended::Closed.look_again());
    assert_eq!(Ended::Left.words(), None);
}
