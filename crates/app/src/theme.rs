//! Every colour of the window, in one table per theme. [`LIGHT`] holds the measured colours of the
//! reference screens (docs/spec/; a change is checked side by side, verify skill §3); [`DARK`] is
//! our own palette for the same layout. The window follows Windows' app theme unless the user
//! picks one (Options > Settings, `--theme light|dark|system` or `MCL_THEME`).
//!
//! Text is drawn by GDI on a known background (text.rs): every text call passes the theme's real
//! background under it, so ClearType blends against the right colour in both themes.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::Color32;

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

/// The theme a run starts with: `--theme <id>` on the command line (`args` without the program),
/// else `MCL_THEME`, else following Windows. An unknown id is ignored.
pub fn start_choice(args: &[String], env: Option<&str>) -> Choice {
    let arg = args
        .iter()
        .position(|a| a == "--theme")
        .and_then(|i| args.get(i + 1))
        .and_then(|v| Choice::from_id(v));
    arg.or_else(|| env.and_then(Choice::from_id))
        .unwrap_or_default()
}

/// Our own drawn icons' colours (icons.rs and the lists' group icons).
pub struct Icons {
    pub browser: Color32,
    pub browser_lines: Color32,
    pub folder_tab: Color32,
    pub folder: Color32,
    pub system: Color32,
    pub system_screen: Color32,
    pub system_stand: Color32,
    pub gear: Color32,
    pub registry: Color32,
    pub app: Color32,
    pub app_mark: Color32,
}

/// System Info's look: inset panels in Speccy's style.
pub struct SysInfo {
    pub bg: Color32,
    pub panel: Color32,
    /// The inset border, outside in: one highlight line, then four steps to the panel's colour.
    pub rings: [Color32; 5],
    pub heading: Color32,
    pub value: Color32,
    pub dim: Color32,
    pub hover: Color32,
    /// The parts' icons: their main shade, and the shades inside them.
    pub icon: Color32,
    pub icon_green: Color32,
    pub icon_slot: Color32,
    pub icon_chip: Color32,
    pub icon_screen: Color32,
    pub icon_hub: Color32,
    pub icon_audio: Color32,
    pub icon_port: Color32,
    pub icon_os: [Color32; 4],
}

/// One theme: every colour the window draws with.
pub struct Theme {
    // Header band and bottom bar.
    pub header_bg: Color32,
    pub header_title: Color32,
    pub header_sub: Color32,
    pub link: Color32,
    /// The size grip's dots: each a light dot with a darker one up and left of it.
    pub grip_light: Color32,
    pub grip_dark: Color32,

    // Left sidebar.
    pub sidebar_bg: Color32,
    pub sidebar_sel: Color32,
    pub sidebar_hover: Color32,
    pub sidebar_sep: Color32,
    pub sidebar_label: Color32,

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
    pub subnav_sel: Color32,
    pub subnav_hover: Color32,
    pub subnav_text: Color32,

    // The results panel, the issues list and the action buttons under them.
    pub panel_border: Color32,
    pub panel_text: Color32,
    pub panel_dim: Color32,
    /// The header check box of a list: its border and its bottom line.
    pub header_box_border: Color32,
    pub header_box_bottom: Color32,
    pub action: Color32,
    pub action_hover: Color32,
    pub action_text: Color32,
    pub action_off_bg: Color32,
    pub action_off_text: Color32,

    // Health Check.
    pub health_ring: Color32,

    pub icons: Icons,
    pub sysinfo: SysInfo,
}

