//! What Debloat > Apps says about removing apps (#30). Nothing here promises more than is known:
//! "Removed" is said only of what is gone, and coming back is a try unless Windows said it has the
//! files.

use mcl_changes::Back;
use mcl_debloat::apps::{App, Kept, LeftStore, Work};

use super::apps_text;
use super::work::{Asked, Closed, Failure, NotBack, Past, PastState, Stay};
use crate::pages::custom::size_text;

/// Why the button is closed.
pub fn closed(why: Closed) -> &'static str {
    match why {
        Closed::NotYet => {
            "This page only shows your apps for now. Removing them, with a way to get them back, \
             comes in a later version."
        }
        Closed::NotHere => {
            "This build is for trying Mister Cleaner out: it removes apps only in a virtual \
             machine, and this is none."
        }
        Closed::Raised => {
            "Mister Cleaner runs as administrator. Close it and start it normally to remove apps: \
             they belong to your account, and need no administrator."
        }
    }
}

/// Under the list while nothing is ticked.
pub const HINT: &str = "Tick the apps you don't want. Before anything is removed you see what goes \
                        with each, and whether it can come back.";

/// How many apps are ticked, their size, and how many of them the search hides.
pub fn ticked(apps: usize, bytes: u64, all_measured: bool, hidden: usize) -> String {
    let size = match (bytes, all_measured) {
        (0, _) => String::new(),
        (n, true) => format!(", {}", size_text(n)),
        (n, false) => format!(", at least {}", size_text(n)),
    };
    let hidden = match hidden {
        0 => String::new(),
        n if n == apps => " The search hides them.".to_owned(),
        n => format!(" The search hides {n} of them."),
    };
    format!("Ticked: {}{size}.{hidden}", apps_text(apps))
}

/// Said when several were ticked at once and some of them weren't.
pub fn not_ticked(n: usize) -> String {
    match n {
        1 => "1 app wasn't ticked: it may not come back, as this copy isn't known to be from the \
              Microsoft Store, or the Store no longer has it. Tick it by itself if you want it gone."
            .to_owned(),
        n => format!(
            "{n} apps weren't ticked: they may not come back, as these copies aren't known to be from the \
             Microsoft Store, or the Store no longer has them. Tick each by itself if you want it gone."
        ),
    }
}

/// The way to an app's page in the Microsoft Store: a link in the question, a button of the results.
pub const OPEN_STORE: &str = "Open in the Store";

/// The button of the page.
pub const REMOVE: &str = "Remove...";

/// The question's title, for the apps that can go.
pub fn title(asked: &[Asked]) -> String {
    let going: Vec<&Asked> = asked.iter().filter(|a| a.goes.is_ok()).collect();
    match going[..] {
        [] => "None of these apps can be removed".to_owned(),
        [one] => format!("Remove {}?", one.app.name()),
        _ => format!("Remove {}?", apps_text(going.len())),
    }
}

/// The question's button, for the apps the person agreed to.
pub fn button(agreed: usize) -> String {
    match agreed {
        0 => "Remove".to_owned(),
        n => format!("Remove {}", apps_text(n)),
    }
}

/// What holds for every app, before the list of them: the loss first.
pub fn lost(apps: usize) -> [String; 3] {
    let one = apps == 1;
    let deleted = if one {
        "What this app keeps in itself is deleted: your data, settings and sign-ins there. None of \
         that comes back, also when the app does."
    } else {
        "What these apps keep in themselves is deleted: your data, settings and sign-ins there. \
         None of that comes back, also when an app does."
    };
    let open = if one {
        "If it is open, it is closed, and what you haven't saved in it is lost."
    } else {
        "An app that is open is closed, and what you haven't saved in it is lost."
    };
    let others = if one {
        "It goes for your account only: other accounts of this PC keep it. If the Microsoft Store \
         has it, installing it again needs the internet. Windows may bring it back by itself, for example \
         with a new version of Windows."
    } else {
        "They go for your account only: other accounts of this PC keep them. If the Microsoft \
         Store has one, installing it again needs the internet. Windows may bring some back by itself, for \
         example with a new version of Windows."
    };
    [deleted, open, others].map(str::to_owned)
}

