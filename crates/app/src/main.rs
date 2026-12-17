// No console window behind the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod icons;
mod metrics;
mod nav;
mod pages;
mod text;
mod widgets;
#[cfg(windows)]
mod win32;

use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

/// `--section <id>` or `--section <id>/<page>`: open on that section (verify skill, shots).
fn start_section() -> Option<(nav::Section, Option<String>)> {
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--section" {
            let v = args.next()?;
            let (s, page) = match v.split_once('/') {
                Some((s, p)) => (s.to_string(), Some(p.to_string())),
                None => (v, None),
            };
            return nav::Section::from_id(&s).map(|s| (s, page));
        }
    }
    None
}

/// The system's UI font (Segoe UI, Windows 7 and later), read from the Fonts folder, not shipped.
fn fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("Fonts");
    let mut add = |name: &str, file: &str| -> bool {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                defs.font_data
                    .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = add("ui", "segoeui.ttf");
    let bold = add("ui-bold", "segoeuib.ttf");
    if regular {
        defs.families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "ui".into());
    }
    let mut bold_list = defs.families[&FontFamily::Proportional].clone();
    if bold {
        bold_list.insert(0, "ui-bold".into());
    }
    defs.families
        .insert(FontFamily::Name("bold".into()), bold_list);
    defs
}

/// The window's icon (title bar, taskbar, Alt+Tab), from the built icon set.
fn window_icon() -> egui::IconData {
    let im = image::load_from_memory(include_bytes!("../assets/icons/app/mcl-256.png"))
        .expect("the bundled icon is a valid PNG")
        .to_rgba8();
    egui::IconData {
        width: im.width(),
        height: im.height(),
        rgba: im.into_raw(),
    }
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    {
        let a: Vec<String> = std::env::args().collect();
        if a.get(1).map(String::as_str) == Some("--measure") && a.len() >= 6 {
            text::measure(
                &a[2],
                a[3].parse().unwrap_or(11),
                a[4] == "1",
                &a[5..].join(" "),
            );
            return Ok(());
        }
    }
    let start = start_section();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Mister Cleaner")
        .with_icon(Arc::new(window_icon()))
        .with_inner_size([metrics::CLIENT_W, metrics::CLIENT_H])
        .with_min_inner_size([metrics::CLIENT_W, metrics::CLIENT_H]);
    // MCL_POS=x,y: where a test copy's window opens (tools/dev/shot.ps1 opens it off every
    // screen, not activated, so screenshots never disturb the desktop).
    if let Some((x, y)) = std::env::var("MCL_POS").ok().and_then(|v| {
        let (x, y) = v.split_once(',')?;
        Some((x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?))
    }) {
        viewport = viewport.with_position([x, y]).with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        // Flat colours stay flat: dithering would change single pixels of every fill.
        dithering: false,
        ..Default::default()
    };
    eframe::run_native(
        "Mister Cleaner",
        options,
        Box::new(move |cc| {
            #[cfg(windows)]
            win32::light_title_bar(cc);
            cc.egui_ctx.set_fonts(fonts());
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            Ok(Box::new(app::App::new(start)))
        }),
    )
}
