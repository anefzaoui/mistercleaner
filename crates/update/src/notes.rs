//! A release's notes as lines for the window: the headings, points and paragraphs of the changelog's
//! simple Markdown, without its marks and without links. They come from a server and nothing has
//! signed them, so they are only ever text.

/// The most of the notes that is read, in characters, and the most lines: a changelog of any length
/// is on the release's page.
const MOST: usize = 20_000;
const MOST_LINES: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// `### Added`.
    Heading(String),
    /// `- Something new.`
    Point(String),
    Text(String),
}

impl Line {
    pub fn text(&self) -> &str {
        match self {
            Line::Heading(s) | Line::Point(s) | Line::Text(s) => s,
        }
    }
}

/// `notes` as lines; the lines of one paragraph or point are joined.
pub fn lines(notes: &str) -> Vec<Line> {
    let cut: String = notes.chars().take(MOST).collect();
    let mut out: Vec<Line> = Vec::new();
    // Whether the next line goes on with the last one.
    let mut open = false;
    for raw in cut.lines() {
        let line = raw.trim();
        if line.is_empty() {
            open = false;
            continue;
        }
        let heading = line.trim_start_matches('#');
        let point = ["- ", "* ", "+ "].iter().find_map(|m| line.strip_prefix(m));
        let new = if heading.len() < line.len() && heading.starts_with(' ') {
            Line::Heading(plain(heading))
        } else if let Some(point) = point {
            Line::Point(plain(point))
        } else if let (true, Some(Line::Point(last) | Line::Text(last))) = (open, out.last_mut()) {
            let more = plain(line);
            if !more.is_empty() {
                last.push(' ');
                last.push_str(&more);
            }
            continue;
        } else {
            Line::Text(plain(line))
        };
        open = !matches!(new, Line::Heading(_));
        if !new.text().is_empty() {
            out.push(new);
        }
        if out.len() == MOST_LINES {
            break;
        }
    }
    out
}

/// `s` without Markdown's marks: `**bold**`, `` `code` `` and `[text](address)`, which leaves its
/// text; and without characters that aren't seen or turn the direction of the text around.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s.trim();
    while let Some(c) = rest.chars().next() {
        if c == '['
            && let Some((text, after)) = link(rest)
        {
            out.push_str(&plain(text));
            rest = after;
            continue;
        }
        rest = &rest[c.len_utf8()..];
        if c == '*' && rest.starts_with('*') {
            rest = &rest[1..];
            continue;
        }
        let hidden = c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
        if c == '\t' {
            out.push(' ');
        } else if c != '`' && !hidden {
            out.push(c);
        }
    }
    out.trim().to_owned()
}

/// A link's text, and what follows it, when `s` starts with a whole one.
fn link(s: &str) -> Option<(&str, &str)> {
    let (text, rest) = s.strip_prefix('[')?.split_once("](")?;
    if text.contains('[') {
        return None;
    }
    let (_, after) = rest.split_once(')')?;
    Some((text, after))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changelog_section_reads_as_lines() {
        let notes = "### Added\n\n- **Dark mode** follows Windows\n  and can be set ([#12](https://example.invalid/12)).\n- Run `mistercleaner.exe`.\n\nA paragraph\nover two lines.\n\nAnother.\n";
        assert_eq!(
            lines(notes),
            [
                Line::Heading("Added".into()),
                Line::Point("Dark mode follows Windows and can be set (#12).".into()),
                Line::Point("Run mistercleaner.exe.".into()),
                Line::Text("A paragraph over two lines.".into()),
                Line::Text("Another.".into()),
            ]
        );
    }

    #[test]
    fn any_text_gives_plain_lines_and_an_end() {
        assert_eq!(lines(""), []);
        assert_eq!(lines("#\n**\n``"), [Line::Text("#".into())]);
        assert_eq!(lines("[a] (b"), [Line::Text("[a] (b".into())]);
        assert_eq!(lines("[[a](b)"), [Line::Text("[a".into())]);
        let turned = "safe\u{202e}exe.\u{200b}txt\u{7}";
        assert_eq!(lines(turned), [Line::Text("safeexe.txt".into())]);
        let long = "- point\n".repeat(5_000);
        assert_eq!(lines(&long).len(), MOST_LINES);
        let one = "word ".repeat(50_000);
        assert!(lines(&one)[0].text().len() <= MOST);
    }
}
