use super::*;
use crate::loopback::{NoDump, no_file};

const CAUSES: [Cause; 12] = [
    Cause::Link,
    Cause::LinkNotFollowed,
    Cause::Changed,
    Cause::NotAFolder,
    Cause::Owner,
    Cause::Rights,
    Cause::Busy,
    Cause::NotReached,
    Cause::NotChecked,
    Cause::NotMade,
    Cause::Path,
    Cause::Other,
];

/// What the report says when the crashes folder is refused for `cause`, Windows' own words in it.
fn said(cause: Cause) -> NoDump {
    let why = "C:\\x can't be used (Zugriff verweigert (os error 5)): not used";
    no_file(&refused(Refused::new(cause, why)))
}

/// Each reason has a sentence of its own (#216): in plain words, with what it means for the person,
/// and nothing of Windows' own words, which are in the details with their number.
#[test]
fn each_reason_has_its_own_sentence() {
    let mut seen = std::collections::BTreeSet::new();
    for cause in CAUSES {
        let NoDump { why, details } = said(cause);
        assert!(
            why.contains("the folder for crash reports"),
            "{cause:?}: {why}"
        );
        assert!(why.contains("no snapshot"), "{cause:?}: {why}");
        for theirs in ["Zugriff", "os error", "C:"] {
            assert!(!why.contains(theirs), "{cause:?}: {why}");
        }
        let details = details.unwrap_or_default();
        assert!(
            details.contains("Zugriff verweigert (os error 5)"),
            "{cause:?}: {details}"
        );
        assert!(seen.insert(why.clone()), "said twice: {why}");
    }
}

/// A folder that isn't there and can't be made: Windows' error comes from the making itself, not
/// from a check, and is kept for the details all the same.
#[test]
fn a_folder_that_cant_be_made_is_said_so() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("data");
    std::fs::write(&file, b"").unwrap();
    let e = made(&file.join("crashes")).unwrap_err();
    let NoDump { why, details } = no_file(&e);
    assert_eq!(why, said(Cause::NotMade).why);
    let details = details.unwrap();
    assert!(details.contains("crashes can't be made ("), "{details}");
    assert!(details.contains("(os error "), "{details}");
}

/// A link is told from the other reasons at the first look, by the path, too.
#[cfg(windows)]
#[test]
fn a_link_is_said_to_be_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (link, elsewhere) = (tmp.path().join("crashes"), tmp.path().join("elsewhere"));
    std::fs::create_dir(&elsewhere).unwrap();
    crate::report::tests::junction(&link, &elsewhere);
    let NoDump { why, details } = no_file(&made(&link).unwrap_err());
    assert_eq!(why, said(Cause::Link).why);
    assert!(details.unwrap().contains("is a link"));
}

/// Any other error, the file's own, stays as it was: its number, no details.
#[test]
fn an_error_of_the_file_itself_stays_a_number() {
    let e = io::Error::from_raw_os_error(112);
    let want = NoDump::from("no file for the dump: Windows error 112".to_owned());
    assert_eq!(no_file(&e), want);
}
