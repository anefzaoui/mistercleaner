//! Every colour of the window, in one table per theme. [`LIGHT`] holds the measured colours of the
//! reference screens (docs/spec/; a change is checked side by side, verify skill §3); [`DARK`] is
//! our own palette for the same layout. The window follows Windows' app theme unless the user
//! picks one (Options > Settings, `--theme light|dark|system` or `MCL_THEME`). While one of
//! Windows' contrast themes is on, its colours are used instead (theme/contrast.rs).
//!
//! No other file writes a colour (`written.rs` tests it): a page takes [`get`]'s, and a colour
//! nothing here has is added to both tables and to the contrast theme.
//!
//! Text is drawn by GDI on a known background (text.rs): every text call passes the theme's real
//! background under it, so ClearType blends against the right colour in both themes.

use std::sync::RwLock;

use egui::Color32;

pub mod contrast;
#[cfg(test)]
mod readable;
#[cfg(test)]
mod written;

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Which theme the user wants.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Choice {
    /// Windows' app theme ("Choose your default app mode"); light where Windows has none.
    #[default]
    System,
    Light,
    Dark,
}

impl Choice {
    pub const ALL: [Choice; 3] = [Choice::System, Choice::Light, Choice::Dark];

    pub fn id(self) -> &'static str {
        match self {
            Choice::System => "system",
            Choice::Light => "light",
            Choice::Dark => "dark",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Choice::System => "Follow Windows",
            Choice::Light => "Light",
            Choice::Dark => "Dark",
        }
    }

    pub fn from_id(id: &str) -> Option<Choice> {
        Choice::ALL
            .into_iter()
            .find(|c| c.id().eq_ignore_ascii_case(id.trim()))
    }

    /// Dark or not, given whether Windows' apps are dark.
    pub fn dark(self, system_dark: bool) -> bool {
        match self {
            Choice::System => system_dark,
            Choice::Light => false,
            Choice::Dark => true,
        }
    }
}

/// The theme a run is started with, if any: `--theme <id>` on the command line (`args` without the
/// program), else `MCL_THEME`. An unknown id is ignored. Without one, the theme is the one picked
/// in Options (prefs.rs), else Windows'.
pub fn start_choice(args: &[String], env: Option<&str>) -> Option<Choice> {
    let arg = args
        .iter()
        .position(|a| a == "--theme")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| Choice::from_id(v));
    arg.or_else(|| env.and_then(Choice::from_id))
}

/// Whether the window's title bar must be set (again) to the theme in use (`dark`): when the theme
/// changed, and whenever Windows says it draws the title bar in the other one (`drawn`). Windows
/// redraws it in its own app theme after the app set it: when the window is first shown, and when
/// the window is re-themed on a change of Windows' settings. Where Windows can't say how it draws
/// it (`drawn` is `None`: Windows 7, 8 and early 10, win32.rs), only on a change.
pub fn title_bar_stale(dark: bool, changed: bool, drawn: Option<bool>) -> bool {
    changed || drawn.is_some_and(|d| d != dark)
}

/// The colours of the one-colour icons (white masks tinted here, icons.rs); the list icons keep
/// their own colours.
pub struct Icons {
    /// The sidebar's glyphs.
    pub sidebar: Color32,
    /// Health Check's big heart.
    pub hero: Color32,
    /// Custom Clean's empty-state bulb.
    pub bulb: Color32,
}

/// One theme: every colour the window draws with.
pub struct Theme {
    /// Its backgrounds are dark: icons with a version for that use it (icons.rs).
    pub dark: bool,
    /// Made of a Windows contrast theme's colours (contrast.rs).
    pub contrast: bool,

