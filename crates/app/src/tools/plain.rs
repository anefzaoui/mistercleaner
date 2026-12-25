//! Text a program wrote (a name in the registry, a company in a file), made fit for one line of a
//! list: whatever is in it, it can't break the line, hide a part of itself or turn the text around.

/// The most characters of one text a list keeps: more than any window shows.
pub const MOST: usize = 1000;

/// `s` on one line: tabs, line breaks and other control characters are spaces, characters that
/// can't be seen or that change the direction of the text around them are left out, the ends are
/// trimmed, and past [`MOST`] characters it ends in "…".
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut n = 0;
    let mut space = false;
    for c in s.trim().chars() {
        if unseen(c) {
            continue;
        }
        let c = if c.is_control() || c.is_whitespace() {
            ' '
        } else {
            c
        };
        // A broken line's many blanks read as one.
        if c == ' ' && space {
            continue;
        }
        space = c == ' ';
        if n == MOST {
            out.push('…');
            break;
        }
        out.push(c);
        n += 1;
    }
    out.trim_end().to_string()
}

/// Whether every character of `s` can be seen as what it is: then a box that shows it hides nothing
/// of it. The only blank is the ordinary one, and no more than three of them in a row.
pub fn shows(s: &str) -> bool {
    let odd = |c: char| c != ' ' && (c.is_control() || c.is_whitespace() || unseen(c));
    !s.chars().any(odd) && !s.contains("    ")
}

/// Characters with no shape of their own: zero-width ones, the marks that change the text's
/// direction, the byte-order mark, the tags and the variation selectors; and letters that are drawn
/// as a blank (Hangul's fillers, the empty Braille pattern).
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{34F}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{2800}'
        | '\u{3164}' | '\u{FFA0}' | '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}'
        | '\u{E0000}'..='\u{E0FFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_text_is_one_readable_line() {
        assert_eq!(plain("  Example Sync "), "Example Sync");
        assert_eq!(plain("a\r\n\tb\0c"), "a b c");
        assert_eq!(plain("evil\u{202E}exe.txt\u{200B}"), "evilexe.txt");
        assert_eq!(plain("Éditeur مثال 例"), "Éditeur مثال 例");
        assert_eq!(plain("\u{1}\u{2}"), "");
    }

    /// Blanks that aren't the ordinary one, letters that look like one, and what turns the text.
    #[test]
    fn only_what_is_seen_as_it_is_shows() {
        assert!(shows(r#""C:\Program Files\例 é مثال\un.exe" /a   b"#));
        for odd in [
            '\u{A0}', '\u{2003}', '\u{202F}', '\u{3000}', '\u{2028}', '\t', '\n', '\u{7f}',
            '\u{85}', '\u{115F}', '\u{1160}', '\u{2800}', '\u{3164}', '\u{FFA0}', '\u{34F}',
            '\u{200B}', '\u{200E}', '\u{200F}', '\u{61C}', '\u{202A}', '\u{202B}', '\u{202D}',
            '\u{202E}', '\u{2066}', '\u{2067}', '\u{2069}',
        ] {
            assert!(!shows(&format!("a{odd}b")), "{odd:?}");
        }
        assert!(!shows("a    b"));
        assert_eq!(plain("a\u{3164}\u{2800}b"), "ab");
    }

    #[test]
    fn a_very_long_text_is_cut() {
        let s = plain(&"x".repeat(70_000));
        assert_eq!(s.chars().count(), MOST + 1);
        assert!(s.ends_with('…'));
        assert_eq!(plain(&"x".repeat(MOST)).chars().count(), MOST);
    }

    /// What was made plain stays as it is.
    #[test]
    fn twice_is_once() {
        for s in ["a  b", "\u{FEFF}x\n", "a \u{200B} b", &"é ".repeat(3000)] {
            let once = plain(s);
            assert_eq!(
                plain(&once).trim_end_matches('…'),
                once.trim_end_matches('…')
            );
        }
    }
}
