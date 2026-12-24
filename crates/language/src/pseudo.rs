//! A made-up language for test copies: every English text about 40 % longer, with accents and in
//! brackets. A bracket that isn't there shows a cut text, plain English one that never went
//! through the files.

use craft_i18n::catalog;

/// Its code: English of the private region `XA`, as other programs name theirs.
pub const CODE: &str = "en-xa";

/// How much longer: 14 letters for 10.
const LONGER: (usize, usize) = (14, 10);

/// Its file, made from the English one.
pub fn catalog(english: &str) -> String {
    let mut out = String::new();
    let (rows, _) = catalog::parse(english, craft_i18n::plural_forms(CODE));
    for row in rows {
        let text = match row.context.as_str() {
            "@id" => "[Lóñgér téxts]".to_owned(),
            "@plural" => {
                let forms = row.source.split('|').map(longer);
                forms.collect::<Vec<_>>().join("|")
            }
            _ => longer(&row.source),
        };
        let columns = [&row.context, &row.source, &text].map(|c| catalog::escape(c));
        out.push_str(&columns.join("\t"));
        out.push('\n');
    }
    out
}

/// `text` in the made-up language; its `{name}` places stay as they are.
fn longer(text: &str) -> String {
    // craft-i18n wants the "…" of an unfinished text to stay its last letter.
    let (body, end) = match text.strip_suffix('…') {
        Some(body) => (body, "…"),
        None => (text, ""),
    };
    let mut out = String::from("[");
    let mut inside = false;
    let mut letters = 0;
    for c in body.chars() {
        inside |= c == '{';
        out.push(if inside { c } else { accented(c) });
        letters += usize::from(!inside);
        inside &= c != '}';
    }
    let more = (letters * LONGER.0).div_ceil(LONGER.1) - letters;
    // Words of five letters, so that a text that wraps still can.
    let filler = " éxtrá".chars().cycle();
    out.extend(filler.take(more));
    out.push(']');
    out.push_str(end);
    out
}

fn accented(c: char) -> char {
    match c {
        'a' => 'á',
        'c' => 'ç',
        'e' => 'é',
        'i' => 'í',
        'n' => 'ñ',
        'o' => 'ó',
        'u' => 'ú',
        'y' => 'ý',
        'A' => 'Á',
        'C' => 'Ç',
        'E' => 'É',
        'I' => 'Í',
        'N' => 'Ñ',
        'O' => 'Ó',
        'U' => 'Ú',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_40_percent_longer_and_keeps_its_places() {
        assert_eq!(longer("Check for updates"), "[Chéçk fór úpdátés éxtrá ]");
        assert_eq!(longer("Version {version}"), "[Vérsíóñ {version} éxt]");
        assert_eq!(longer("Reading…"), "[Réádíñg éx]…");
        for text in ["Theme", "Follow Windows", "Not saved: this choice is lost."] {
            let (long, was) = (longer(text).chars().count(), text.chars().count());
            assert!(long * 10 >= was * 14 && long <= was * 14 / 10 + 3, "{text}");
        }
    }
}
