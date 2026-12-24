//! One setting taken out of a browser's settings file (JSON) with every other byte left as it is.
//!
//! The file isn't written anew from what was read: that could write a number or a name another way
//! than the browser does. The setting is cut out of the text, and the result is read again.

use serde_json::Value;

use crate::Stays;

/// The text without the settings `paths` name, and how many of them there were.
pub(crate) fn without(text: &str, paths: &[&[&str]]) -> Result<(String, u64), Stays> {
    let read = |text: &str| serde_json::from_str::<Value>(text).map_err(|_| Stays::Damaged);
    // Read whole first: what follows can trust that the text is JSON, and not nested without end.
    let mut wanted = read(text)?;
    let mut out = text.to_owned();
    let mut gone = 0;
    for path in paths {
        if let Some((from, to)) = find(&out, path)? {
            out.replace_range(from..to, "");
            gone += 1;
        }
        if let Some((name, above)) = path.split_last() {
            let holder = above
                .iter()
                .try_fold(&mut wanted, |v, name| v.get_mut(name));
            if let Some(holder) = holder.and_then(Value::as_object_mut) {
                holder.remove(*name);
            }
        }
    }
    match gone {
        0 => Err(Stays::Nothing),
        _ if read(&out).is_ok_and(|now| now == wanted) => Ok((out, gone)),
        _ => Err(Stays::Differs("the settings".into())),
    }
}

/// Where the setting stands in the text, with the comma that goes along.
fn find(text: &str, path: &[&str]) -> Result<Option<(usize, usize)>, Stays> {
    let b = text.as_bytes();
    let mut at = space(b, 0);
    let mut cut = None;
    for name in path {
        if b.get(at) != Some(&b'{') {
            return Ok(None);
        }
        let Some(member) = member(text, at, name)? else {
            return Ok(None);
        };
        at = member.value;
        cut = Some(member.cut);
    }
    Ok(cut)
}

struct Member {
    value: usize,
    cut: (usize, usize),
}

/// The member `name` of the object that starts at `at`. Two of that name: which one the browser goes
/// by isn't known here, so the file stays.
fn member(text: &str, at: usize, name: &str) -> Result<Option<Member>, Stays> {
    let b = text.as_bytes();
    let mut found = None;
    let mut comma_before = None;
    let mut i = space(b, at + 1);
    while b.get(i) == Some(&b'"') {
        let key = i;
        let after_key = string(b, key);
        let is = serde_json::from_str::<String>(text.get(key..after_key).unwrap_or_default())
            .is_ok_and(|k| k == name);
        // The colon.
        let value = space(b, space(b, after_key) + 1);
        let end = skip(b, value);
        let next = space(b, end);
        let more = b.get(next) == Some(&b',');
        let next_key = if more { space(b, next + 1) } else { next };
        if is {
            let cut = match comma_before {
                _ if more => (key, next_key),
                Some(comma) => (comma, end),
                None => (key, end),
            };
            if found.replace(Member { value, cut }).is_some() {
                return Err(Stays::Unknown("a setting that is there twice".into()));
            }
        }
        if !more {
            break;
        }
        comma_before = Some(next);
        i = next_key;
    }
    Ok(found)
}

fn space(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\r' | b'\n')) {
        i += 1;
    }
    i
}

/// The end of the string that starts at `i`.
fn string(b: &[u8], mut i: usize) -> usize {
    i += 1;
    while let Some(c) = b.get(i) {
        match c {
            b'"' => return i + 1,
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
    b.len()
}

/// The end of the value that starts at `i`.
fn skip(b: &[u8], mut i: usize) -> usize {
    let mut depth = 0u32;
    while let Some(c) = b.get(i) {
        match c {
            b'"' => {
                i = string(b, i);
                if depth == 0 {
                    return i;
                }
                continue;
            }
            b'{' | b'[' => depth += 1,
            // The end of what holds a number or a word.
            b'}' | b']' | b',' | b' ' | b'\t' | b'\r' | b'\n' if depth == 0 => return i,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::LAST_FOLDER;

    fn cut(text: &str) -> Result<(String, u64), Stays> {
        without(text, LAST_FOLDER)
    }

    #[test]
    fn only_the_setting_goes_wherever_it_stands() {
        for (before, after) in [
            // First, in the middle, last, alone.
            (
                r#"{"savefile":{"default_directory":"D:\\a","type":1}}"#,
                r#"{"savefile":{"type":1}}"#,
            ),
            (
                r#"{"savefile":{"a":1,"default_directory":"D:\\a","type":1}}"#,
                r#"{"savefile":{"a":1,"type":1}}"#,
            ),
            (
                r#"{"savefile":{"type":1,"default_directory":"D:\\a"},"z":0}"#,
                r#"{"savefile":{"type":1},"z":0}"#,
            ),
            (
                r#"{"savefile":{"default_directory":"D:\\a"}}"#,
                r#"{"savefile":{}}"#,
            ),
            // Spaces, and text that looks like the end of something.
            (
                "{ \"x\" : \"}\\\"],{\" , \"savefile\" : { \"default_directory\" : \"}\\\\\" , \"b\" : [ {} ] } }",
                "{ \"x\" : \"}\\\"],{\" , \"savefile\" : { \"b\" : [ {} ] } }",
            ),
        ] {
            assert_eq!(cut(before), Ok((after.to_owned(), 1)), "{before}");
        }
    }

    #[test]
    fn both_settings_go_and_every_other_byte_stays() {
        // Numbers and names another writer would write differently.
        let text = r#"{"a":1.50,"b":1e3,"é":"\u00e9","big":12345678901234567890,
"download":{"default_directory":"D:\\Mine"},
"savefile":{"default_directory":"D:\\a"},"selectfile":{"last_directory":"D:\\b"}}"#;
        let wanted = text
            .replace(r#""default_directory":"D:\\a""#, "")
            .replace(r#""last_directory":"D:\\b""#, "");
        assert_eq!(cut(text), Ok((wanted, 2)));
    }

    #[test]
    fn a_name_somewhere_else_or_a_name_twice_is_left() {
        for text in [
            "{}",
            r#"{"savefile":"default_directory"}"#,
            r#"{"default_directory":"D:\\a","x":{"savefile":{"default_directory":"D:\\a"}}}"#,
            r#"[{"savefile":{"default_directory":"D:\\a"}}]"#,
        ] {
            assert_eq!(cut(text), Err(Stays::Nothing), "{text}");
        }
        let twice = r#"{"savefile":{"default_directory":"a","default_directory":"b"}}"#;
        assert!(matches!(cut(twice), Err(Stays::Unknown(_))));
        // The same name written another way.
        let hidden = r#"{"savefile":{"default_directory":"a","default\u005fdirectory":"b"}}"#;
        assert!(matches!(cut(hidden), Err(Stays::Unknown(_))));
    }

    #[test]
    fn what_is_no_json_stays() {
        for text in [
            "",
            "{",
            "{\"savefile\":{\"default_directory\":\"a\"}",
            "\u{feff}{}",
        ] {
            assert_eq!(cut(text), Err(Stays::Damaged), "{text:?}");
        }
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert_eq!(cut(&deep), Err(Stays::Damaged));
    }
}