/// What the person may lose with one app. What nobody has looked up is said to be unknown.
pub fn loses(app: &App) -> String {
    let Some(Work { what, kept }) = app.made() else {
        return "It isn't known what this app keeps. What you made in it may be nowhere else, and \
                is lost then."
            .to_owned();
    };
    match kept {
        Kept::InTheApp => format!("You may lose {what}: they may be nowhere else."),
        Kept::Account => {
            format!("You may lose {what}, as far as your account doesn't have them yet.")
        }
        Kept::Files(place) => format!(
            "Files you saved stay, {what} too: they are usually in {place}. Its settings go."
        ),
        Kept::Nothing => "As far as is known, only its settings are lost.".to_owned(),
        Kept::Opens => {
            "Your files stay, but this PC may no longer open the photos, videos or sounds \
                        that need it, in any app. Its settings go."
                .to_owned()
        }
    }
}

/// How one app comes back, for the question. `left`: how it is known that the Store doesn't have it any
/// more. `from_store`: whether it came from there; none when Windows couldn't say.
pub fn comes_back(back: Back, left: Option<LeftStore>, from_store: Option<bool>) -> String {
    match back {
        Back::Store => format!("{STORE_MAY}; look there before you remove it. {CAN_TRY}"),
        Back::Nowhere if left.is_none() => {
            let why = match from_store {
                Some(false) => "this copy didn't come from the Microsoft Store",
                _ => "Windows couldn't say where it came from",
            };
            format!("{NOT_BY_US}: {why}. {DONT_COUNT}")
        }
        _ => came_back(back, left),
    }
}

/// Whether an administrator could still bring it back from files Windows kept isn't known here.
const NOT_BY_US: &str = "Mister Cleaner can't put it back";
const DONT_COUNT: &str = "Windows may have kept its files, but don't count on getting it back.";
const STORE_MAY: &str = "The Microsoft Store may still have it";
const CAN_TRY: &str = "Mister Cleaner can try to put it back itself, but Windows may refuse: often it has \
                       kept no files of it.";

/// Of an app that Windows had kept the files of, when it doesn't say so any more.
pub const NOT_SAID_KEPT: &str = "Windows doesn't say that it still has its files, so it can't be put back from here. \
                                 Look for it in the Microsoft Store, or use its installer.";

/// Of an app that is gone and that couldn't be put back when it was last tried.
pub const REFUSED: &str = "Putting it back didn't work when it was last tried, and may not work now either. The \
                           Microsoft Store may still have it.";

/// Of an app Windows couldn't be asked about.
pub const NOT_LOOKED: &str = "Mister Cleaner couldn't look whether it is there now: open this list again to look once \
                              more.";

/// The same of an app that is gone.
pub fn came_back(back: Back, left: Option<LeftStore>) -> String {
    let never = |why: &str| format!("{NOT_BY_US}: {why}. {DONT_COUNT}");
    match (back, left) {
        (Back::Here, _) => "Windows keeps its files, so Mister Cleaner can try to put it back, without \
                            your data. Windows may refuse: then look for it in the Microsoft Store, \
                            which may still have it."
            .to_owned(),
        (Back::Store, _) => format!("{STORE_MAY}. {CAN_TRY}"),
        (Back::Nowhere, Some(LeftStore::Told)) => {
            never("Microsoft says that the Microsoft Store no longer has it")
        }
        (Back::Nowhere, Some(LeftStore::Seen)) => {
            never("it wasn't in the Microsoft Store any more when we last looked")
        }
        // The journal doesn't keep where it came from.
        (Back::Nowhere, None) => format!("{NOT_BY_US}. {DONT_COUNT}"),
    }
}

