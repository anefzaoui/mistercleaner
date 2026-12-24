//! The fonts of Windows that have a language's letters, by file name: none is shipped.

use craft_i18n::{Han, Script, han, scripts};

/// One script's font: the files in Windows' Fonts folder that have it, the first one there is used.
/// Newer Windows' first, then the ones Windows 7 has.
type Files = &'static [&'static str];

/// The fonts to put behind the interface font (Segoe UI) for a language: one list for each script
/// it is written in that Segoe UI lacks on some Windows, the main script first. Empty for a
/// language written with letters Segoe UI has on every Windows (Latin, Greek, Cyrillic).
pub fn fonts(code: &str) -> Vec<Files> {
    let mut all: Vec<Files> = Vec::new();
    for script in scripts(code) {
        if let Some(files) = files(*script, code)
            && !all.contains(&files)
        {
            all.push(files);
        }
    }
    all
}

fn files(script: Script, code: &str) -> Option<Files> {
    Some(match script {
        Script::Latn | Script::Grek | Script::Cyrl => return None,
        Script::Arab | Script::Hebr => &["tahoma.ttf"],
        Script::Armn | Script::Geor => &["sylfaen.ttf"],
        // The same character is drawn differently in Chinese, Japanese and Korean: the language
        // says which.
        Script::Hani => match han(code) {
            Some(Han::Traditional | Han::HongKong) => &["msjh.ttc", "msjh.ttf", "mingliu.ttc"],
            Some(Han::Japanese) => JAPANESE,
            Some(Han::Korean) => KOREAN,
            _ => &["msyh.ttc", "msyh.ttf", "simsun.ttc"],
        },
        Script::Hira | Script::Kana => JAPANESE,
        Script::Hang => KOREAN,
        Script::Deva => &["Nirmala.ttc", "Nirmala.ttf", "mangal.ttf"],
        Script::Beng => &["Nirmala.ttc", "Nirmala.ttf", "vrinda.ttf"],
        Script::Guru => &["Nirmala.ttc", "Nirmala.ttf", "raavi.ttf"],
        Script::Gujr => &["Nirmala.ttc", "Nirmala.ttf", "shruti.ttf"],
        Script::Orya => &["Nirmala.ttc", "Nirmala.ttf", "kalinga.ttf"],
        Script::Taml => &["Nirmala.ttc", "Nirmala.ttf", "latha.ttf"],
        Script::Telu => &["Nirmala.ttc", "Nirmala.ttf", "gautami.ttf"],
        Script::Knda => &["Nirmala.ttc", "Nirmala.ttf", "tunga.ttf"],
        Script::Mlym => &["Nirmala.ttc", "Nirmala.ttf", "kartika.ttf"],
        Script::Sinh => &["Nirmala.ttc", "Nirmala.ttf", "iskpota.ttf"],
        Script::Thai => &["LeelawUI.ttf", "leelawad.ttf", "tahoma.ttf"],
        Script::Laoo => &["LeelawUI.ttf", "DokChamp.ttf"],
        Script::Khmr => &["LeelawUI.ttf", "KhmerUI.ttf", "daunpenh.ttf"],
        Script::Mymr => &["mmrtext.ttf"],
        Script::Ethi => &["ebrima.ttf", "nyala.ttf"],
        Script::Tibt => &["himalaya.ttf"],
        Script::Mong => &["monbaiti.ttf"],
        Script::Syrc => &["seguihis.ttf", "estre.ttf"],
        Script::Thaa => &["mvboli.ttf"],
        // A script craft-i18n learns later: the test of the letters says what is missing.
        _ => return None,
    })
}

const JAPANESE: Files = &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"];
const KOREAN: Files = &["malgun.ttf", "gulim.ttc"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_names_its_scripts_fonts_once() {
        for latin in ["en", "fr", "de", "ru", "el", "vi"] {
            assert!(fonts(latin).is_empty(), "{latin}");
        }
        assert_eq!(fonts("ar"), [&["tahoma.ttf"][..]]);
        // Three scripts, one font.
        assert_eq!(fonts("ja"), [JAPANESE]);
        assert_eq!(fonts("ko"), [KOREAN]);
        // Each writes the shared characters its own way.
        assert_eq!(fonts("zh-hans")[0][0], "msyh.ttc");
        assert_eq!(fonts("zh-hant")[0][0], "msjh.ttc");
        assert_eq!(fonts("hi")[0][0], "Nirmala.ttc");
    }

    /// Windows 7 has none of the newer fonts, so each list that starts with one goes on.
    #[test]
    fn every_newer_font_has_an_older_one_behind_it() {
        let newer = ["Nirmala.ttc", "LeelawUI.ttf", "YuGothM.ttc", "msyh.ttc"];
        for code in ["hi", "bn", "ta", "th", "lo", "km", "ja", "zh-hans"] {
            for files in fonts(code) {
                assert!(newer.contains(&files[0]), "{code}: {files:?}");
                assert!(files.len() > 1, "{code}: {files:?}");
            }
        }
    }
}
