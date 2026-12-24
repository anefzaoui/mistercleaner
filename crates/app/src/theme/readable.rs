//! Whether text can be read on what it is drawn on (#39): every pair of colours the app draws
//! text with, in each table and in each known contrast theme, then whole pages as they are drawn.

use egui::{Color32, Context, Pos2, RawInput, Rect, pos2, vec2};

use super::{DARK, LIGHT, Theme, contrast, with};
use crate::nav::Section;
use crate::pages::{PageState, show};
use crate::text::{Seen, take_drawn};

/// Every text colour on every background it is drawn on. A page that draws a new pair adds it.
fn pairs(t: &Theme) -> Vec<(&'static str, Color32, Color32)> {
    vec![
        ("header title", t.header_title, t.header_bg),
        ("header lines", t.header_sub, t.header_bg),
        ("bottom bar link", t.link, t.header_bg),
        ("bottom bar link, hovered", t.link_hover, t.header_bg),
        ("bottom bar link, held", t.link_press, t.link_press_bg),
        ("bottom bar link, checking", t.link_busy, t.header_bg),
        ("bottom bar note", t.bar_note, t.header_bg),
        ("cross of a box", t.close_text, t.close),
        ("cross of a box, hovered", t.close_text, t.close_hover),
        ("section", t.sidebar_label, t.sidebar_bg),
        ("section, hovered", t.sidebar_label, t.sidebar_hover),
        ("section, open", t.sidebar_sel_label, t.sidebar_sel),
        ("text", t.text, t.content_bg),
        ("text on a Tools page", t.text, t.page_bg),
        ("text on the column", t.text, t.left_bg),
        ("hint", t.text_dim, t.content_bg),
        ("hint in a text box", t.text_dim, t.box_fill),
        ("button", t.text, t.button_bg),
        ("button, hovered", t.text, t.button_hover_bg),
        ("button, off", t.text_dim, t.button_off_bg),
        ("accent button", t.action_text, t.accent),
        ("accent button, hovered", t.action_text, t.accent_hover),
        ("action button", t.action_text, t.action),
        ("action button, hovered", t.action_text, t.action_hover),
        ("action button, off", t.action_off_text, t.action_off_bg),
        ("tab", t.tab_text, t.left_bg),
        ("tab, off", t.tab_text, t.tab_off),
        ("group", t.group_text, t.left_bg),
        ("group, hovered", t.group_text, t.row_hover),
        ("link on the page", t.group_text, t.content_bg),
        ("item, ticked", t.item_on, t.left_bg),
        ("item, ticked, hovered", t.item_on, t.row_hover),
        ("item, unticked", t.item_off, t.left_bg),
        ("item, unticked, hovered", t.item_off, t.row_hover),
        ("row, selected", t.select_text, t.select),
        (
            "row, selected, keys elsewhere",
            t.select_off_text,
            t.select_off,
        ),
        ("row", t.panel_text, t.content_bg),
        ("row, every second", t.panel_text, t.row_tint),
        ("row, hovered", t.panel_text, t.row_hover),
        ("row, dim", t.panel_dim, t.content_bg),
        ("row, dim, every second", t.panel_dim, t.row_tint),
        ("row, dim, hovered", t.panel_dim, t.row_hover),
        ("fact, hovered", t.panel_text, t.left_bg),
        ("fact's label, hovered", t.panel_dim, t.left_bg),
        ("selected words", t.panel_text, t.text_select),
        ("page in the list", t.subnav_text, t.left_bg),
        ("page in the list, open", t.subnav_text, t.subnav_sel),
        ("page in the list, hovered", t.subnav_text, t.subnav_hover),
        ("column header, hovered", t.text, t.header_hot),
        ("column header, held", t.text, t.header_press),
        ("column header, sorted", t.text, t.header_sorted),
        ("notice, chip that is on", t.text, t.tint),
    ]
}

/// The light theme's pairs below 4.5:1, each measured on the reference's screens (or its hint grey
/// on a grey of the same screen), which that theme matches pixel for pixel; with what they have at
/// least. This list only shrinks.
const MEASURED: [(&str, f32); 8] = [
    ("header lines", 4.1),
    ("bottom bar link, checking", 4.1),
    ("hint", 3.9),
    ("hint in a text box", 3.9),
    ("button, off", 3.4),
    ("group", 4.2),
    ("group, hovered", 4.2),
    ("row, selected", 4.49),
];

#[test]
fn text_reads_at_four_and_a_half_to_one() {
    let known = super::contrast::KNOWN;
    let themes = [("light", &LIGHT), ("dark", &DARK)];
    let more = known.map(|(name, c)| (name, super::contrast::table(c)));
    for (name, t) in themes.into_iter().chain(more) {
        for (what, fg, bg) in pairs(t) {
            let measured = MEASURED.iter().find(|(w, _)| name == "light" && *w == what);
            let r = contrast(fg, bg);
            assert!(
                r >= measured.map_or(4.5, |(_, least)| *least),
                "{name}: {what}: {r:.2}:1"
            );
            assert!(measured.is_none() || r < 4.5, "{what} reads now: {r:.2}:1");
        }
    }
}

/// One frame of page `page` of section `s`, drawn with no window: what it wrote.
fn page(s: Section, page: usize) -> Vec<Seen> {
    let (ctx, mut st) = (Context::default(), PageState::default());
    let input = || RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1008.0, 751.0))),
        ..Default::default()
    };
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 709.0));
    let mut out = ctx.run_ui(input(), |ui| {
        show(ui, area, s, page, &mut st);
    });
    out.textures_delta.clear();
    take_drawn()
}

/// The pages whose content needs nothing of this PC, as they are drawn in the dark theme and in a
/// contrast theme: a page that writes with a pair [`pairs`] doesn't have is caught here. Startup's,
/// Debloat's and System Info's pages have made-up content in tests of their own.
#[test]
fn whole_pages_read_in_the_dark() {
    let black = super::contrast::table(super::contrast::KNOWN[0].1);
    let mut read = 0;
    for (name, t) in [("dark", &DARK), ("black", black)] {
        with(t, || {
            for s in [Section::Registry, Section::Tools, Section::Options] {
                for i in 0..s.pages().len().max(1) {
                    let id = s.pages().get(i).map_or("", |p| p.id);
                    if s == Section::Tools && id == "startup" {
                        continue;
                    }
                    for d in page(s, i) {
                        let r = contrast(d.fg, d.bg);
                        read += 1;
                        assert!(r >= 4.5, "{name}: {s:?} {id}: {:?}: {r:.2}:1", d.text);
                    }
                }
            }
        });
    }
    assert!(read > 200, "only {read} texts drawn");
}