/// The box an app needs before it goes: when what is lost with it may be nowhere else, when files may
/// no longer open without it, when nobody knows what is lost, or when no way back is known. None for one that goes with the button alone.
pub fn although(app: &App, back: Back) -> Option<String> {
    let lost = match app.made() {
        None => Some("it isn't known what is lost with it".to_owned()),
        Some(w) if w.kept == Kept::Opens => {
            Some("some photos, videos or sounds may no longer open".to_owned())
        }
        Some(w) if matches!(w.kept, Kept::InTheApp | Kept::Account) => {
            Some(format!("{} may be lost", w.what))
        }
        Some(_) => None,
    };
    let why = match (back, lost) {
        (Back::Nowhere, Some(lost)) => format!("Mister Cleaner can't put it back, and {lost}"),
        (Back::Nowhere, None) => "Mister Cleaner can't put it back".to_owned(),
        (_, Some(lost)) => lost,
        (_, None) => return None,
    };
    Some(format!("Remove it, although {why}"))
}

/// Why an app stays, as a sentence about it.
pub fn stays(why: &Stay) -> String {
    match why {
        Stay::Updated => "It was updated meanwhile, so it stays. Tick it again if you still want \
                          it gone."
            .to_owned(),
        Stay::Gone => "It was already gone.".to_owned(),
        Stay::Needed => "It stays: Windows or other apps need it, or may need it.".to_owned(),
        Stay::Changed => "Something about it changed meanwhile, so it stays. Tick it again if you \
                          still want it gone."
            .to_owned(),
        Stay::Unread => {
            "It stays: Windows couldn't be asked about it just now. Try again later.".to_owned()
        }
        Stay::InUse => "It stays: it is open. Close it and try again.".to_owned(),
        Stay::Denied => "It stays: Windows, or a rule of this PC's owner, doesn't allow removing \
                         it."
        .to_owned(),
        Stay::NotTried => {
            "It is still there: something went wrong before its turn. The reason is in Mister \
             Cleaner's log."
                .to_owned()
        }
        Stay::Other(why) => format!("It stays. Windows' answer: {why}."),
    }
}

/// The same in the list of results, short.
pub fn stays_short(why: &Stay) -> &'static str {
    match why {
        Stay::Updated => "Stays: updated meanwhile",
        Stay::Gone => "Was already gone",
        Stay::Needed => "Stays: needed",
        Stay::Changed => "Stays: changed meanwhile",
        Stay::Unread => "Stays: couldn't be read",
        Stay::InUse => "Stays: it is open",
        Stay::Denied => "Stays: not allowed",
        Stay::NotTried => "Still there: not tried",
        Stay::Other(_) => "Stays: Windows refused",
    }
}

/// While the look at the ticked apps waits for another page of this Mister Cleaner.
pub const WAITS: &str = "Another page of Mister Cleaner is at work, or its question is open. This \
                         goes on by itself after it.";

/// While a removal or a return waits for it, which isn't done long after the person said so.
pub const WAITS_SHORTLY: &str = "Another page of Mister Cleaner is at work, or its question is open. \
                                 This waits for it up to ten seconds, and is given up after that.";

/// The same for the results, which are shown as they were last read.
pub const LOOK_WAITS: &str = "Another page of Mister Cleaner is at work, or its question is open. \
                              What is new since is shown here by itself after it.";

/// Why an order wasn't carried out.
pub fn failure(why: &Failure) -> String {
    match why {
        Failure::Closed(why) => closed(*why).to_owned(),
        Failure::Busy => "Another page of Mister Cleaner is at work, or its question is open. Try \
                          again after it."
            .to_owned(),
        Failure::InUse => {
            "The record of changes is in use, maybe by another Mister Cleaner. Close \
                           that one, or try again in a moment."
                .to_owned()
        }
        Failure::Damaged => "Mister Cleaner's record of changes is damaged, so nothing is removed \
                             or put back."
            .to_owned(),
        Failure::Insecure => "Other accounts of this PC can change Mister Cleaner's record of \
                              changes, so nothing is removed or put back."
            .to_owned(),
        Failure::Broke => {
            "Something went wrong inside Mister Cleaner. The reason is in its log.".to_owned()
        }
        Failure::Other(why) => format!("It didn't work: {why}."),
    }
}

