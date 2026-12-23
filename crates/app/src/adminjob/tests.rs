use super::*;

fn number(n: u8) -> Number {
    Number([n; 16])
}

fn entry(n: u8) -> Fingerprint {
    Fingerprint([n; 32])
}

fn read_line(words: &[&str]) -> Result<Asked, Refused> {
    read(words.iter().map(OsString::from))
}

/// Every job comes back from its words as it was asked.
#[test]
fn a_job_is_read_as_it_was_written() {
    let entries: Vec<Fingerprint> = (0..MOST_ENTRIES as u8).map(entry).collect();
    for job in [
        Job::Startup {
            on: true,
            entries: entries.clone(),
        },
        Job::Startup {
            on: false,
            entries: vec![entry(7)],
        },
        Job::StartupUndo { of: number(3) },
        Job::Look { entries },
    ] {
        let asked = Asked {
            number: number(0xa1),
            job,
        };
        let words = asked.words();
        // A line Windows' prompt passes on whole, the program's path beside it.
        let length: usize = words.iter().map(|w| w.len() + 1).sum();
        assert!(length < 1_750, "{length}");
        assert_eq!(read(words.into_iter().map(OsString::from)), Ok(asked));
    }
}

/// Words that aren't exactly a job are refused whole.
#[test]
fn anything_but_a_job_is_refused() {
    let n = "a1".repeat(16);
    let (one, two) = ("01".repeat(32), "02".repeat(32));
    let upper = "AB".repeat(32);
    let cases: &[(&[&str], Refused)] = &[
        (&[], Refused::Job),
        (&[""], Refused::Job),
        (&["startup"], Refused::Job),
        (&["STARTUP-OFF", &n, "1", &one], Refused::Job),
        (&["startup-off "], Refused::Job),
        (&["--section", "custom"], Refused::Job),
        (&["startup-off"], Refused::Number),
        (&["startup-off", "a1", "1", &one], Refused::Number),
        (&["startup-off", &one, "1", &one], Refused::Number),
        (&["startup-off", &n], Refused::Count),
        (&["startup-off", &n, "0"], Refused::Count),
        (&["startup-off", &n, "+1", &one], Refused::Count),
        (&["startup-off", &n, "01", &one], Refused::Count),
        (&["startup-off", &n, "26"], Refused::Count),
        (&["startup-off", &n, "99999999999999999999"], Refused::Count),
        // A line cut on its way.
        (&["startup-off", &n, "2", &one], Refused::Count),
        (&["startup-off", &n, "1", &one[..63]], Refused::Entry),
        (&["startup-off", &n, "1", &upper], Refused::Entry),
        (&["startup-off", &n, "1", r"HKLM\Software"], Refused::Entry),
        (&["startup-off", &n, "2", &one, &one], Refused::Twice),
        (&["startup-off", &n, "1", &one, &two], Refused::More),
        (&["startup-undo", &n], Refused::Number),
        (&["startup-undo", &n, "1"], Refused::Number),
        // Itself.
        (&["startup-undo", &n, &n], Refused::Number),
        (&["startup-undo", &n, &one[..32], &n], Refused::More),
    ];
    for (words, why) in cases {
        assert_eq!(read_line(words), Err(*why), "{words:?}");
    }
}

/// Text that isn't valid Unicode is refused like any other wrong word, wherever it is.
#[cfg(windows)]
#[test]
fn broken_text_is_refused() {
    use std::os::windows::ffi::OsStringExt;
    let asked = Asked {
        number: number(0xa1),
        job: Job::Startup {
            on: false,
            entries: vec![entry(1)],
        },
    };
    let whys = [
        Refused::Job,
        Refused::Number,
        Refused::Count,
        Refused::Entry,
    ];
    for (at, why) in whys.into_iter().enumerate() {
        let mut line: Vec<OsString> = asked.words().iter().map(OsString::from).collect();
        assert_eq!(line.len(), whys.len());
        line[at] = OsString::from_wide(&[0xd800]);
        assert_eq!(read(line), Err(why), "word {at}");
    }
}

/// Each part of an entry changes its fingerprint, and no part runs into the next.
#[test]
fn every_part_of_an_entry_is_in_its_fingerprint() {
    let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let name = wide("Sound");
    let value = |kind, data| Starts::Value { kind, data };
    let on: &[u8] = &[2, 0, 0, 0];
    let all = [
        fingerprint(Place::Run, &name, value(1, b"a.exe"), None),
        fingerprint(Place::Run32, &name, value(1, b"a.exe"), None),
        fingerprint(Place::Folder, &name, value(1, b"a.exe"), None),
        fingerprint(Place::Run, &wide("sound"), value(1, b"a.exe"), None),
        fingerprint(Place::Run, &wide("Sound\u{200b}"), value(1, b"a.exe"), None),
        fingerprint(Place::Run, &name, value(2, b"a.exe"), None),
        fingerprint(Place::Run, &name, value(1, b"b.exe"), None),
        fingerprint(Place::Run, &name, value(1, b"a.exe\0"), None),
        fingerprint(Place::Run, &name, Starts::File(b"a.exe"), None),
        fingerprint(Place::Run, &name, value(1, b"a.exe"), Some((3, on))),
        fingerprint(
            Place::Run,
            &name,
            value(1, b"a.exe"),
            Some((3, &[3, 0, 0, 0])),
        ),
        fingerprint(Place::Run, &name, value(1, b"a.exe"), Some((1, on))),
        fingerprint(Place::Run, &name, value(1, b"a.exe"), Some((3, &[]))),
        // A letter moved from what it starts into its name.
        fingerprint(Place::Run, &wide("Sounda"), value(1, b".exe"), None),
    ];
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate() {
            assert_eq!(i == j, a == b, "{i} and {j}");
        }
    }
    assert_eq!(
        all[0],
        fingerprint(Place::Run, &name, value(1, b"a.exe"), None)
    );
}

/// The codes are the helper's own, and none is one a process gets otherwise.
#[test]
fn the_codes_are_its_own() {
    for code in Code::ALL {
        assert_eq!(Code::of(code as u32), Some(code));
    }
    for other in [0, 1, 2, 101, 259, 1223, 0xc000_0135, 0xffff_ffff] {
        assert_eq!(Code::of(other), None, "{other}");
    }
}

/// The counting job is in no plain release: its words are no job there.
#[test]
fn a_plain_release_doesnt_count() {
    let entries = vec![fingerprint(Place::Run, &[65], Starts::File(b"a"), None)];
    let look = Asked {
        number: Number::of([7; 16]),
        job: Job::Look { entries },
    };
    let words = || look.words().into_iter().map(OsString::from);
    assert_eq!(read_as(words(), false), Err(Refused::Job));
    assert_eq!(read_as(words(), true), Ok(look.clone()));
}
