use super::*;
use crate::fake::{hkcu, hklm};

/// The file's text; it starts with UTF-16's mark.
fn said(entries: &[&Entry]) -> String {
    let bytes = file(entries, &["About"]).unwrap();
    assert_eq!(bytes[..2], [0xFF, 0xFE]);
    let units: Vec<u16> = bytes[2..]
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16(&units).unwrap()
}

fn value(name: &str, value: RegValue) -> Entry {
    Entry::Value {
        key: hkcu(r"Software\Boat"),
        name: name.into(),
        value,
    }
}

/// What the file says of a value, without its top and its key.
fn line_of(name: &str, v: RegValue) -> String {
    let all = said(&[&value(name, v)]);
    let (_, line) = all
        .split_once("[HKEY_CURRENT_USER\\Software\\Boat]\r\n")
        .unwrap();
    line.strip_suffix("\r\n").unwrap().to_owned()
}

fn raw(kind: u32, data: &[u8]) -> RegValue {
    RegValue {
        kind,
        data: data.to_vec(),
    }
}

#[test]
fn a_value_is_written_as_windows_writes_it() {
    let quoted = RegValue::sz(r#""C:\Boat\tray.exe" --hidden"#);
    assert_eq!(
        line_of("Paper Boat", quoted),
        r#""Paper Boat"="\"C:\\Boat\\tray.exe\" --hidden""#
    );
    assert_eq!(line_of("", RegValue::sz("x")), "@=\"x\"");
    assert_eq!(line_of("@", RegValue::sz("")), "\"@\"=\"\"");
    assert_eq!(
        line_of(r#"a"\b"#, RegValue::dword(26)),
        r#""a\"\\b"=dword:0000001a"#
    );
    assert_eq!(line_of("b", raw(3, &[1, 255])), "\"b\"=hex:01,ff");
    assert_eq!(
        line_of("e", raw(2, &[65, 0, 0, 0])),
        "\"e\"=hex(2):41,00,00,00"
    );
    assert_eq!(
        line_of("q", RegValue::qword(1)),
        "\"q\"=hex(b):01,00,00,00,00,00,00,00"
    );
}

/// What isn't text and its one NUL on one line goes byte for byte.
#[test]
fn odd_text_is_written_as_bytes() {
    for data in [
        &[65, 0][..],
        &[65, 0, 0],
        &[65, 0, 0, 0, 66, 0, 0, 0],
        &[65, 0, 10, 0, 0, 0],
        &[0, 0xD8, 0, 0],
        &[],
    ] {
        let line = line_of("v", raw(RegValue::SZ, data));
        assert!(line.starts_with("\"v\"=hex(1):"), "{line}");
    }
    // A number that isn't four bytes long.
    assert_eq!(line_of("v", raw(RegValue::DWORD, &[1])), "\"v\"=hex(4):01");
}

#[test]
fn many_bytes_go_over_several_lines() {
    let line = line_of("v", raw(3, &[7; ON_A_LINE + 1]));
    let (first, second) = line.split_once(",\\\r\n  ").unwrap();
    assert_eq!(first.matches("07").count(), ON_A_LINE);
    assert_eq!(second, "07");
}

#[test]
fn a_key_is_written_with_all_that_is_in_it() {
    let tree = RegTree {
        name: "Boat".into(),
        values: vec![NamedValue {
            name: "v".into(),
            value: RegValue::dword(1),
        }],
        subkeys: vec![RegTree {
            name: "Empty".into(),
            ..RegTree::default()
        }],
        ..RegTree::default()
    };
    let key = hkcu(r"Software\Boat");
    assert_eq!(
        said(&[&Entry::Key { key, tree }]),
        "Windows Registry Editor Version 5.00\r\n\r\n; About\r\n\
         \r\n[HKEY_CURRENT_USER\\Software\\Boat]\r\n\"v\"=dword:00000001\r\n\
         \r\n[HKEY_CURRENT_USER\\Software\\Boat\\Empty]\r\n"
    );
}

/// All or nothing: a name that would end its line makes no file, nor does a key whose name in the
/// format isn't known here.
#[test]
fn what_cant_be_read_back_the_same_makes_no_file() {
    let good = value("good", RegValue::dword(1));
    for name in ["a\nb", "a\rb", "a\0b"] {
        let bad = value(name, RegValue::dword(1));
        assert_eq!(file(&[&good, &bad], &[]), Err(CantWrite), "{name:?}");
    }
    let sub = RegTree {
        name: "a\nb".into(),
        ..RegTree::default()
    };
    let tree = RegTree {
        subkeys: vec![sub],
        ..RegTree::default()
    };
    let key = hkcu(r"Software\Boat");
    assert_eq!(file(&[&Entry::Key { key, tree }], &[]), Err(CantWrite));
    let other = Entry::Value {
        key: hklm(r"SOFTWARE\Boat").in_view(RegView::Bits32),
        name: String::new(),
        value: RegValue::dword(1),
    };
    assert_eq!(file(&[&other], &[]), Err(CantWrite));
}

/// A comment can't become a line of its own.
#[test]
fn a_comment_stays_a_comment() {
    let bytes = file(&[], &["a\r\n[HKEY_CURRENT_USER\\Software]"]).unwrap();
    let nl = bytes.chunks(2).filter(|c| *c == [10, 0]).count();
    assert_eq!(nl, 3);
}
