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

/// Characters with no shape of their own: zero-width ones, the marks that change the text's
/// direction, the byte-order mark, the tags and the variation selectors.
fn unseen(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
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