    // Header band and bottom bar.
    pub header_bg: Color32,
    pub header_title: Color32,
    pub header_sub: Color32,
    pub link: Color32,
    /// The bottom bar's link under the pointer; held, and the box behind it; and while its check
    /// runs. The line that says how the check goes.
    pub link_hover: Color32,
    pub link_press: Color32,
    pub link_press_bg: Color32,
    pub link_busy: Color32,
    pub bar_note: Color32,
    /// The cross that closes a box over the window, and it under the pointer.
    pub close: Color32,
    pub close_hover: Color32,
    pub close_text: Color32,
    /// The size grip's dots: each a light dot with a darker one up and left of it.
    pub grip_light: Color32,
    pub grip_dark: Color32,

    // Left sidebar.
    pub sidebar_bg: Color32,
    pub sidebar_sel: Color32,
    pub sidebar_hover: Color32,
    pub sidebar_sep: Color32,
    pub sidebar_label: Color32,
    /// The open section's label and glyph.
    pub sidebar_sel_label: Color32,

    // Content area.
    pub content_bg: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub button_bg: Color32,
    pub button_border: Color32,
    pub button_hover_bg: Color32,
    pub button_hover_border: Color32,
    pub button_off_bg: Color32,
    /// A plain button's or a menu item's words while it is off.
    pub button_off_text: Color32,

    // The left column of Custom Clean and Registry, and Tools' and Options' sub-lists.
    pub left_bg: Color32,
    pub tab_off: Color32,
    pub tab_line: Color32,
    pub tab_text: Color32,
    pub group_text: Color32,
    pub item_on: Color32,
    pub item_off: Color32,
    pub box_border: Color32,
    pub box_fill: Color32,
    pub tick: Color32,
    /// A list's selected item, and its text.
    pub select: Color32,
    pub select_text: Color32,
    pub track: Color32,
    pub thumb: Color32,
    pub arrow: Color32,
    /// The scroll bar's thumb under the pointer, and held or dragged.
    pub thumb_hot: Color32,
    pub thumb_press: Color32,
    /// A scroll bar arrow's box under the pointer; held down, its box and its arrow.
    pub arrow_hot_bg: Color32,
    pub arrow_press_bg: Color32,
    pub arrow_press: Color32,
    /// A list's selected rows while another control has the keys, and their text.
    pub select_off: Color32,
    pub select_off_text: Color32,
    /// The row under the pointer, and its edge (which tells it from both the tree's grey and
    /// white).
    pub row_hover: Color32,
    pub row_hover_border: Color32,
    /// A selection box dragged over a list (see-through) and its edge.
    pub marquee: Color32,
    pub marquee_border: Color32,
    pub subnav_sel: Color32,
    pub subnav_hover: Color32,
    pub subnav_text: Color32,

    // The results panel, the issues list and the action buttons under them.
    pub panel_border: Color32,
    pub panel_text: Color32,
    pub panel_dim: Color32,
    /// Behind a Tools page's table and buttons; every second row of the table.
    pub page_bg: Color32,
    pub row_tint: Color32,
    /// The header check box of a list: its border and its bottom line.
    pub header_box_border: Color32,
    pub header_box_bottom: Color32,
    /// A list's column header under the pointer, held, and sorted by; the sort chevron.
    pub header_hot: Color32,
    pub header_press: Color32,
    pub header_sorted: Color32,
    pub sort_arrow: Color32,
    pub action: Color32,
    pub action_hover: Color32,
    pub action_text: Color32,
    pub action_off_bg: Color32,
    pub action_off_text: Color32,
    /// Analyze's progress bar: what is done, and the rest.
    pub progress: Color32,
    pub progress_track: Color32,

    // Health Check.
    pub health_ring: Color32,

    /// A light tint of the accent: a feature chip that is on (System Info).
    pub tint: Color32,
    /// Behind selected text (System Info's facts).
    pub text_select: Color32,
    /// Between a System Info table's rows: fainter than a border.
    pub table_rule: Color32,

    /// Over the window while a dialog is open (see-through); the shadow of a menu or a tooltip.
    pub veil: Color32,
    pub shadow: Color32,

    pub icons: Icons,
}

