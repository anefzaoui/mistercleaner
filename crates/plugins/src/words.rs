//! An extension's texts in the person's language: its manifest may say `__MSG_appName__`, and
//! `_locales\<language>\messages.json` in its folder says what that is.

use std::path::Path;

use serde_json::Value;

use crate::{MOST_MANIFEST, Pc, below, json};

/// The folders of `_locales` to look in for `language` (`pt-BR`), best first: the language as it is,
/// without its region, then the extension's own.
pub fn folders(language: &str, default: Option<&str>) -> Vec<String> {
    let whole = language.replace('-', "_");
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        let named = s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !s.is_empty() && named && !out.iter().any(|o| o.eq_ignore_ascii_case(s)) {
            out.push(s.to_string());
        }
    };
    add(&whole);
    let mut rest = whole.as_str();
    while let Some((shorter, _)) = rest.rsplit_once('_') {
        add(shorter);
        rest = shorter;
    }
    // Browsers call Norwegian `no`, Windows `nb`.
    if rest == "nb" {
        add("no");
    }
    if let Some(d) = default {
        add(&d.replace('-', "_"));
    }
    out
}

/// The message `key` of a `messages.json`: its name in any letter case, its fixed parts filled in.
fn message(all: &Value, key: &str) -> Option<String> {
    let (_, m) = all
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))?;
    let mut s = m.get("message")?.as_str()?.to_string();
    if let Some(parts) = m.get("placeholders").and_then(Value::as_object) {
        for (name, part) in parts.iter().take(20) {
            let content = part.get("content").and_then(Value::as_str);
            // `$1` stands for what a program gives when it asks: a name has none.
            if let Some(c) = content.filter(|c| !c.contains('$') && c.len() <= 200) {
                for form in [name.clone(), name.to_uppercase(), name.to_lowercase()] {
                    s = s.replace(&format!("${form}$"), c);
                }
            }
        }
    }
    (!s.trim().is_empty()).then(|| s.trim().to_string())
}

/// Whether `s` still names messages.
pub fn unfilled(s: &str) -> bool {
    s.contains("__MSG_")
}

/// `s` from the manifest in `folder`, its messages in the person's language. None when one of them
/// is nowhere.
pub fn fill(
    pc: &dyn Pc,
    folder: &Path,
    default: Option<&str>,
    language: &str,
    s: &str,
) -> Option<String> {
    if !unfilled(s) {
        return Some(s.to_string());
    }
    let mut files: Vec<Value> = Vec::new();
    let mut unopened = folders(language, default).into_iter();
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find("__MSG_") {
        out.push_str(&rest[..at]);
        let after = &rest[at + "__MSG_".len()..];
        let end = after.find("__")?;
        let key = &after[..end];
        let mut found = files.iter().find_map(|f| message(f, key));
        while found.is_none() {
            let dir = below(folder, &format!(r"_locales\{}", unopened.next()?))?;
            let file = json::<Value>(pc.read(&dir.join("messages.json"), MOST_MANIFEST));
            if let Ok(Some(f)) = file {
                found = message(&f, key);
                files.push(f);
            }
        }
        out.push_str(&found?);
        rest = &after[end + 2..];
        if out.len() > 10_000 {
            return None;
        }
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakePc;

    const DIR: &str = r"C:\x";

    fn pc() -> FakePc {
        FakePc::new()
            .file(
                r"C:\x\_locales\en\messages.json",
                br#"{"appName":{"message":"Tab Keeper"},"by":{"message":"by $WHO$","placeholders":{"who":{"content":"us"}}}}"#,
            )
            .file(
                r"C:\x\_locales\pt\messages.json",
                "\u{feff}{\"APPNAME\":{\"message\":\"Guarda-abas\"}}".as_bytes(),
            )
            .file(r"C:\x\_locales\fr\messages.json", b"{ not json")
    }

    fn said(language: &str, s: &str) -> Option<String> {
        fill(&pc(), Path::new(DIR), Some("en"), language, s)
    }

    #[test]
    fn the_persons_language_comes_first() {
        let name = "__MSG_appName__";
        assert_eq!(said("pt-BR", name).as_deref(), Some("Guarda-abas"));
        assert_eq!(said("de-DE", name).as_deref(), Some("Tab Keeper"));
        assert_eq!(said("en-US", name).as_deref(), Some("Tab Keeper"));
        // A broken file of the person's language: the extension's own language.
        assert_eq!(said("fr-FR", name).as_deref(), Some("Tab Keeper"));
        assert_eq!(said("", name).as_deref(), Some("Tab Keeper"));
    }

    #[test]
    fn a_text_is_filled_in_whole_or_not_at_all() {
        let both = "__MSG_appName__ __MSG_by__!";
        assert_eq!(said("pt-PT", both).as_deref(), Some("Guarda-abas by us!"));
        assert_eq!(said("en", "Plain").as_deref(), Some("Plain"));
        assert_eq!(said("en", "__MSG_nowhere__"), None);
        assert_eq!(said("en", "__MSG_open"), None);
    }

    #[test]
    fn a_language_never_leads_out_of_the_folder() {
        assert_eq!(folders("nb-NO", Some("en")), ["nb_NO", "nb", "no", "en"]);
        assert_eq!(folders("zh-Hant-TW", None), ["zh_Hant_TW", "zh_Hant", "zh"]);
        assert_eq!(folders(r"..\..", Some(r"..\..\x")), Vec::<String>::new());
    }
}