/// After a removal that couldn't start, or broke on its way.
pub fn removal_failed(why: &Failure) -> String {
    match why {
        // How far it came isn't known: never "nothing was removed".
        Failure::Broke => "Something went wrong inside Mister Cleaner while it removed apps. The \
                           list shows which are still there; the reason is in the log."
            .to_owned(),
        why => format!("No app was removed. {}", failure(why)),
    }
}

/// A removal that was cut is told of this long after it, in milliseconds.
const TOLD_FOR: u64 = 7 * 24 * 60 * 60 * 1000;

/// What the page says by itself of the removals in the journal, the newest first: one that was cut,
/// and what isn't known yet. None when there is nothing to tell.
pub fn unfinished(past: &[Past], now: u64) -> Option<String> {
    let last = past.first()?;
    if last.cut && now.abs_diff(last.time) < TOLD_FOR {
        return Some(
            "Mister Cleaner ended while it removed apps. \"Removed apps\" shows what became of \
             them; one that isn't there wasn't tried, and is still installed."
                .to_owned(),
        );
    }
    let mut open = past.iter().filter_map(|p| match p.state {
        PastState::NotKnown => Some((p, "Windows hasn't said yet whether it removed")),
        PastState::MaybeBack => Some((p, "It isn't known yet whether Windows put back")),
        _ => None,
    });
    let (p, what) = open.next()?;
    let more = match open.count() {
        0 => String::new(),
        n => format!(", nor what became of {} more", apps_text(n)),
    };
    Some(format!(
        "{what} {}{more}. Open \"Removed apps\" to look again.",
        p.info.name
    ))
}

