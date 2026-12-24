//! Every colour comes from the palette (#39): no file but theme.rs writes one, or that place would
//! keep the light theme's colour in the dark. Read from the sources themselves.

use std::path::{Path, PathBuf};

/// Files that may write colours, and why. The list only shrinks.
const MAY: [(&str, &str); 4] = [
    ("theme.rs", "the palette itself"),
    (
        "theme/contrast.rs",
        "the palette of Windows' contrast themes",
    ),
    (
        "text.rs",
        "a width is measured in black on white, which nobody sees",
    ),
    (
        "win32/contrast.rs",
        "turns Windows' colours into the palette's",
    ),
];

/// What makes a colour out of numbers or by name.
const MAKES: [&str; 5] = [
    "Color32::",
    "Rgba::from",
    "Hsva::",
    "hex_color!",
    "ecolor::",
];

fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the sources are there") {
        let path = entry.expect("a folder's entry").path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            into.push(path);
        }
    }
}

/// The colours `source` writes: the line's number and the statement. Tests don't count (a file's
/// `mod tests` is its end), nor do comments, `TRANSPARENT` (no colour) and `WHITE` as the tint
/// that draws a picture in its own colours.
fn written(source: &str) -> Vec<(usize, String)> {
    let code = source.split("\nmod tests {").next().unwrap_or(source);
    let mut found = Vec::new();
    // The lines since a statement or a block began: a call's arguments stand on lines of their own.
    let mut statement = String::new();
    for (n, line) in code.lines().enumerate() {
        let line = line.split("//").next().unwrap_or("").trim();
        statement.push_str(line);
        statement.push(' ');
        for makes in MAKES {
            for (at, _) in line.match_indices(makes) {
                let what = &line[at + makes.len()..];
                let picture = ["icons::draw(", ".image(", "icon.mask"];
                let tint =
                    what.starts_with("WHITE") && picture.iter().any(|p| statement.contains(p));
                if !(what.starts_with("TRANSPARENT") || tint) {
                    found.push((n + 1, line.to_owned()));
                }
            }
        }
        if line.ends_with([';', '{', '}']) {
            statement.clear();
        }
    }
    found
}

#[test]
fn no_page_writes_a_colour_of_its_own() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &mut files);
    assert!(files.len() > 50, "only {} sources found", files.len());
    let mut found = Vec::new();
    for file in files {
        let name = file.strip_prefix(&root).expect("below the sources");
        let name = name.to_string_lossy().replace('\\', "/");
        let test = name.ends_with("tests.rs") || name.contains("/tests/");
        if test || name == "theme/written.rs" || MAY.iter().any(|(f, _)| *f == name) {
            continue;
        }
        let source = std::fs::read_to_string(&file).expect("a source is text");
        for (line, what) in written(&source.replace("\r\n", "\n")) {
            found.push(format!("{name}:{line}: {what}"));
        }
    }
    assert!(
        found.is_empty(),
        "colours outside the palette (take one of theme::get()'s, or add one to theme.rs):\n{}",
        found.join("\n")
    );
}

/// The check itself: what it finds, and what it leaves.
#[test]
fn a_written_colour_is_found() {
    for bad in [
        "p.rect_filled(r, 0.0, Color32::from_rgb(1, 2, 3));",
        "let c = egui::Color32::WHITE;",
        "let c = Color32::from_black_alpha(40);",
        "text::draw(\n    ui,\n    Color32::BLACK,\n);",
        "icons::draw(ui, icon, r, Color32::RED);",
        "icons::draw(ui, icon, r, t.accent);\nlet c = Color32::WHITE;",
    ] {
        assert_eq!(written(bad).len(), 1, "{bad}");
    }
    for good in [
        "icons::draw(ui, icon, r, Color32::WHITE);",
        "crate::icons::draw(\n    ui,\n    icon,\n    egui::Color32::WHITE,\n);",
        "ui.painter()\n    .image(id, at, uv, Color32::WHITE);",
        "cell.bg(Color32::TRANSPARENT)",
        "fn fill(c: Color32) {}",
        "// Color32::RED",
        "let a = 1;\nmod tests {\n    Color32::RED\n}",
    ] {
        assert!(written(good).is_empty(), "{good}");
    }
}