/// The measured colours of the reference screens.
pub static LIGHT: Theme = Theme {
    header_bg: rgb(0x4D4D4D),
    header_title: rgb(0xFFFFFF),
    header_sub: rgb(0xB6B6B6),
    link: rgb(0xFFFFFF),
    grip_light: rgb(0x9A9A9A),
    grip_dark: rgb(0x808080),
    sidebar_bg: rgb(0x676767),
    sidebar_sel: rgb(0x3474D0),
    sidebar_hover: rgb(0x747474),
    sidebar_sep: rgb(0x727272),
    sidebar_label: rgb(0xFFFFFF),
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
    subnav_sel: rgb(0xFFFFFF),
    subnav_hover: rgb(0xE8E8E8),
    subnav_text: rgb(0x000000),
    panel_border: rgb(0xE4E4E4),
    panel_text: rgb(0x000000),
    panel_dim: rgb(0x6D6D6D),
    header_box_border: rgb(0xC3C3C3),
    header_box_bottom: rgb(0xCBCBCB),
    action: rgb(0x3474D0),
    action_hover: rgb(0x2B65BB),
    action_text: rgb(0xFFFFFF),
    action_off_bg: rgb(0xD2D2D2),
    action_off_text: rgb(0x363636),
    health_ring: rgb(0xDDE6F4),
    icons: Icons {
        browser: rgb(0x2A8AE0),
        browser_lines: rgb(0xD6ECFF),
        folder_tab: rgb(0xE8B030),
        folder: rgb(0xF6C84C),
        system: rgb(0x3A7BD5),
        system_screen: rgb(0xBFDDFA),
        system_stand: rgb(0x555555),
        gear: rgb(0x707070),
        registry: rgb(0x2E8BD6),
        app: rgb(0x6A5ACD),
        app_mark: rgb(0xFFFFFF),
    },
    // Our own light variant of System Info's panels (the reference has only the dark one).
    sysinfo: SysInfo {
        bg: rgb(0xE8E8E8),
        panel: rgb(0xFBFBFB),
        rings: [
            rgb(0xF8F8F8),
            rgb(0xC4C4C4),
            rgb(0xD4D4D4),
            rgb(0xE4E4E4),
            rgb(0xF2F2F2),
        ],
        heading: rgb(0x1760B8),
        value: rgb(0x1E1E1E),
        dim: rgb(0x6E6E6E),
        hover: rgb(0xE3E3E3),
        icon: rgb(0x6A6A6A),
        icon_green: rgb(0x4FA62E),
        icon_slot: rgb(0x202020),
        icon_chip: rgb(0x303030),
        icon_screen: rgb(0x2E7DC8),
        icon_hub: rgb(0xC8C8C8),
        icon_audio: rgb(0xC89A18),
        icon_port: rgb(0x204020),
        icon_os: [rgb(0xF25022), rgb(0x7FBA00), rgb(0x00A4EF), rgb(0xFFB900)],
    },
};

/// Our own dark palette: the same layout and the same blue for what is selected or pressed.
pub static DARK: Theme = Theme {
    header_bg: rgb(0x1B1B1B),
    header_title: rgb(0xFFFFFF),
    header_sub: rgb(0xA8A8A8),
    link: rgb(0xFFFFFF),
    grip_light: rgb(0x5A5A5A),
    grip_dark: rgb(0x444444),
    sidebar_bg: rgb(0x2D2D2D),
    sidebar_sel: rgb(0x3474D0),
    sidebar_hover: rgb(0x3A3A3A),
    sidebar_sep: rgb(0x383838),
    sidebar_label: rgb(0xFFFFFF),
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
    subnav_sel: rgb(0x1E1E1E),
    subnav_hover: rgb(0x333333),
    subnav_text: rgb(0xE8E8E8),
    panel_border: rgb(0x3A3A3A),
    panel_text: rgb(0xE8E8E8),
    panel_dim: rgb(0x9E9E9E),
    header_box_border: rgb(0x7A7A7A),
    header_box_bottom: rgb(0x808080),
    action: rgb(0x3474D0),
    action_hover: rgb(0x2B65BB),
    action_text: rgb(0xFFFFFF),
    action_off_bg: rgb(0x3A3A3A),
    action_off_text: rgb(0x9A9A9A),
    health_ring: rgb(0x2C3B52),
    icons: Icons {
        browser: rgb(0x2A8AE0),
        browser_lines: rgb(0xD6ECFF),
        folder_tab: rgb(0xE8B030),
        folder: rgb(0xF6C84C),
        system: rgb(0x3A7BD5),
        system_screen: rgb(0xBFDDFA),
        system_stand: rgb(0x8A8A8A),
        gear: rgb(0x9A9A9A),
        registry: rgb(0x2E8BD6),
        app: rgb(0x7B6BDE),
        app_mark: rgb(0xFFFFFF),
    },
    // Speccy-style dark panels, as System Info has shown them from the start.
    sysinfo: SysInfo {
        bg: rgb(0x505050),
        panel: rgb(0x515151),
        rings: [
            rgb(0x646464),
            rgb(0x404040),
            rgb(0x464646),
            rgb(0x4A4A4A),
            rgb(0x4E4E4E),
        ],
        heading: rgb(0x87CEFA),
        value: rgb(0xFFFFFF),
        dim: rgb(0xB0B0B0),
        hover: rgb(0x5C5C5C),
        icon: rgb(0xD8D8D8),
        icon_green: rgb(0x6CC04A),
        icon_slot: rgb(0x202020),
        icon_chip: rgb(0x303030),
        icon_screen: rgb(0x2E7DC8),
        icon_hub: rgb(0x909090),
        icon_audio: rgb(0xD8B030),
        icon_port: rgb(0x204020),
        icon_os: [rgb(0xF25022), rgb(0x7FBA00), rgb(0x00A4EF), rgb(0xFFB900)],
    },
};

