//! Fonts and help files that are registered and gone. Both are values that name one file.

use mcl_changes::RegValue;

use crate::Doubt;
use crate::proof::{Judge, Named};
use crate::rules::Found;
use crate::text::{low, text, within};

const FONTS: [&str; 6] = ["ttf", "ttc", "otf", "otc", "fon", "fnt"];
const HELP: [&str; 5] = ["chm", "chi", "hlp", "cnt", "col"];

/// Where Windows puts the fonts that an account adds for itself (Windows 10 1809 and later).
const OWN_FONTS: &str = r"%LocalAppData%\Microsoft\Windows\Fonts";

/// Why an entry isn't listed at all by these two checks: a short name, a place of
/// Windows' or Microsoft's own, another drive.
fn is_left_out(doubt: Option<Doubt>) -> bool {
    matches!(
        doubt,
        Some(Doubt::OddPath | Doubt::Windows | Doubt::OtherDrive)
    )
}

fn has_ending(name: &str, endings: &[&str]) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, end)| endings.iter().any(|e| end.eq_ignore_ascii_case(e)))
}

/// A font by its whole path. One with a bare name is in Windows' own folder, and Windows' optional
/// features bring and take such fonts: these aren't judged.
pub(crate) fn font(value: &RegValue, judge: &Judge) -> Option<Found> {
    let path = text(value)?;
    if path.contains(['"', ';', '|']) || !has_ending(&path, &FONTS) {
        return None;
    }
    let doubt = judge.decide(&[Named::data(value)], None, &[]).ok()?;
    // The account's own fonts are in a folder that looks like Windows' own: listed, not ticked.
    let own = || {
        let folder = judge.pc.expand(OWN_FONTS);
        !judge.everyones
            && !folder.contains('%')
            && within(&low(&judge.pc.expand(&path)), &low(&folder))
    };
    if is_left_out(doubt) && !(doubt == Some(Doubt::Windows) && own()) {
        return None;
    }
    Some((path, doubt))
}

/// A help file: the value's name is the file, its data the folder.
pub(crate) fn help(name: &str, value: &RegValue, judge: &Judge) -> Option<Found> {
    let folder = text(value)?;
    if name.contains(['\\', '/', ':', '%', '"', ';'])
        || folder.contains(['"', ';'])
        || !has_ending(name, &HELP)
    {
        return None;
    }
    let file = format!(r"{}\{name}", folder.trim_end_matches(['\\', '/']));
    // Some programs write the file's whole path instead of its folder.
    let whole = has_ending(&folder, &HELP);
    if !judge.missing(&file) || (whole && !judge.missing(&folder)) {
        return None;
    }
    // With its folder still there the program may be too, and look for its help elsewhere.
    let named = [Named::path(&file), Named::data(value)];
    let doubt = judge.decide(&named, Some(Doubt::InUse), &[]).ok()?;
    (!is_left_out(doubt)).then_some((if whole { folder } else { file }, doubt))
}

#[cfg(test)]
mod tests;