/// The measured colours of the reference screens.
pub static LIGHT: Theme = Theme {
    dark: false,
    contrast: false,
    header_bg: rgb(0x4D4D4D),
    header_title: rgb(0xFFFFFF),
    header_sub: rgb(0xB6B6B6),
    link: rgb(0xFFFFFF),
    // Ours: the reference's link wasn't captured in any state but at rest.
    link_hover: rgb(0xA9D1FF),
    link_press: rgb(0xA9D1FF),
    link_press_bg: rgb(0x383838),
    link_busy: rgb(0xB6B6B6),
    bar_note: rgb(0xE6E6E6),
    close: rgb(0xC43C35),
    close_hover: rgb(0xA92F29),
    close_text: rgb(0xFFFFFF),
    grip_light: rgb(0x9A9A9A),
    grip_dark: rgb(0x808080),
    sidebar_bg: rgb(0x676767),
    sidebar_sel: rgb(0x3474D0),
    sidebar_hover: rgb(0x747474),
    sidebar_sep: rgb(0x727272),
    sidebar_label: rgb(0xFFFFFF),
    sidebar_sel_label: rgb(0xFFFFFF),
    content_bg: rgb(0xFFFFFF),
    text: rgb(0x333333),
    text_dim: rgb(0x808080),
    border: rgb(0xD5D5D5),
    accent: rgb(0x3474D0),
    accent_hover: rgb(0x2A66BE),
    button_bg: rgb(0xE1E1E1),
    button_border: rgb(0xADADAD),
    button_hover_bg: rgb(0xE5F1FB),
    button_hover_border: rgb(0x0078D7),
    button_off_bg: rgb(0xEEEEEE),
    button_off_text: rgb(0x808080),
    left_bg: rgb(0xF2F2F2),
    tab_off: rgb(0xE0E0E0),
    tab_line: rgb(0x5F83DE),
    tab_text: rgb(0x000000),
    group_text: rgb(0x136DEC),
    item_on: rgb(0x000000),
    item_off: rgb(0x6D6D6D),
    box_border: rgb(0xE1DFDF),
    box_fill: rgb(0xFFFFFF),
    tick: rgb(0x000000),
    select: rgb(0x0078D7),
    select_text: rgb(0xFFFFFF),
    track: rgb(0xF0F0F0),
    thumb: rgb(0xCDCDCD),
    arrow: rgb(0x636163),
    // Ours: the reference's states beyond rest weren't measured.
    thumb_hot: rgb(0xA6A6A6),
    thumb_press: rgb(0x606060),
    arrow_hot_bg: rgb(0xDADADA),
    arrow_press_bg: rgb(0x606060),
    arrow_press: rgb(0xFFFFFF),
    select_off: rgb(0xD9D9D9),
    select_off_text: rgb(0x000000),
    row_hover: rgb(0xE8F4FE),
    row_hover_border: rgb(0x99C9F0),
    // Ours, as Mister Download Manager's: Windows' selection blue, a quarter opaque.
    marquee: Color32::from_rgba_unmultiplied_const(0x33, 0x99, 0xFF, 0x40),
    marquee_border: rgb(0x3399FF),
    subnav_sel: rgb(0xFFFFFF),
    subnav_hover: rgb(0xE8E8E8),
    subnav_text: rgb(0x000000),
    panel_border: rgb(0xE4E4E4),
    panel_text: rgb(0x000000),
    panel_dim: rgb(0x6D6D6D),
    page_bg: rgb(0xF8F8F8),
    row_tint: rgb(0xF8F8F8),
    header_box_border: rgb(0xC3C3C3),
    header_box_bottom: rgb(0xCBCBCB),
    // Ours: the reference's headers weren't measured lit, held or sorted.
    header_hot: rgb(0xD9EBF9),
    header_press: rgb(0xBCDCF4),
    header_sorted: rgb(0xEAF3FB),
    sort_arrow: rgb(0x5A5A5A),
    action: rgb(0x3474D0),
    action_hover: rgb(0x2B65BB),
    action_text: rgb(0xFFFFFF),
    action_off_bg: rgb(0xD2D2D2),
    action_off_text: rgb(0x363636),
    // The reference's progress bar while it analyzes.
    progress: rgb(0x6FCC9F),
    progress_track: rgb(0xF7F3F7),
    health_ring: rgb(0xDDE6F4),
    tint: rgb(0xDDE6F4),
    text_select: rgb(0xC5DCF5),
    table_rule: rgb(0xE6E6E6),
    veil: Color32::from_black_alpha(120),
    shadow: Color32::from_black_alpha(40),
    icons: Icons {
        sidebar: rgb(0xFFFFFF),
        hero: rgb(0x3474D0),
        // The reference's bulb.
        bulb: rgb(0x4F80DA),
    },
};

