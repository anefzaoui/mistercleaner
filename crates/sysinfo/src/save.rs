//! A page, or one of its sections, as a plain text file: what a copy of it says (`copy.rs`), a
//! name to suggest for the file, and how many identifying details it has, so that the person who
//! saves it can be asked about them.

use crate::copy;
use crate::model::{Item, Page, Section};

/// What is saved, as the page had it at that moment. Both texts are made at once, so that the
/// answer about the identifying details can change while the values go on changing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// The name to suggest: "System Info - Summary.txt".
    pub name: String,
    /// Everything as the page shows it.
    pub plain: String,
    /// The same with each identifying detail as [`copy::HIDDEN`].
    pub hidden: String,
    /// How many identifying details it has.
    pub details: usize,
}

impl File {
    /// The whole page.
    pub fn page(page: &Page) -> File {
        File {
            name: name(&[&page.title]),
            plain: copy::page_text(page, false),
            hidden: copy::page_text(page, true),
            details: page.sections.iter().map(details).sum(),
        }
    }

    /// Section `s` of `page`.
    pub fn section(page: &Page, s: usize) -> File {
        File {
            name: name(&[&page.title, &page.sections[s].title]),
            plain: copy::section_text(page, s, false),
            hidden: copy::section_text(page, s, true),
            details: details(&page.sections[s]),
        }
    }

    /// The file's content: UTF-8 with its mark, and Windows' line ends, which Notepad needs on
    /// Windows 7 to show the letters and the lines right.
    pub fn bytes(&self, hide_private: bool) -> Vec<u8> {
        let text = if hide_private {
            &self.hidden
        } else {
            &self.plain
        };
        let mut out = vec![0xEF, 0xBB, 0xBF];
        for line in text.lines() {
            out.extend_from_slice(line.as_bytes());
            out.extend_from_slice(b"\r\n");
        }
        out
    }
}

/// How many identifying details of section `s` a copy without them hides. One without a fact
/// ("not found") is hidden like the others, so it counts too: the box says how many will read
/// [`copy::HIDDEN`].
fn details(s: &Section) -> usize {
    s.items
        .iter()
        .map(|item| match item {
            Item::Row(r) => usize::from(r.private),
            Item::Chips(c) => c.chips.iter().filter(|c| c.private).count(),
            Item::Table(t) => (0..t.rows.len())
                .flat_map(|r| (0..t.columns.len()).map(move |c| (r, c)))
                .filter(|&(r, c)| t.is_private(r, c))
                .count(),
        })
        .sum()
}

/// The longest part of a name, in characters.
const PART: usize = 60;

/// A file name of `parts` that Windows takes: a heading can be a device's name, with any
/// character in it. It starts with "System Info", so it is never one of the names Windows keeps
/// for itself (`CON`).
fn name(parts: &[&str]) -> String {
    let mut out = "System Info".to_string();
    for part in parts {
        let plain: String = part
            .chars()
            .map(|c| {
                if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let words: Vec<&str> = plain.split_whitespace().collect();
        let short: String = words.join(" ").chars().take(PART).collect();
        let short = short.trim_matches([' ', '.']);
        if !short.is_empty() {
            out.push_str(" - ");
            out.push_str(short);
        }
    }
    out + ".txt"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Chip, Chips, Column, Row, Table};

    fn page() -> Page {
        let table = Table::new(
            vec![Column::new("Slot"), Column::new("Serial number").private()],
            vec![
                vec!["DIMM 1".into(), "SER-1".into()],
                vec!["DIMM 2".into(), "SER-2".into()],
                vec!["DIMM 3".into(), "not found".into()],
            ],
        );
        let chips = Chips {
            label: "Names".into(),
            chips: vec![Chip::plain("shown"), Chip::plain("NAME-1").private()],
            ..Chips::default()
        };
        let mut second = Section::new("Slots: A/B").row(Row::new("Used", "2 of 4"));
        second.items.push(Item::Table(table));
        second.items.push(Item::Chips(chips));
        Page {
            id: "ram".into(),
            title: "RAM".into(),
            note: None,
            sections: vec![
                Section::new("System")
                    .row(Row::new("Speed", "3200 MT/s"))
                    .row(Row::new("Serial number", "SER-0").private())
                    .row(Row::missing("Asset tag", "the firmware doesn't say").private()),
                second,
            ],
        }
    }

    /// The file says what the copy says, with the details or without them, and each is counted
    /// once: as many as the hidden text hides.
    #[test]
    fn a_file_is_the_copy_with_its_details_counted() {
        let p = page();
        let all = File::page(&p);
        assert_eq!(all.plain, copy::page_text(&p, false));
        assert_eq!(all.hidden, copy::page_text(&p, true));
        assert_eq!(all.details, 6);
        assert_eq!(all.hidden.matches(copy::HIDDEN).count(), 6);
        for secret in ["SER-0", "SER-1", "SER-2", "NAME-1"] {
            assert!(all.plain.contains(secret), "{secret} is missing");
            assert!(!all.hidden.contains(secret), "{secret} isn't hidden");
        }
        let one = File::section(&p, 1);
        assert_eq!(one.plain, copy::section_text(&p, 1, false));
        assert!(!one.plain.contains("3200"), "{}", one.plain);
        assert_eq!(one.details, 4);
        assert_eq!(one.hidden.matches(copy::HIDDEN).count(), 4);
    }

    #[test]
    fn the_bytes_open_right_in_any_notepad() {
        let f = File {
            name: String::new(),
            plain: "Grüße\nLabel: SER-0".into(),
            hidden: "Grüße\nLabel: [hidden]".into(),
            details: 1,
        };
        let plain = "\u{FEFF}Grüße\r\nLabel: SER-0\r\n";
        assert_eq!(f.bytes(false), plain.as_bytes());
        let hidden = "\u{FEFF}Grüße\r\nLabel: [hidden]\r\n";
        assert_eq!(f.bytes(true), hidden.as_bytes());
    }

    #[test]
    fn a_name_is_one_windows_takes() {
        assert_eq!(File::page(&page()).name, "System Info - RAM.txt");
        assert_eq!(
            File::section(&page(), 1).name,
            "System Info - RAM - Slots A B.txt"
        );
        assert_eq!(name(&["..", "a\u{7}b..."]), "System Info - a b.txt");
        let long = name(&["é".repeat(500).as_str()]);
        assert_eq!(long.chars().count(), "System Info - .txt".len() + PART);
    }
}
