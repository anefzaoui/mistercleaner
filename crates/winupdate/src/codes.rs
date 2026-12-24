//! Windows Update's result codes in plain words. The names and numbers are Microsoft's
//! (`wuerror.h`, `winerror.h`, and the documented "Windows Update error reference"); the sentences
//! are ours. A code that isn't here is shown as it is: a guess would send a person the wrong way.

/// What a code comes down to, for what the page offers next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// No way to the update service from here.
    Offline,
    /// The Windows Update service is turned off.
    ServiceOff,
    /// A policy doesn't allow it.
    Policy,
    /// Needs administrator rights.
    Rights,
    /// Windows has to restart first.
    Restart,
    /// Another search or installation is going on.
    Busy,
    /// Stopped, by a person or by Windows.
    Stopped,
    /// No room on the disk.
    Room,
    /// The update service itself has a problem; later may do.
    Server,
    Other,
}

/// `code` as Windows writes it: "0x80240022".
pub fn hex(code: i32) -> String {
    format!("0x{:08X}", code as u32)
}

/// What is known of `code`: its cause and a sentence.
pub fn known(code: i32) -> Option<(Cause, &'static str)> {
    use Cause::*;
    Some(match code as u32 {
        // The way to the service.
        0x8024_402C | 0x8007_2EE7 => (
            Offline,
            "The update service's address wasn't found. The PC may be offline, or a proxy or DNS \
             setting is wrong.",
        ),
        0x8007_2EFD | 0x8007_2EFE | 0x8007_2EFF | 0x8024_001F | 0x8024_0438 => (
            Offline,
            "There is no connection to the update service. The PC may be offline, or a firewall is \
             in the way.",
        ),
        0x8007_2EE2 | 0x8024_401C | 0x8024_4023 | 0x8024_0021 => {
            (Offline, "The update service didn't answer in time.")
        }
        0x8007_2F8F => (
            Offline,
            "The secure connection failed. Look at the PC's date and time; an old Windows may also \
             lack what the service asks for today.",
        ),
        0x8024_401B => (Offline, "The proxy asks for a name and a password."),
        0x8024_0030 => (Offline, "The proxy setting isn't valid."),
        0x8024_4017 | 0x8024_4018 => (Offline, "The update service, or a proxy, refused the PC."),
        0x8024_4019 => (
            Server,
            "The update service doesn't have what was asked for.",
        ),
        0x8024_401F | 0x8024_4021 | 0x8024_4022 | 0x8024_402D | 0x8024_402E => (
            Server,
            "The update service has a problem or too much to do. Try again later.",
        ),
        0x8024_4010 => (
            Server,
            "The list of updates took too many questions. Searching again usually goes on from there.",
        ),
        0x8024_0439 | 0x8024_043A => (Server, "The update service's answer wasn't understood."),
        0x8024_043F | 0x8024_500B => (
            Server,
            "The update service's address book couldn't be read.",
        ),
        // What is turned off or not allowed.
        0x8007_0422 => (
            ServiceOff,
            "The Windows Update service is turned off on this PC.",
        ),
        0x8024_001E => (ServiceOff, "The Windows Update service was stopped."),
        0x8024_0001 => (Other, "Windows Update couldn't do its work."),
        0x8024_002E | 0x8024_500C | 0x8024_500D => (
            Policy,
            "A policy doesn't let this PC ask Microsoft's update service.",
        ),
        0x8024_0025 => (
            Policy,
            "A policy doesn't let this account use Windows Update.",
        ),
        0x8024_002F => (Policy, "A policy stopped it."),
        0x8024_4011 => (
            Policy,
            "A policy asks for an update server, but names none.",
        ),
        0x8024_0062 => (Policy, "The organisation hasn't approved this update."),
        0x8007_0005 | 0x8024_0044 => (Rights, "Windows asks for administrator rights for this."),
        // What goes on just now.
        0x8024_0009 | 0x8024_0016 | 0x8007_0652 | 0x8024_004A => (
            Busy,
            "Windows is installing something already, or waits for a restart. Try again after it.",
        ),
        0x8007_0BC2 | 0x0024_0005 | 0x8007_0BC9 => (Restart, "Windows has to restart to finish."),
        0x8024_000B | 0x8024_0054 | 0x8024_0055 | 0x8000_4004 => (Stopped, "It was stopped."),
        0x8024_004C => (Other, "The battery is too low."),
        0x8007_0070 => (Room, "There isn't enough room on Windows' drive."),
        // What the update itself says.
        0x8024_0022 => (Other, "None of the updates could be installed."),
        0x8024_0017 => (Other, "This update isn't for this PC, or no longer."),
        0x8024_0019 => (Other, "This update has to be installed alone."),
        0x8024_0023 => (Other, "Its licence terms weren't accepted."),
        0x8024_0033 => (Other, "Its licence terms couldn't be read."),
        0x8024_0020 => (Other, "It needs somebody signed in at this PC."),
        0x8024_0024 | 0x0024_0007 => (Other, "Windows has no such update installed."),
        0x8024_0028 => (Other, "Windows doesn't let this update be removed."),
        0x8024_0034 => (Other, "The update couldn't be downloaded."),
        0x8024_8016 => (Other, "Windows doesn't let this update be hidden."),
        0x0024_0006 => (Other, "It was installed already."),
        0x800F_0922 => (
            Other,
            "Windows couldn't finish the update and put things back. Often its small system \
             partition is full.",
        ),
        0x800F_081F | 0x800F_0906 => (
            Other,
            "Windows lacks files this update builds on. Repairing Windows' files may help.",
        ),
        0x8007_3712 | 0x8007_3701 | 0x800F_0831 => (
            Other,
            "Windows' store of its own parts is damaged. Repairing Windows' files may help.",
        ),
        0x800F_0988 => (
            Other,
            "Windows couldn't fit the update to the parts it has. Repairing Windows' files may help.",
        ),
        0x800F_0825 => (
            Other,
            "Windows doesn't let this update be removed: it is permanent.",
        ),
        0x8009_2004 | 0x8024_0061 => (
            Other,
            "The update's signature isn't known to this Windows. Windows 7 needs its SHA-2 updates \
             first.",
        ),
        0x8009_6004 | 0x800B_0109 | 0x800B_0100 => {
            (Other, "The update's signature couldn't be checked.")
        }
        0x8024_2014 => (Restart, "It is installed, and waits for a restart."),
        0x8024_2006 | 0x8024_200D => (Other, "What was downloaded isn't whole. Try again."),
        0x8024_8007 => (Other, "Windows Update's own list lacks something it needs."),
        0x8024_8015 => (
            Server,
            "This Windows' entry for the update service has run out. Microsoft may no longer serve it.",
        ),
        0x8024_0032 => (Other, "Windows Update didn't understand the question."),
        0x8007_0103 => (Other, "Windows keeps no earlier driver for this device."),
        0x8004_0154 => (Other, "This Windows has no Windows Update Agent."),
        0x8007_000E => (Other, "There wasn't enough memory."),
        0x8024_0FFF => (
            Other,
            "Windows Update stopped for a reason it doesn't give.",
        ),
        _ => return None,
    })
}

pub fn cause(code: i32) -> Cause {
    known(code).map_or(Cause::Other, |k| k.0)
}

/// `code` in words, the number after them, to look it up by.
pub fn words(code: i32) -> String {
    match known(code) {
        Some((_, s)) => format!("{s} ({})", hex(code)),
        None => format!("Windows gives the code {}.", hex(code)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_said_in_words_with_its_number() {
        assert_eq!(
            words(0x8024_0023_u32 as i32),
            "Its licence terms weren't accepted. (0x80240023)"
        );
        assert_eq!(
            words(0x8765_4321_u32 as i32),
            "Windows gives the code 0x87654321."
        );
    }

    #[test]
    fn the_page_tells_offline_from_a_service_that_is_off() {
        for (code, want) in [
            (0x8024_402C_u32, Cause::Offline),
            (0x8007_2EE2, Cause::Offline),
            (0x8007_0422, Cause::ServiceOff),
            (0x8024_002E, Cause::Policy),
            (0x8007_0005, Cause::Rights),
            (0x8024_4022, Cause::Server),
            (0x1234_5678, Cause::Other),
        ] {
            assert_eq!(cause(code as i32), want, "{code:#X}");
        }
    }
}