/// Our own dark palette: the same layout and the same blue for what is selected or pressed.
pub static DARK: Theme = Theme {
    dark: true,
    contrast: false,
    header_bg: rgb(0x1B1B1B),
    header_title: rgb(0xFFFFFF),
    header_sub: rgb(0xA8A8A8),
    link: rgb(0xFFFFFF),
    link_hover: rgb(0x9CC7FF),
    link_press: rgb(0x9CC7FF),
    link_press_bg: rgb(0x343434),
    link_busy: rgb(0xA8A8A8),
    bar_note: rgb(0xE0E0E0),
    close: rgb(0xB23A33),
    close_hover: rgb(0xCB4A42),
    close_text: rgb(0xFFFFFF),
    grip_light: rgb(0x5A5A5A),
    grip_dark: rgb(0x444444),
    sidebar_bg: rgb(0x2D2D2D),
    sidebar_sel: rgb(0x3474D0),
    sidebar_hover: rgb(0x3A3A3A),
    sidebar_sep: rgb(0x383838),
    sidebar_label: rgb(0xFFFFFF),
    sidebar_sel_label: rgb(0xFFFFFF),
    content_bg: rgb(0x1E1E1E),
    text: rgb(0xE8E8E8),
    text_dim: rgb(0x9E9E9E),
    border: rgb(0x3A3A3A),
    accent: rgb(0x3474D0),
    accent_hover: rgb(0x2A66BE),
    button_bg: rgb(0x333333),
    button_border: rgb(0x555555),
    button_hover_bg: rgb(0x1F3A57),
    button_hover_border: rgb(0x0078D7),
    button_off_bg: rgb(0x2A2A2A),
    button_off_text: rgb(0x9E9E9E),
    left_bg: rgb(0x282828),
    tab_off: rgb(0x333333),
    tab_line: rgb(0x5F83DE),
    tab_text: rgb(0xE8E8E8),
    group_text: rgb(0x5EA2FF),
    item_on: rgb(0xE8E8E8),
    item_off: rgb(0x9A9A9A),
    box_border: rgb(0x7A7A7A),
    box_fill: rgb(0x1E1E1E),
    tick: rgb(0xE8E8E8),
    select: rgb(0x006CC1),
    select_text: rgb(0xFFFFFF),
    track: rgb(0x2E2E2E),
    thumb: rgb(0x646464),
    arrow: rgb(0xA8A8A8),
    thumb_hot: rgb(0x7E7E7E),
    thumb_press: rgb(0xA0A0A0),
    arrow_hot_bg: rgb(0x3E3E3E),
    arrow_press_bg: rgb(0x6A6A6A),
    arrow_press: rgb(0xFFFFFF),
    select_off: rgb(0x3D3D3D),
    select_off_text: rgb(0xE8E8E8),
    row_hover: rgb(0x233142),
    row_hover_border: rgb(0x3A5F86),
    marquee: Color32::from_rgba_unmultiplied_const(0x33, 0x99, 0xFF, 0x40),
    marquee_border: rgb(0x3399FF),
    subnav_sel: rgb(0x1E1E1E),
    subnav_hover: rgb(0x333333),
    subnav_text: rgb(0xE8E8E8),
    panel_border: rgb(0x3A3A3A),
    panel_text: rgb(0xE8E8E8),
    panel_dim: rgb(0x9E9E9E),
    page_bg: rgb(0x242424),
    row_tint: rgb(0x242424),
    header_box_border: rgb(0x7A7A7A),
    header_box_bottom: rgb(0x808080),
    header_hot: rgb(0x33414F),
    header_press: rgb(0x3F5468),
    header_sorted: rgb(0x2A2F36),
    sort_arrow: rgb(0xB0B0B0),
    action: rgb(0x3474D0),
    action_hover: rgb(0x2B65BB),
    action_text: rgb(0xFFFFFF),
    action_off_bg: rgb(0x3A3A3A),
    action_off_text: rgb(0xA8A8A8),
    progress: rgb(0x4CAF84),
    progress_track: rgb(0x2E2E2E),
    health_ring: rgb(0x2C3B52),
    tint: rgb(0x2C3B52),
    text_select: rgb(0x264F78),
    table_rule: rgb(0x333333),
    // A shadow on dark grey needs more black to show.
    veil: Color32::from_black_alpha(150),
    shadow: Color32::from_black_alpha(110),
    icons: Icons {
        sidebar: rgb(0xFFFFFF),
        hero: rgb(0x6AA7F5),
        bulb: rgb(0x6AA7F5),
    },
};

