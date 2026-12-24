use super::finish::Why;
use super::*;
use mcl_update::exchange::Settled;

/// As this build is: switched off, and without a key. Neither the job, the helper nor the start's
/// repair gets past it.
#[test]
fn a_build_that_may_not_install_starts_nothing() {
    if may_install().is_ok() {
        return;
    }
    let ctx = egui::Context::default();
    let release = crate::bottom_bar::example();
    let Step::Failed(said) = start(&release, &ctx) else {
        panic!("a download was started");
    };
    assert_eq!(Err(said.what.as_str()), may_install());
    assert!(finish::hand_over(Ready::Files).is_err());
    let args = ["/update-undone=full".to_owned()];
    assert_eq!(at_start(true, &args), (None, false));
}

/// The app closes only once the setup is at work. One that ended before (its question for administrator
/// rights was refused) leaves the app open, and the window says so.
#[test]
fn the_app_stays_open_until_the_setup_is_at_work() {
    let updater = |ended: bool, works: fn() -> bool| {
        let mut updater = Updater::default();
        updater.show_as(crate::bottom_bar::example(), None);
        let setup = finish::Setup::standing(ended, works);
        updater.open.as_mut().unwrap().step = Step::Starting(setup);
        updater
    };
    let step = |updater: &Updater| match &updater.open.as_ref().unwrap().step {
        Step::Starting(_) => "starting".to_owned(),
        Step::Closing => "closing".to_owned(),
        Step::Failed(said) => said.what.clone(),
        _ => "another".to_owned(),
    };
    let mut waits = updater(false, || false);
    assert!(!waits.poll());
    waits.cancel();
    assert_eq!(step(&waits), "starting", "it can't be taken back");
    for ended in [false, true] {
        let mut works = updater(ended, || true);
        assert!(works.poll());
        assert_eq!(step(&works), "closing");
        assert!(!works.poll(), "once");
    }
    let mut refused = updater(true, || false);
    assert!(!refused.poll());
    assert!(step(&refused).contains("administrator rights"));
}

/// What an update may replace is what the app knows as a copy's own files.
#[test]
fn an_update_replaces_only_what_a_copy_has() {
    let copies = crate::own_places::COPIES;
    let mut known = vec![copies.marker];
    known.extend(copies.others.iter().filter(|name| **name != "data"));
    known.sort_unstable();
    let mut ours = mcl_update::exchange::OURS;
    ours.sort_unstable();
    assert_eq!(known, ours);
}

#[test]
fn both_the_switch_and_the_key_are_needed() {
    assert_eq!(may(false, false), Err(SWITCHED_OFF));
    assert_eq!(may(false, true), Err(SWITCHED_OFF));
    assert_eq!(may(true, false), Err(NO_KEY));
    assert_eq!(may(true, true), Ok(()));
}

#[test]
fn a_copy_that_cant_be_updated_says_why() {
    let can = ThisCopy {
        may: Ok(()),
        install: Install::PortableZip,
        named: true,
        only: true,
        file: true,
    };
    assert_eq!(can.cannot(), None);
    let cant = [
        ThisCopy {
            install: Install::Source,
            ..can
        },
        ThisCopy {
            may: Err(NO_KEY),
            ..can
        },
        ThisCopy {
            named: false,
            ..can
        },
        ThisCopy { only: false, ..can },
        ThisCopy { file: false, ..can },
    ];
    let whys: std::collections::HashSet<_> = cant.iter().map(|c| c.cannot().unwrap()).collect();
    assert_eq!(whys.len(), cant.len(), "each its own");
}

#[test]
fn the_start_says_how_an_update_ended() {
    let says = |settled, told| said_at_start(settled, told);
    assert_eq!(says(Settled::Nothing, None), (None, false));
    let (text, confirm) = says(Settled::Confirm, None);
    assert!(confirm && text.unwrap().contains("is updated to version"));
    for (settled, told, words) in [
        (Settled::Nothing, Some(Why::Full), "disk was full"),
        (Settled::Nothing, Some(Why::DidNotStart), "didn't start"),
        (Settled::Undone, None, "cut short"),
        (Settled::NeverBegan, None, "wasn't put in place"),
        (Settled::Later, None, "still in use"),
    ] {
        let (text, confirm) = says(settled, told);
        assert!(!confirm);
        assert!(text.unwrap().contains(words), "{settled:?} {told:?}");
    }
}
