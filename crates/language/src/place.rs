//! The order of right-to-left text where Windows' classic text drawing (GDI) puts it on the
//! screen.
//!
//! Adapted from Mister Download Manager's `os_text` (ATTRIBUTION.md).

use std::borrow::Cow;

use craft_i18n::{Direction, base_direction};

const LRI: char = '\u{2066}';
const RLI: char = '\u{2067}';
const FSI: char = '\u{2068}';
const PDI: char = '\u{2069}';
const LRE: char = '\u{202A}';
const RLE: char = '\u{202B}';
const PDF: char = '\u{202C}';
const LRM: char = '\u{200E}';
const RLM: char = '\u{200F}';

/// `text` for GDI, which draws a line from left to right unless told otherwise, and which on
/// Windows 7 shows Unicode 6.3's isolates (what keeps a value's own direction in [`crate::fill`])
/// as boxes:
///
/// - text without a right-to-left letter loses its isolates: there is no order to keep;
/// - else each isolate becomes the older embedding, with a mark on both sides so that a number or
///   a bracket beside it stays where it is, and in a right-to-left language the whole line is
///   embedded from right to left, so that its full stop is on the left.
///
/// Every other text comes back as it is, not copied.
pub fn for_classic(text: &str) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    classic(text, crate::rtl())
}

fn is_isolate(c: char) -> bool {
    matches!(c, LRI | RLI | FSI | PDI)
}

/// Whether one letter reads from right to left; digits, spaces and punctuation have no direction.
fn strong(c: char) -> Option<bool> {
    // Nothing below the Hebrew block reads from right to left.
    if c < '\u{0590}' {
        return c.is_alphabetic().then_some(false);
    }
    base_direction(c.encode_utf8(&mut [0; 4])).map(|d| d == Direction::Rtl)
}

fn classic(text: &str, rtl: bool) -> Cow<'_, str> {
    let has_rtl = text.chars().any(|c| strong(c) == Some(true));
    let isolates = text.chars().any(is_isolate);
    if !has_rtl {
        return match isolates {
            true => Cow::Owned(text.chars().filter(|c| !is_isolate(*c)).collect()),
            false => Cow::Borrowed(text),
        };
    }
    if !isolates && !rtl {
        return Cow::Borrowed(text);
    }
    let mark = |rtl: bool| if rtl { RLM } else { LRM };
    let embed = |rtl: bool| if rtl { RLE } else { LRE };
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 12);
    if rtl {
        out.push(RLE);
    }
    // The direction of each isolate that is open, the line's first.
    let mut open = vec![rtl];
    for (i, &c) in chars.iter().enumerate() {
        let here = *open.last().unwrap_or(&rtl);
        match c {
            LRI | RLI | FSI => {
                let inner = match c {
                    LRI => false,
                    RLI => true,
                    _ => first_strong(&chars[i + 1..]).unwrap_or(here),
                };
                out.extend([mark(here), embed(inner)]);
                open.push(inner);
            }
            PDI if open.len() > 1 => {
                open.pop();
                out.extend([PDF, mark(*open.last().unwrap_or(&rtl))]);
            }
            // It closes nothing.
            PDI => {}
            _ => out.push(c),
        }
    }
    while open.len() > 1 {
        open.pop();
        out.extend([PDF, mark(*open.last().unwrap_or(&rtl))]);
    }
    if rtl {
        out.push(PDF);
    }
    Cow::Owned(out)
}

/// The direction of a first-strong isolate, whose text starts `rest`: its first letter's, not
/// counting what is in an isolate inside it.
fn first_strong(rest: &[char]) -> Option<bool> {
    let mut depth = 0usize;
    for &c in rest {
        match c {
            LRI | RLI | FSI => depth += 1,
            PDI if depth == 0 => return None,
            PDI => depth -= 1,
            _ if depth == 0 => {
                if let Some(rtl) = strong(c) {
                    return Some(rtl);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_without_a_right_to_left_letter_has_no_marks() {
        for s in ["Options", "Réglages", "", "设置"] {
            for rtl in [false, true] {
                assert!(matches!(classic(s, rtl), Cow::Borrowed(b) if b == s), "{s}");
            }
        }
        let with_value = format!("Version {FSI}1.2{PDI}");
        assert_eq!(classic(&with_value, true), "Version 1.2");
    }

    #[test]
    fn a_right_to_left_line_is_embedded_and_has_no_isolate() {
        let s = "الإعدادات.";
        assert_eq!(classic(s, true), format!("{RLE}{s}{PDF}"));
        // An Arabic name in an English window stays as Windows orders it.
        assert!(matches!(classic(s, false), Cow::Borrowed(_)));
        let with_value = format!("الإصدار {FSI}v1.2 (x){PDI} متاح");
        assert_eq!(
            classic(&with_value, true),
            format!("{RLE}الإصدار {RLM}{LRE}v1.2 (x){PDF}{RLM} متاح{PDF}")
        );
    }

    #[test]
    fn odd_isolates_are_closed_and_gone() {
        // One left open, one that closes nothing, one inside another.
        for odd in [
            format!("ا{FSI}x"),
            format!("ا{PDI}x"),
            format!("{FSI}{LRI}1{PDI}ا{PDI}"),
        ] {
            for rtl in [true, false] {
                let got = classic(&odd, rtl);
                assert!(!got.chars().any(is_isolate), "{odd:?}");
                let count = |cs: &[char]| got.chars().filter(|c| cs.contains(c)).count();
                assert_eq!(count(&[LRE, RLE]), count(&[PDF]), "{odd:?}");
            }
        }
    }
}