/// The dark table or the light one.
pub fn table(dark: bool) -> &'static Theme {
    if dark { &DARK } else { &LIGHT }
}

/// What the window is drawn with, and whether Windows is to draw its title bar dark: the person's
/// choice, else Windows' app theme (`system_dark`). A contrast theme's colours go before both; its
/// title bar is Windows' own business and stays as Windows' app theme has it.
pub fn wanted(
    choice: Choice,
    system_dark: bool,
    contrast: Option<contrast::Colours>,
) -> (&'static Theme, bool) {
    match contrast {
        Some(c) => (contrast::table(c), system_dark),
        None => {
            let dark = choice.dark(system_dark);
            (table(dark), dark)
        }
    }
}

/// The theme in use.
static IN_USE: RwLock<&'static Theme> = RwLock::new(&LIGHT);

/// The theme in use.
pub fn get() -> &'static Theme {
    #[cfg(test)]
    if let Some(t) = tests::FORCED.get() {
        return t;
    }
    *IN_USE.read().unwrap_or_else(|e| e.into_inner())
}

/// Uses `theme` from now on.
pub fn set(theme: &'static Theme) {
    *IN_USE.write().unwrap_or_else(|e| e.into_inner()) = theme;
}

/// Tests: `f` with `theme` in use on this thread alone (other tests run beside it).
#[cfg(test)]
pub fn with<R>(theme: &'static Theme, f: impl FnOnce() -> R) -> R {
    struct Back(Option<&'static Theme>);
    impl Drop for Back {
        fn drop(&mut self) {
            tests::FORCED.set(self.0);
        }
    }
    let _back = Back(tests::FORCED.replace(Some(theme)));
    f()
}

/// The contrast of two colours, 1 to 21 (WCAG's ratio, from their relative luminance). Text needs
/// 4.5, the marks of controls 3.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let l = |c: Color32| {
        let ch = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    };
    let (x, y) = (l(a), l(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        /// The theme [`with`] forces on this thread.
        pub static FORCED: std::cell::Cell<Option<&'static Theme>> =
            const { std::cell::Cell::new(None) };
    }

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn the_start_theme_comes_from_the_command_line_then_the_environment() {
        assert_eq!(start_choice(&args(""), None), None);
        assert_eq!(
            start_choice(&args("--theme dark"), None),
            Some(Choice::Dark)
        );
        assert_eq!(
            start_choice(&args("--section custom --theme LIGHT"), Some("dark")),
            Some(Choice::Light)
        );
        assert_eq!(start_choice(&args(""), Some("dark")), Some(Choice::Dark));
        assert_eq!(
            start_choice(&args("--theme"), Some("light")),
            Some(Choice::Light)
        );
        assert_eq!(start_choice(&args("--theme blue"), None), None);
        assert_eq!(
            start_choice(&args(""), Some("system")),
            Some(Choice::System)
        );
    }

    #[test]
    fn following_windows_takes_its_app_theme() {
        assert!(Choice::System.dark(true));
        assert!(!Choice::System.dark(false));
        assert!(Choice::Dark.dark(false));
        assert!(!Choice::Light.dark(true));
    }

    /// A contrast theme goes before what is picked, and what was picked is back once it is off.
    #[test]
    fn a_contrast_theme_goes_before_the_choice() {
        let (name, c) = contrast::KNOWN[0];
        for choice in Choice::ALL {
            for system_dark in [false, true] {
                let (t, title) = wanted(choice, system_dark, Some(c));
                assert!(t.contrast, "{name}, {choice:?}");
                assert_eq!(t.content_bg, c.window);
                assert_eq!(title, system_dark, "the title bar is left to Windows");
                let (t, title) = wanted(choice, system_dark, None);
                let dark = choice.dark(system_dark);
                assert!(std::ptr::eq(t, table(dark)), "{choice:?}");
                assert_eq!(title, dark);
            }
        }
    }

    #[test]
    fn the_title_bar_is_set_again_when_windows_drew_it_in_the_other_theme() {
        // A light app on a dark Windows: Windows drew the title bar dark after the app set it.
        assert!(title_bar_stale(false, false, Some(true)));
        assert!(title_bar_stale(true, false, Some(false)));
        // Drawn as the app wants: nothing to do, until the theme changes.
        assert!(!title_bar_stale(false, false, Some(false)));
        assert!(!title_bar_stale(true, false, Some(true)));
        assert!(title_bar_stale(true, true, Some(true)));
        // Windows 7 and 8 can't say: set on a change only, never on every frame.
        assert!(title_bar_stale(false, true, None));
        assert!(!title_bar_stale(false, false, None));
        assert!(!title_bar_stale(true, false, None));
    }

    #[test]
    fn dark_text_is_readable_on_what_it_is_drawn_on() {
        let t = &DARK;
        // Text people read: at least 4.5:1 (WCAG AA).
        let text = [
            ("header title", t.header_title, t.header_bg),
            ("header lines", t.header_sub, t.header_bg),
            ("update link", t.link, t.header_bg),
            ("sidebar label", t.sidebar_label, t.sidebar_bg),
            ("sidebar label, hovered", t.sidebar_label, t.sidebar_hover),
            ("sidebar label, selected", t.sidebar_label, t.sidebar_sel),
            ("heading", t.text, t.content_bg),
            ("tab", t.tab_text, t.left_bg),
            ("tab, off", t.tab_text, t.tab_off),
            ("group", t.group_text, t.left_bg),
            ("item, ticked", t.item_on, t.left_bg),
            ("item, unticked", t.item_off, t.left_bg),
            ("item, selected", t.select_text, t.select),
            ("sub-list", t.subnav_text, t.left_bg),
            ("sub-list, selected", t.subnav_text, t.subnav_sel),
            ("sub-list, hovered", t.subnav_text, t.subnav_hover),
            ("results panel", t.panel_text, t.content_bg),
            ("results panel, dim", t.panel_dim, t.content_bg),
            ("action button", t.action_text, t.action),
            ("cross of a box", t.close_text, t.close),
            ("button", t.text, t.button_bg),
            ("button, hovered", t.text, t.button_hover_bg),
            ("System Info label", t.panel_dim, t.content_bg),
            ("System Info label, hovered", t.panel_dim, t.left_bg),
            ("System Info value, hovered", t.panel_text, t.left_bg),
            ("System Info link", t.group_text, t.content_bg),
            ("System Info section heading", t.text, t.left_bg),
            ("System Info chip", t.text, t.left_bg),
            ("System Info chip, on", t.text, t.tint),
            ("System Info selected text", t.panel_text, t.text_select),
            ("System Info missing value", t.panel_dim, t.content_bg),
            ("System Info missing value, hovered", t.panel_dim, t.left_bg),
            ("System Info chip, off", t.panel_dim, t.content_bg),
            ("System Info copied note", t.panel_dim, t.content_bg),
        ];
        for (what, fg, bg) in text {
            let r = contrast(fg, bg);
            assert!(r >= 4.5, "{what}: {r:.2}:1");
        }
        // Hints, disabled controls and the marks of controls: 3:1.
        let marks = [
            ("hint", t.text_dim, t.content_bg),
            ("disabled button", t.action_off_text, t.action_off_bg),
            ("disabled flat button", t.button_off_text, t.button_off_bg),
            ("check box border", t.box_border, t.left_bg),
            ("tick", t.tick, t.box_fill),
            ("scroll bar arrow", t.arrow, t.track),
            ("System Info explanation mark", t.text_dim, t.content_bg),
            (
                "System Info explanation mark, hovered",
                t.text_dim,
                t.left_bg,
            ),
        ];
        for (what, fg, bg) in marks {
            let r = contrast(fg, bg);
            assert!(r >= 3.0, "{what}: {r:.2}:1");
        }
        // The scroll bar's thumb on its track: 2:1 (the reference's light one has 1.3:1).
        let r = contrast(t.thumb, t.track);
        assert!(r >= 2.0, "scroll bar thumb: {r:.2}:1");
    }

    /// The lists' states (#112, #111), in both themes, with our own colours: text reads at 4.5:1
    /// selected (the one exception: white on the light theme's selection blue, Windows' own
    /// colour measured from the reference, 4.499:1), in the context menu, hovered, and in a
    /// header lit, held or sorted; a hovered row's text whose measured colour reads below 4.5:1
    /// at rest must read at least as well hovered. The scroll bar's lit and held arrows read at
    /// 3:1, its thumbs at 2:1, a header's sort chevron at 3:1.
    #[test]
    fn list_states_are_readable_in_both_themes() {
        for (name, t) in [("light", &LIGHT), ("dark", &DARK)] {
            let selected = if name == "light" { 4.49 } else { 4.5 };
            for (what, fg, bg, min) in [
                ("selected", t.select_text, t.select, selected),
                (
                    "selected, keys elsewhere",
                    t.select_off_text,
                    t.select_off,
                    4.5,
                ),
                ("menu item", t.text, t.content_bg, 4.5),
                ("menu shortcut", t.panel_dim, t.content_bg, 4.5),
                ("menu item, lit", t.select_text, t.select, selected),
            ] {
                let r = contrast(fg, bg);
                assert!(r >= min, "{name} {what}: {r:.3}:1");
            }
            for (what, fg, rest) in [
                ("item, ticked", t.item_on, t.left_bg),
                ("item, unticked", t.item_off, t.left_bg),
                ("group", t.group_text, t.left_bg),
                ("result", t.panel_text, t.content_bg),
                ("result, dim", t.panel_dim, t.content_bg),
            ] {
                let r = contrast(fg, t.row_hover);
                let want = contrast(fg, rest).min(4.5);
                assert!(r >= want, "{name} {what}, hovered: {r:.3}:1 < {want:.3}:1");
            }
            for (what, fg, bg, min) in [
                ("arrow, hovered", t.arrow, t.arrow_hot_bg, 3.0),
                ("arrow, held", t.arrow_press, t.arrow_press_bg, 3.0),
                ("thumb, hovered", t.thumb_hot, t.track, 2.0),
                ("thumb, held", t.thumb_press, t.track, 2.0),
                // #111: the column headers' titles and the sort chevron on each state.
                ("header title, hovered", t.panel_text, t.header_hot, 4.5),
                ("header title, held", t.panel_text, t.header_press, 4.5),
                ("header title, sorted", t.panel_text, t.header_sorted, 4.5),
                ("Tools header title, hovered", t.text, t.header_hot, 4.5),
                ("Tools header title, held", t.text, t.header_press, 4.5),
                ("Tools header title, sorted", t.text, t.header_sorted, 4.5),
                ("sort chevron, sorted", t.sort_arrow, t.header_sorted, 3.0),
                ("sort chevron, hovered", t.sort_arrow, t.header_hot, 3.0),
                ("sort chevron, held", t.sort_arrow, t.header_press, 3.0),
            ] {
                let r = contrast(fg, bg);
                assert!(r >= min, "{name} {what}: {r:.2}:1");
            }
        }
    }

    /// A hovered row stands out on the tree's grey and on the results' white, in both themes: its
    /// edge at 1.5:1 to either (the fill alone can't, being kept light for the text on it).
    #[test]
    fn a_hovered_row_stands_out_on_grey_and_white() {
        for (name, t) in [("light", &LIGHT), ("dark", &DARK)] {
            for (what, bg) in [("tree", t.left_bg), ("results", t.content_bg)] {
                let r = contrast(t.row_hover_border, bg);
                assert!(r >= 1.5, "{name} {what}: hover edge {r:.2}:1");
                assert_ne!(t.row_hover, bg, "{name} {what}: hover fill");
            }
        }
    }

    /// The bottom bar's link and the line beside it, in both themes: text at 4.5:1 in every state
    /// people act on or read news in. While a check runs the link is dimmed as an unavailable
    /// control, and needs 3:1. Each state looks unlike the link at rest.
    #[test]
    fn the_update_link_is_readable_in_every_state() {
        for (name, t) in [("light", &LIGHT), ("dark", &DARK)] {
            for (what, fg, bg, min) in [
                ("at rest", t.link, t.header_bg, 4.5),
                ("hovered", t.link_hover, t.header_bg, 4.5),
                ("held", t.link_press, t.link_press_bg, 4.5),
                ("checking", t.link_busy, t.header_bg, 3.0),
                ("note", t.bar_note, t.header_bg, 4.5),
            ] {
                let r = contrast(fg, bg);
                assert!(r >= min, "{name} link, {what}: {r:.2}:1");
            }
            assert_ne!(t.link_hover, t.link, "{name}: hovered");
            assert_ne!(t.link_busy, t.link, "{name}: checking");
            let held = (t.link_press, t.link_press_bg);
            assert_ne!(held, (t.link_hover, t.header_bg), "{name}: held");
        }
    }

    #[test]
    fn system_info_light_text_is_readable() {
        let t = &LIGHT;
        for (what, fg, bg, min) in [
            ("label", t.panel_dim, t.content_bg, 4.5),
            ("label, hovered", t.panel_dim, t.left_bg, 4.5),
            ("value", t.panel_text, t.content_bg, 4.5),
            ("value, hovered", t.panel_text, t.left_bg, 4.5),
            ("link", t.group_text, t.content_bg, 4.5),
            ("section heading", t.text, t.left_bg, 4.5),
            ("chip, on", t.text, t.tint, 4.5),
            ("selected text", t.panel_text, t.text_select, 4.5),
            ("missing value", t.panel_dim, t.content_bg, 4.5),
            ("missing value, hovered", t.panel_dim, t.left_bg, 4.5),
            ("chip, off", t.panel_dim, t.content_bg, 4.5),
            ("copied note", t.panel_dim, t.content_bg, 4.5),
            // Marks: the explanation's "i" and the copy button, 3:1.
            ("explanation mark", t.text_dim, t.content_bg, 3.0),
            ("explanation mark, hovered", t.text_dim, t.left_bg, 3.0),
        ] {
            let r = contrast(fg, bg);
            assert!(r >= min, "{what}: {r:.2}:1");
        }
    }

    #[test]
    fn table_rules_show_and_stay_fainter_than_borders() {
        for (name, t) in [("light", &LIGHT), ("dark", &DARK)] {
            for bg in [t.content_bg, t.left_bg] {
                let rule = contrast(t.table_rule, bg);
                let border = contrast(t.border, bg);
                assert!(rule >= 1.1, "{name}: the rule doesn't show ({rule:.2}:1)");
                assert!(
                    rule < border,
                    "{name}: the rule is no fainter than a border"
                );
            }
        }
    }
}