/// Why an app wasn't put back, for the one named `name`. `left`: how it is known that the Store doesn't
/// have it any more.
pub fn not_back(name: &str, left: Option<LeftStore>, why: &NotBack) -> String {
    match why {
        NotBack::NotKnownYet => format!(
            "{name} can't be put back yet: Windows hasn't said whether it removed it. Try \
             again in ten minutes."
        ),
        NotBack::NoAnswer => format!(
            "Windows didn't answer in time about {name}. It may still come back: look at the list \
             of apps in a few minutes."
        ),
        NotBack::There => format!("{name} is there already, so nothing was done."),
        NotBack::Failed => {
            let next = match left {
                None => "The Microsoft Store may still have it.",
                Some(_) => "Mister Cleaner knows no other way to get it back.",
            };
            format!(
                "{name} couldn't be put back: Windows no longer has its files, or couldn't use them. \
                 {next}"
            )
        }
        NotBack::OtherAccount => {
            format!("{name} was removed for another account, which has to put it back itself.")
        }
        NotBack::Order(Failure::Broke) => format!(
            "Something went wrong while putting {name} back. The list of apps shows whether it is \
             there."
        ),
        NotBack::Order(why) => format!("{name} wasn't put back. {}", failure(why)),
        NotBack::Other(why) => format!("{name} wasn't put back: {why}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_debloat::apps::{Package, Place, Signed, group};

    fn app(name: &str, by: &str) -> App {
        let package = Package {
            name: name.into(),
            publisher_id: by.into(),
            signed: Signed::Other,
            place: Place::Elsewhere,
            ..Package::default()
        };
        let group = group(&package).expect("an app");
        App { package, group }
    }

    const MS: &str = "8wekyb3d8bbwe";

    /// Whether Windows kept an app's files isn't known before the click: nothing is promised.
    #[test]
    fn an_app_from_the_store_is_promised_no_more_than_the_store() {
        let said = comes_back(Back::Store, None, Some(true));
        assert!(said.starts_with("The Microsoft Store may still have it; look there before"));
        // Of one that is gone already there is nothing to look up before.
        let gone = came_back(Back::Store, None);
        assert!(
            gone.starts_with("The Microsoft Store may still have it. ") && !gone.contains("before")
        );
        // Nor is one Windows says it keeps.
        for back in [Back::Here, Back::Store] {
            let said = comes_back(back, None, Some(true));
            assert!(said.contains("Windows may refuse") && said.contains("Microsoft Store"));
            assert!(!said.contains("can put it back"));
        }
    }

    #[test]
    fn the_question_says_what_holds_for_every_app() {
        for n in [1, 3] {
            let [deleted, open, others] = lost(n);
            assert!(deleted.contains("is deleted") && deleted.contains("None of that comes back"));
            assert!(open.contains("is closed") && open.contains("haven't saved in it is lost"));
            assert!(others.contains("other accounts of this PC keep"));
            assert!(others.contains("needs the internet") && others.contains("may bring"));
        }
    }

    /// One app of each kind: its words, and whether it needs a yes of its own.
    #[test]
    fn each_kind_of_loss_has_its_words_and_the_careful_choice() {
        for (name, by, says, alone) in [
            (
                "Microsoft.MSPaint",
                MS,
                "lose your Paint 3D projects: they may be nowhere",
                true,
            ),
            (
                "king.com.Saga",
                "abc",
                "lose your progress in the game: they may",
                true,
            ),
            (
                "Microsoft.Todos",
                MS,
                "your lists and tasks, as far as your account",
                true,
            ),
            (
                "Microsoft.Paint",
                MS,
                "your pictures too: they are usually in Pictures",
                false,
            ),
            (
                "Microsoft.WindowsCalculator",
                MS,
                "only its settings are lost",
                false,
            ),
            (
                "Microsoft.HEVCVideoExtension",
                MS,
                "may no longer open the photos, videos or sounds",
                true,
            ),
            (
                "Somebody.TheirApp",
                "abc",
                "isn't known what this app keeps",
                true,
            ),
            (
                "Microsoft.GamingApp",
                MS,
                "isn't known what this app keeps",
                true,
            ),
        ] {
            let app = app(name, by);
            assert!(loses(&app).contains(says), "{name}: {}", loses(&app));
            assert_eq!(although(&app, Back::Store).is_some(), alone, "{name}");
            // Without a way back every app needs it.
            let never = although(&app, Back::Nowhere).expect(name);
            assert!(
                never.contains("Mister Cleaner can't put it back"),
                "{never}"
            );
        }
    }

    /// Where the text above it warns that something may be lost, the box says it too, whether or not
    /// the app can come back.
    #[test]
    fn the_box_names_what_the_text_says_may_be_lost() {
        const MS: &str = "8wekyb3d8bbwe";
        for (name, what) in [
            ("Microsoft.Office.OneNote", "your notebooks may be lost"),
            ("Microsoft.PowerAutomateDesktop", "your flows may be lost"),
            ("Microsoft.Todos", "your lists and tasks may be lost"),
            ("Microsoft.Whiteboard", "your boards may be lost"),
            (
                "Microsoft.WindowsAlarms",
                "your alarms and timers may be lost",
            ),
        ] {
            let app = app(name, MS);
            assert!(loses(&app).starts_with("You may lose"), "{name}");
            for back in [Back::Here, Back::Store, Back::Nowhere] {
                let said = although(&app, back).expect(name);
                assert!(said.contains(what), "{said}");
                let never = said.contains("Mister Cleaner can't put it back");
                assert_eq!(never, back == Back::Nowhere, "{said}");
            }
        }
    }

    #[test]
    fn a_broken_removal_is_never_said_to_have_done_nothing() {
        assert!(!removal_failed(&Failure::Broke).contains("No app was removed"));
        assert!(removal_failed(&Failure::InUse).starts_with("No app was removed."));
        assert!(removal_failed(&Failure::Busy).starts_with("No app was removed."));
    }

    /// The same Mister Cleaner is never told to be closed, and another one isn't called a page. Another
    /// program can have the record too, so who it is stays a guess.
    #[test]
    fn another_page_is_told_from_another_mister_cleaner() {
        let (page, other) = (failure(&Failure::Busy), failure(&Failure::InUse));
        assert!(page.contains("Another page of Mister Cleaner") && !page.contains("Close"));
        assert!(other.contains("maybe by another Mister Cleaner") && !other.contains("page"));
    }

    /// Where an app that wasn't ticked is now isn't known: only that this copy didn't come from the
    /// Store, or that the Store no longer has it.
    #[test]
    fn an_app_from_elsewhere_isnt_said_to_be_missing_in_the_store() {
        for n in [1, 2] {
            let said = not_ticked(n);
            assert!(!said.contains("in the Microsoft Store"), "{said}");
            assert!(said.contains("may not come back"), "{said}");
        }
    }

    #[test]
    fn a_try_is_said_as_one() {
        assert!(comes_back(Back::Store, None, Some(true)).contains("can try"));
        for left in [None, Some(LeftStore::Told), Some(LeftStore::Seen)] {
            let said = comes_back(Back::Nowhere, left, Some(left.is_some()));
            assert!(
                !said.contains("can try") && !said.contains("may still have it"),
                "{said}"
            );
            // Windows may still have its files, and an installer may not exist. As administrator it
            // brought such apps back: only that Mister Cleaner can't is known.
            assert!(!said.contains("installer"), "{said}");
            assert!(said.contains("Mister Cleaner can't put it back"), "{said}");
            assert!(said.contains("Windows may have kept its files"), "{said}");
            assert!(!said.contains("for good"), "{said}");
        }
        let seen = comes_back(Back::Nowhere, Some(LeftStore::Seen), Some(true));
        assert!(seen.contains("wasn't in the Microsoft Store any more when we last looked"));
        let told = comes_back(Back::Nowhere, Some(LeftStore::Told), Some(true));
        assert!(told.contains("Microsoft says"));
    }

    /// The Store is named only for an app it may still have.
    #[test]
    fn an_app_that_left_the_store_isnt_looked_for_there() {
        let store = "The Microsoft Store may still have it";
        assert!(not_back("Paint", None, &NotBack::Failed).contains(store));
        for left in [LeftStore::Told, LeftStore::Seen] {
            let said = not_back("Paint 3D", Some(left), &NotBack::Failed);
            assert!(said.starts_with("Paint 3D couldn't be put back"), "{said}");
            assert!(!said.contains(store), "{said}");
            assert!(said.contains("no other way"), "{said}");
        }
    }

    /// That an app didn't come from the Store is said only when Windows said so.
    #[test]
    fn where_an_app_came_from_is_said_only_as_windows_said_it() {
        let didnt = "didn't come from the Microsoft Store";
        let elsewhere = comes_back(Back::Nowhere, None, Some(false));
        assert!(elsewhere.contains(didnt), "{elsewhere}");
        let unread = comes_back(Back::Nowhere, None, None);
        assert!(!unread.contains(didnt), "{unread}");
        assert!(
            unread.contains("Windows couldn't say where it came from"),
            "{unread}"
        );
        // The journal doesn't keep where it came from.
        let gone = came_back(Back::Nowhere, None);
        assert!(!gone.contains(didnt), "{gone}");
        assert!(gone.contains("can't put it back") && !gone.contains("installer"));
        for n in [1, 2] {
            assert!(not_ticked(n).contains("known to be from the Microsoft Store"));
        }
    }

    #[test]
    fn the_ticked_line_says_what_isnt_known_and_isnt_seen() {
        assert_eq!(ticked(2, 3 << 20, true, 0), "Ticked: 2 apps, 3.0 MB.");
        assert_eq!(
            ticked(3, 3 << 20, false, 1),
            "Ticked: 3 apps, at least 3.0 MB. The search hides 1 of them."
        );
        assert_eq!(
            ticked(1, 0, false, 1),
            "Ticked: 1 app. The search hides them."
        );
    }
}
