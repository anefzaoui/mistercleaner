//! The groups as text, for "Save to text file".

use crate::choice::Choice;
use crate::search::Group;

/// A text made fit for one line and one column: a name may hold anything but `\` and NUL on a
/// damaged disk, and marks that turn the reading direction around.
pub fn plain(s: &str) -> String {
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    s.chars()
        .map(|c| if odd(c) { '\u{fffd}' } else { c })
        .collect()
}

/// The list: a line of titles, then each group under a line of its own, columns apart by tabs.
/// `date` writes a time, `size` a number of bytes.
pub fn text(
    groups: &[Group],
    choice: &Choice,
    heading: &dyn Fn(&Group) -> String,
    size: &dyn Fn(u64) -> String,
    date: &dyn Fn(u64) -> String,
) -> String {
    let mut out = String::from("Ticked\tName\tFolder\tSize\tBytes\tDate changed\r\n");
    for (g, group) in groups.iter().enumerate() {
        out += "\r\n";
        out += &plain(&heading(group));
        out += "\r\n";
        for (f, twin) in group.files().iter().enumerate() {
            let name = twin.path.file_name().unwrap_or_default().to_string_lossy();
            let cells = [
                if choice.is_ticked((g, f)) {
                    "Yes"
                } else {
                    "No"
                }
                .to_string(),
                plain(&name),
                plain(&crate::search::folder_of(&twin.path)),
                size(twin.facts.size),
                twin.facts.size.to_string(),
                date(twin.facts.modified),
            ];
            out += &cells.join("\t");
            out += "\r\n";
        }
    }
    out
}