/// The window's frame is drawn by one thread; the theme in use is a flag beside it.
static IS_DARK: AtomicBool = AtomicBool::new(false);

/// The theme in use.
pub fn get() -> &'static Theme {
    if IS_DARK.load(Ordering::Relaxed) {
        &DARK
    } else {
        &LIGHT
    }
}

/// Uses the dark theme or the light one from now on.
pub fn set(dark: bool) {
    IS_DARK.store(dark, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn the_start_theme_comes_from_the_command_line_then_the_environment() {
        assert_eq!(start_choice(&args(""), None), Choice::System);
        assert_eq!(start_choice(&args("--theme dark"), None), Choice::Dark);
        assert_eq!(
            start_choice(&args("--section custom --theme LIGHT"), Some("dark")),
            Choice::Light
        );
        assert_eq!(start_choice(&args(""), Some("dark")), Choice::Dark);
        assert_eq!(start_choice(&args("--theme"), Some("light")), Choice::Light);
        assert_eq!(start_choice(&args("--theme blue"), None), Choice::System);
        assert_eq!(start_choice(&args(""), Some("system")), Choice::System);
    }

    #[test]
    fn following_windows_takes_its_app_theme() {
        assert!(Choice::System.dark(true));
        assert!(!Choice::System.dark(false));
        assert!(Choice::Dark.dark(false));
        assert!(!Choice::Light.dark(true));
    }

    /// WCAG's relative luminance and contrast ratio.
    fn contrast(a: Color32, b: Color32) -> f32 {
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

    #[test]
    fn dark_text_is_readable_on_what_it_is_drawn_on() {
        let t = &DARK;
        let s = &t.sysinfo;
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
            ("button", t.text, t.button_bg),
            ("button, hovered", t.text, t.button_hover_bg),
            ("System Info value", s.value, s.panel),
        ];
        for (what, fg, bg) in text {
            let r = contrast(fg, bg);
            assert!(r >= 4.5, "{what}: {r:.2}:1");
        }
        // Hints, disabled controls, headings on Speccy's panels and the marks of controls: 3:1.
        let marks = [
            ("hint", t.text_dim, t.content_bg),
            ("disabled button", t.action_off_text, t.action_off_bg),
            ("disabled flat button", t.text_dim, t.button_off_bg),
            ("check box border", t.box_border, t.left_bg),
            ("tick", t.tick, t.box_fill),
            ("scroll bar arrow", t.arrow, t.track),
            ("System Info heading", s.heading, s.panel),
            ("System Info placeholder", s.dim, s.panel),
        ];
        for (what, fg, bg) in marks {
            let r = contrast(fg, bg);
            assert!(r >= 3.0, "{what}: {r:.2}:1");
        }
        // The scroll bar's thumb on its track: 2:1 (the reference's light one has 1.3:1).
        let r = contrast(t.thumb, t.track);
        assert!(r >= 2.0, "scroll bar thumb: {r:.2}:1");
    }

    #[test]
    fn system_info_light_text_is_readable() {
        let s = &LIGHT.sysinfo;
        for (what, fg, bg, min) in [
            ("heading", s.heading, s.panel, 4.5),
            ("value", s.value, s.panel, 4.5),
            ("placeholder", s.dim, s.panel, 4.5),
            ("heading, hovered", s.heading, s.hover, 4.5),
        ] {
            let r = contrast(fg, bg);
            assert!(r >= min, "{what}: {r:.2}:1");
        }
    }
}
