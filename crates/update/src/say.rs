//! Why an update stopped, in words for the person: what happened, and what they can do.

use std::io::ErrorKind;

use crate::Error;

/// What the window says of an error; the log has the error itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    pub what: String,
    pub todo: &'static str,
}

const AGAIN_LATER: &str = "Try again later.";
const PAGE: &str = "You can get the new version from the release page.";

/// `e`, said. Nothing of the program has changed when any of them is said: an update that can't go
/// on is taken back first.
pub fn said(e: &Error) -> Said {
    let say = |what: &str, todo| Said {
        what: what.to_owned(),
        todo,
    };
    match e {
        Error::NoKey => say(
            "This copy has no key to check an update with, so it doesn't download one.",
            PAGE,
        ),
        Error::NameTaken(file) => Said {
            what: format!(
                "The new version has a file named {file}, and one of yours beside Mister Cleaner has \
                 that name. It isn't replaced."
            ),
            todo: "Move your file somewhere else, then try again.",
        },
        Error::NotNewer(..) => say(
            "The version offered isn't newer than this one, so it isn't installed.",
            "Check for updates again.",
        ),
        Error::BadSignature => say(
            "The release isn't signed by Mister Cleaner's key, or its signature has expired. Nothing \
             of it is installed.",
            "Don't install it by hand either. Try again later, and tell us if it stays like this.",
        ),
        Error::BadChecksum => say(
            "The file that arrived isn't the one the release names: it was damaged or changed on the \
             way. It is deleted.",
            "Try again. If it happens again, try another network.",
        ),
        Error::RateLimited(_) => say(
            "GitHub gets too many requests from this network and doesn't answer for now.",
            "Try again in an hour, or from another network.",
        ),
        Error::Missing(_) => say(
            "The release lacks a file this update needs.",
            "It may still be on its way there: try again later.",
        ),
        Error::BadRelease(_) => say(
            "The release isn't as Mister Cleaner expects it, so nothing of it is installed.",
            PAGE,
        ),
        Error::TooLarge(_) => say(
            "The server sent more than an update can be, so the download was stopped.",
            AGAIN_LATER,
        ),
        Error::Http(e) => http(e),
        Error::Io(e) => disk(e, e.kind()),
    }
}

fn http(e: &reqwest::Error) -> Said {
    let (what, todo) = if let Some(status) = e.status() {
        return match status.as_u16() {
            407 => Said {
                what: "The proxy asks for a name and a password, which Mister Cleaner can't give."
                    .to_owned(),
                todo: PAGE,
            },
            404 | 410 => Said {
                what: "The release's file isn't there.".to_owned(),
                todo: "It may still be on its way there: try again later.",
            },
            code => Said {
                what: format!("The server answered with an error ({code})."),
                todo: AGAIN_LATER,
            },
        };
    } else if e.is_redirect() {
        (
            "The server sent the request on to a place it may not lead to.",
            AGAIN_LATER,
        )
    } else if e.is_connect() {
        (
            "There is no connection to the server.",
            "Check the network, and the proxy if Windows is set to use one. Then try again.",
        )
    } else {
        (
            "The connection was lost.",
            "Try again: it goes on where it stopped.",
        )
    };
    Said {
        what: what.to_owned(),
        todo,
    }
}

fn disk(e: &std::io::Error, kind: ErrorKind) -> Said {
    // Windows' "used by another process", which has no kind of its own.
    const SHARING_VIOLATION: i32 = 32;
    let in_use = cfg!(windows) && e.raw_os_error() == Some(SHARING_VIOLATION);
    let (what, todo) = match kind {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => (
            "The disk is full.",
            "Free some space on it, then try again.",
        ),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => (
            "Mister Cleaner may not write in a folder the update needs.",
            "Let your account write in Mister Cleaner's folder, or start it as administrator. Then try \
             again.",
        ),
        _ if in_use || kind == ErrorKind::ResourceBusy => (
            "Another program is using a file of Mister Cleaner's.",
            "Close other copies of it, or restart the PC. Then try again.",
        ),
        _ => {
            return Said {
                what: format!("A file couldn't be read or written: {e}"),
                todo: "Try again.",
            };
        }
    };
    Said {
        what: what.to_owned(),
        todo,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_has_words_of_its_own() {
        let io = |kind: ErrorKind| Error::Io(kind.into());
        let all = [
            Error::NoKey,
            Error::NotNewer("1.0.0".into(), "2.0.0".into()),
            Error::NameTaken("x".into()),
            Error::BadSignature,
            Error::BadChecksum,
            Error::Missing("x".into()),
            Error::BadRelease("x".into()),
            Error::TooLarge("x".into()),
            io(ErrorKind::StorageFull),
            io(ErrorKind::PermissionDenied),
            io(ErrorKind::ResourceBusy),
            io(ErrorKind::NotFound),
        ];
        let words: std::collections::HashSet<String> = all.iter().map(|e| said(e).what).collect();
        assert_eq!(words.len(), all.len(), "{words:?}");
        assert!(io(ErrorKind::StorageFull).disk_full());
        assert!(io(ErrorKind::QuotaExceeded).disk_full());
        assert!(!io(ErrorKind::PermissionDenied).disk_full());
    }

    #[cfg(windows)]
    #[test]
    fn a_file_in_use_is_told_by_windows_number() {
        let e = Error::Io(std::io::Error::from_raw_os_error(32));
        assert!(said(&e).what.contains("Another program"), "{e}");
        // ERROR_DISK_FULL.
        assert!(Error::Io(std::io::Error::from_raw_os_error(112)).disk_full());
    }
}
