//! The main window: header band, left sidebar, bottom bar, and the selected section's content.
//! Every position is the measured one (metrics.rs), in pixels from the client area's top-left.

use egui::{Pos2, Rect, Ui, pos2, vec2};

use crate::bottom_bar::{self, UpdateCheck};
use crate::metrics as m;
use crate::nav::Section;
use crate::navlist::NavList;
use crate::pages;
use crate::text::{self, TITLE, UI};
use crate::theme;

pub struct App {
    pub section: Section,
    /// The selected sub-page of each section (index into `Section::pages()`), by section order.
    pub page: [usize; Section::ALL.len()],
    pub sys: (String, String),
    pub state: pages::PageState,
    /// The header's logo, uploaded on the first frame.
    logo: Option<egui::TextureHandle>,
    /// Whether Windows' apps are dark, read at start and again when Windows' theme changes.
    system_dark: bool,
    /// Windows' theme as the window last reported it (it reports a change of the app theme).
    seen_system: Option<egui::Theme>,
    /// The theme the window and its title bar were last set to.
    applied: Option<bool>,
    /// The crash report offered at this start (crashui.rs), until the person closes it.
    pub crash_report: Option<crate::crashui::Offer>,
    /// The version the header and the bottom bar show ([`version_line`]).
    version: String,
    /// The bottom bar's update check.
    updates: UpdateCheck,
    /// The settings kept between runs, and the bar above the page.
    prefs: crate::prefs::Prefs,
}

/// The running version as people read it, with the build's bitness: `v0.1.0 (64-bit)`, or
/// `v0.2.0-pre.1 (32-bit)`. One source (mcl-version) for every place that shows it, so the header
/// and the bottom bar always agree.
pub fn version_line() -> String {
    let bits = if cfg!(target_pointer_width = "64") {
        "64-bit"
    } else {
        "32-bit"
    };
    format!("v{} ({bits})", mcl_version::Version::current().display())
}

/// Debug builds: each change of section in the log, with its cause (the command line, a click,
/// the keyboard; a second launch's `/show` logs its own line), so a test copy found on another
/// section than it was started on can be explained.
fn log_section(s: Section, cause: &str) {
    if cfg!(debug_assertions) {
        tracing::info!("section {} ({cause})", s.id());
    }
}

impl App {
    pub fn new(start: Option<(Section, Option<String>)>, choice: theme::Choice) -> App {
        let mut app = App {
            section: Section::Health,
            page: [0; Section::ALL.len()],
            sys: system_lines(),
            state: pages::PageState::default(),
            logo: None,
            system_dark: system_dark(),
            seen_system: None,
            applied: None,
            crash_report: None,
            version: version_line(),
            updates: UpdateCheck::default(),
            prefs: crate::prefs::Prefs::default(),
        };
        app.state.theme = choice;
        let cause = if start.is_some() {
            "the command line or the last run"
        } else {
            "the default"
        };
        if let Some((s, page)) = start {
            app.select(s, page.as_deref());
        }
        log_section(app.section, cause);
        app
    }

    /// Keep the theme, the section and Custom Clean's ticks in `prefs` from now on: what the person
    /// picks and where they go, not what this run started with. The ticks saved before are used.
    pub fn keep_in(&mut self, mut prefs: crate::prefs::Prefs) {
        prefs.begin(self.section_id());
        self.state.custom.use_saved(prefs.ticks());
        self.prefs = prefs;
    }

    /// Say `text` above the page: another version was started while this one is open.
    pub fn say_other_version(&mut self, text: String) {
        self.prefs.bar.put_first(crate::notice::Notice {
            about: crate::notice::About::OtherVersion,
            text,
            hint: None,
            act: None,
        });
    }

    /// What the bar above the page has to say, the first one first.
    #[cfg(test)]
    pub fn said(&self) -> Vec<String> {
        let waiting = self.prefs.bar.waiting();
        waiting.into_iter().map(|n| n.text.clone()).collect()
    }

    /// Show section `s`, on its sub-page `page` when it has one of that id (`--section`, a second
    /// launch's `/show`).
    pub fn select(&mut self, s: Section, page: Option<&str>) {
        self.section = s;
        if let Some(id) = page
            && let Some(i) = s.pages().iter().position(|p| p.id == id)
        {
            self.page[s as usize] = i;
        }
    }

    /// Picks the theme for this frame: the user's choice, or Windows' app theme (read again when
    /// the window reports that Windows' theme changed). On a change, the window's title bar follows.
    fn apply_theme(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        let seen = ctx.system_theme();
        if seen != self.seen_system {
            self.seen_system = seen;
            self.system_dark = system_dark();
            // Windows' change may have redrawn the title bar in its own theme: set ours again.
            self.applied = None;
        }
        let dark = self.state.theme.dark(self.system_dark);
        let changed = self.applied != Some(dark);
        if changed {
            self.applied = Some(dark);
            // egui's own visuals stay light (lib.rs): the app draws every pixel from theme.rs,
            // and egui's dark visuals would change how it shades the edges of small circles.
            theme::set(dark);
            // The title bar: winit's window theme (it themes the window as Windows' app mode at
            // start and at every change of it, and would win over the DWM attribute alone), then
            // the DWM attribute below. Neither activates the window.
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark {
                egui::SystemTheme::Dark
            } else {
                egui::SystemTheme::Light
            }));
        }
        // The DWM attribute, on a change and again whenever Windows has drawn the title bar in
        // its own theme since (theme::title_bar_stale). Windows 7 and 8 have no dark title bar:
        // there the attribute can't be read back, and is only set on a change, which they ignore.
        #[cfg(windows)]
        let drawn = crate::win32::title_bar_dark(frame);
        #[cfg(not(windows))]
        let (drawn, _) = (None, frame);
        if theme::title_bar_stale(dark, changed, drawn) {
            #[cfg(windows)]
            crate::win32::title_bar(frame, dark);
        }
    }

    fn header(&mut self, ui: &Ui, o: Pos2, w: f32) {
        let t = theme::get();
        let r = Rect::from_min_size(o, vec2(w, m::HEADER_H));
        ui.painter().rect_filled(r, 0.0, t.header_bg);
        // The logo, drawn 1:1 (a 50 px image built for this spot by tools/icon/build_icon.py).
        let logo = self.logo.get_or_insert_with(|| {
            let im = image::load_from_memory(include_bytes!("../assets/icons/app/header-50.png"))
                .expect("the bundled logo is a valid PNG")
                .to_rgba8();
            let size = [im.width() as usize, im.height() as usize];
            let img = egui::ColorImage::from_rgba_unmultiplied(size, im.as_raw());
            ui.ctx()
                .load_texture("logo", img, egui::TextureOptions::NEAREST)
        });
        let at = Rect::from_min_size(o + vec2(m::LOGO.0, m::LOGO.1), vec2(m::LOGO.2, m::LOGO.2));
        let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(logo.id(), at, uv, egui::Color32::WHITE);
        let bg = t.header_bg;
        text::draw(
            ui,
            o + vec2(m::TITLE_POS.0, m::TITLE_POS.1),
            "Mister Cleaner",
            TITLE,
            t.header_title,
            bg,
        );
        text::draw(
            ui,
            o + vec2(m::VERSION_POS.0, m::VERSION_POS.1),
            &self.version,
            UI,
            t.header_sub,
            bg,
        );
        let right = o.x + w - m::SYS_RIGHT_MARGIN;
        text::draw_right(
            ui,
            right,
            o.y + m::SYS_TOP.0,
            &self.sys.0,
            UI,
            t.header_sub,
            bg,
        );
        text::draw_right(
            ui,
            right,
            o.y + m::SYS_TOP.1,
            &self.sys.1,
            UI,
            t.header_sub,
            bg,
        );
    }

    fn sidebar(&mut self, ui: &mut Ui, o: Pos2, h: f32) {
        let side = Rect::from_min_size(
            o + vec2(0.0, m::HEADER_H),
            vec2(m::SIDEBAR_W, h - m::HEADER_H),
        );
        let t = theme::get();
        ui.painter().rect_filled(side, 0.0, t.sidebar_bg);
        let n = Section::ALL.len();
        let sel_i = Section::ALL.iter().position(|s| *s == self.section);
        let nav = NavList::new(ui, "Sections", n, side);
        for (i, s) in Section::ALL.into_iter().enumerate() {
            let top = m::sidebar_item(i);
            let item = Rect::from_min_size(
                o + vec2(1.0, top),
                vec2(m::SIDEBAR_W - 1.0, m::SIDEBAR_PITCH),
            );
            let resp = nav.place(ui.scope_id().with(("side", s.id())), item);
            if resp.clicked() {
                // A press of Enter or Space on the focused item clicks it too.
                let by_pointer = ui.input(|i| i.pointer.any_click());
                log_section(
                    s,
                    if by_pointer {
                        "a click"
                    } else {
                        "the keyboard"
                    },
                );
                self.section = s;
            }
            let sel = self.section == s;
            nav.tell(&resp, i, s.label(), sel);
            let bg = if sel {
                t.sidebar_sel
            } else if resp.hovered() {
                t.sidebar_hover
            } else {
                t.sidebar_bg
            };
            let p = ui.painter();
            if sel {
                p.rect_filled(item.with_max_y(item.max.y + 1.0), 0.0, bg);
            } else {
                if bg != t.sidebar_bg {
                    p.rect_filled(item, 0.0, bg);
                }
                // Its separator, unless the item above is selected and covers it.
                if i == 0 || sel_i != Some(i - 1) {
                    p.rect_filled(
                        Rect::from_min_size(item.min, vec2(item.width(), 1.0)),
                        0.0,
                        t.sidebar_sep,
                    );
                }
                if i == n - 1 {
                    p.rect_filled(
                        Rect::from_min_size(item.left_bottom(), vec2(item.width(), 1.0)),
                        0.0,
                        t.sidebar_sep,
                    );
                }
            }
            let (icon_cy, label_top) = m::sidebar_glyphs(i);
            let d = if sel { m::SIDEBAR_SEL_SHIFT } else { 0.0 };
            let icon = Rect::from_center_size(
                o + vec2(m::SIDEBAR_ICON_CX + d, top + icon_cy + d),
                vec2(32.0, 32.0),
            );
            crate::icons::draw(ui, crate::icons::section(s), icon, t.icons.sidebar);
            text::draw_centered(
                ui,
                o.x + m::SIDEBAR_CX + d,
                o.y + top + label_top + d,
                s.label(),
                UI,
                t.sidebar_label,
                bg,
            );
            nav.mark(&resp, item.shrink(4.0), t.sidebar_label);
        }
    }
}

/// How long the closing window waits for a change at work.
pub const OWN_CHANGES_AT_THE_END: std::time::Duration = std::time::Duration::from_secs(5);

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.apply_theme(ui.ctx(), frame);
        self.window(ui);
        copy_requests(ui.ctx());
        #[cfg(windows)]
        crate::crash::state(
            &self.section_id(),
            self.crash_report.is_some(),
            ui.ctx().pixels_per_point(),
        );
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.prefs.finish();
        // A change at work is finished or stopped cleanly; what is cut is settled at the next start.
        crate::own_changes::finish(OWN_CHANGES_AT_THE_END);
    }
}

#[cfg(test)]
impl App {
    /// The sections' list and the open section's list of pages, as the window has them (navlist.rs).
    pub fn nav_lists(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        self.sidebar(ui, full.min, full.height());
        let beside = Rect::from_min_max(
            pos2(full.min.x + m::SIDEBAR_W, full.min.y + m::HEADER_H),
            full.max,
        );
        let page = &mut self.page[self.section as usize];
        if let (Some(new), _) = pages::subnav(ui, beside, self.section, *page) {
            *page = new;
        }
    }
}

impl App {
    /// The window's content: header, sidebar, the open section, bottom bar, and the crash report
    /// when one is offered.
    fn window(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        let o = full.min;
        let content = Rect::from_min_max(
            pos2(o.x + m::SIDEBAR_W, o.y + m::HEADER_H),
            pos2(full.max.x, full.max.y - m::BOTTOM_H),
        );
        let bottom = Rect::from_min_max(pos2(content.min.x, content.max.y), full.max);
        ui.painter()
            .rect_filled(content, 0.0, theme::get().content_bg);
        self.header(ui, o, full.width());
        self.sidebar(ui, o, full.height());
        let (content, asked) = self.prefs.bar.show(ui, content);
        if let Some(asked) = asked {
            self.prefs.asked(asked);
            ui.ctx().request_repaint();
        }
        let s = self.section;
        let idx = self.page[s as usize];
        self.state.kept = self.prefs.kept();
        if let Some(new) = pages::show(ui, content, s, idx, &mut self.state) {
            self.page[s as usize] = new;
        }
        if let Some(ticks) = self.state.custom.ticks_to_save() {
            self.prefs.keep_ticks(ticks);
        }
        self.prefs
            .keep(self.state.picked.take(), &self.section_id());
        // After the page: Tab reaches the bar last, as it is read.
        bottom_bar::show(ui, bottom, theme::get(), &self.version, &mut self.updates);
        if let Some(offer) = &mut self.crash_report {
            offer.poll();
            if let Some(effect) = crate::crashui::show(ui, full, offer) {
                self.run(ui.ctx(), effect);
            }
        }
    }

    /// The open section's id for the crash report and the settings, with its sub-page's
    /// ("tools/startup").
    pub(crate) fn section_id(&self) -> String {
        let s = self.section;
        match s.pages().get(self.page[s as usize]) {
            Some(p) => format!("{}/{}", s.id(), p.id),
            None => s.id().to_owned(),
        }
    }

    /// What the person asked of the crash report window: the browser, the clipboard, Explorer,
    /// or closing it. Nothing is sent by Mister Cleaner itself.
    fn run(&mut self, ctx: &egui::Context, effect: crate::crashui::Effect) {
        use crate::crashui::{Effect, Opened};
        let (what, target) = match effect {
            Effect::Close => {
                self.crash_report = None;
                return;
            }
            Effect::Copy(text) => {
                #[cfg(windows)]
                if !crate::win32::copy_text(&text) {
                    tracing::warn!("crash report: the clipboard was busy; nothing copied");
                }
                #[cfg(not(windows))]
                let _ = text;
                return;
            }
            Effect::OpenUrl(url) => (Opened::Link, std::ffi::OsString::from(url)),
            Effect::OpenFolder(dir) => (Opened::Folder, dir.into_os_string()),
        };
        // The desktop's shell opens it, on a thread of its own: the window never waits for
        // Explorer. Its answer comes back to the window (crashui.rs, Offer::poll).
        let (answer, answered) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("crash report: open".into())
            .spawn(move || {
                let opened = open_as_desktop(what, &target);
                let _ = answer.send(opened);
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!("crash report: no thread to open {what:?} ({e})");
        }
        // A thread that didn't start dropped its sender: the window reads that as not opened.
        if let Some(offer) = &mut self.crash_report {
            offer.opening(what, answered);
        }
    }
}

/// Open the crash report's link or folder as the desktop's user (win32.rs); true when the
/// desktop's shell took it.
fn open_as_desktop(what: crate::crashui::Opened, target: &std::ffi::OsStr) -> bool {
    #[cfg(windows)]
    match crate::win32::open_as_desktop(target) {
        Ok(()) => {
            tracing::info!("crash report: {what:?} opened by the desktop");
            true
        }
        Err(e) => {
            tracing::warn!("crash report: {what:?} not opened ({e})");
            false
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (what, target);
        false
    }
}

/// Text egui asked to copy this frame (Ctrl+C in a selectable text, the crash report's), put on
/// the clipboard by Windows: egui's own clipboard isn't built in.
fn copy_requests(ctx: &egui::Context) {
    ctx.output_mut(|o| {
        o.commands.retain(|c| match c {
            egui::OutputCommand::CopyText(text) => {
                #[cfg(windows)]
                crate::win32::copy_text(text);
                #[cfg(not(windows))]
                let _ = text;
                false
            }
            _ => true,
        })
    });
}

/// Whether Windows' apps are dark (light where Windows has no such setting).
#[cfg(windows)]
pub fn system_dark() -> bool {
    crate::win32::apps_use_dark_theme()
}

#[cfg(not(windows))]
pub fn system_dark() -> bool {
    false
}

#[cfg(windows)]
fn system_lines() -> (String, String) {
    crate::win32::system_lines()
}

#[cfg(not(windows))]
fn system_lines() -> (String, String) {
    // Not built for other systems yet: Mister Cleaner is Windows-only for now.
    (String::new(), String::new())
}

#[cfg(test)]
mod settings_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_line_is_mcl_versions_with_the_builds_bitness() {
        // Told by the size of a pointer, not by the code's own test: a 32-bit build that says
        // 64-bit fails here (CI runs these tests in a 32-bit build too).
        let bits = match std::mem::size_of::<usize>() {
            8 => "(64-bit)",
            4 => "(32-bit)",
            n => panic!("a {n}-byte pointer"),
        };
        assert_eq!(
            version_line(),
            format!("v{} {bits}", mcl_version::VERSION),
            "the version line"
        );
    }

    #[test]
    fn a_new_window_shows_the_version_line() {
        let app = App::new(None, theme::Choice::Light);
        assert_eq!(app.version, version_line(), "the window's version");
    }

    /// The strings one frame of the header and the bottom bar draws, in a window of the default
    /// size, as `ui` lays them out.
    fn drawn(app: &mut App) -> Vec<text::Seen> {
        let ctx = egui::Context::default();
        let size = vec2(m::CLIENT_W, m::CLIENT_H);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            ..Default::default()
        };
        text::take_drawn();
        let mut out = ctx.run_ui(input, |ui| {
            app.header(ui, Pos2::ZERO, size.x);
            let bar = Rect::from_min_max(pos2(m::SIDEBAR_W, size.y - m::BOTTOM_H), size.to_pos2());
            // The light theme by name: other tests may switch the process-wide one.
            bottom_bar::show(ui, bar, &theme::LIGHT, &app.version, &mut app.updates);
        });
        // No renderer takes the frame's textures (the texts' and the logo's): let them go.
        out.textures_delta.clear();
        text::take_drawn()
    }

    #[test]
    fn the_header_and_the_bottom_bar_draw_the_windows_version() {
        let mut app = App::new(None, theme::Choice::Light);
        // Not this build's: what is drawn has to come from the window's version.
        app.version = "v9.8.7-pre.6 (32-bit)".to_owned();
        let texts = drawn(&mut app);
        let bar_top = m::CLIENT_H - m::BOTTOM_H;
        let header: Vec<&str> = texts
            .iter()
            .filter(|d| d.pos.y < m::HEADER_H)
            .map(|d| d.text.as_str())
            .collect();
        let bar: Vec<&text::Seen> = texts.iter().filter(|d| d.pos.y >= bar_top).collect();
        let bar_texts: Vec<&str> = bar.iter().map(|d| d.text.as_str()).collect();
        assert!(
            header.contains(&"v9.8.7-pre.6 (32-bit)"),
            "the header draws {header:?}"
        );
        assert_eq!(
            bar_texts,
            ["v9.8.7-pre.6 (32-bit) · ", "Check for updates"],
            "the bottom bar draws"
        );
        // The version is plain dim text; only Check for updates is underlined, in the link's
        // colour. The version ends left of the link, on its line.
        let t = &theme::LIGHT;
        assert_eq!((bar[0].style, bar[0].fg), (UI, t.header_sub), "the version");
        assert_eq!((bar[1].style, bar[1].fg), (text::LINK, t.link), "the link");
        assert_eq!(bar[0].pos.y, bar[1].pos.y, "one line");
        assert!(bar[0].pos.x < bar[1].pos.x, "the version left of the link");
    }

    /// Someone reading through the window with a screen reader meets the sections first, then the
    /// open section's list of pages, the page and the bottom bar: the order on screen and of Tab.
    #[test]
    fn a_reader_finds_the_window_in_the_order_it_shows() {
        use egui::accesskit::{Node, NodeId, Role};
        let mut app = App::new(Some((Section::Options, None)), theme::Choice::Light);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut frame = || {
            let size = vec2(m::CLIENT_W, m::CLIENT_H);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.window(ui));
            out.textures_delta.clear();
            out.platform_output.accesskit_update.expect("a tree")
        };
        frame();
        let update = frame();
        let nodes: std::collections::HashMap<NodeId, Node> = update.nodes.into_iter().collect();
        // Every node in the order it is read: each before what is in it.
        let mut read: Vec<(Role, String)> = Vec::new();
        let mut next = vec![update.tree.expect("the tree's root").root];
        while let Some(id) = next.pop() {
            let node = &nodes[&id];
            let name = node.label().or(node.value()).unwrap_or_default();
            read.push((node.role(), name.to_owned()));
            next.extend(node.children().iter().rev());
        }
        let at = |role: Role, name: Option<&str>| {
            let found = |(r, n): &(Role, String)| *r == role && name.is_none_or(|name| n == name);
            let at = read.iter().position(found);
            at.unwrap_or_else(|| panic!("no {role:?} {name:?} in {read:?}"))
        };
        let order = [
            at(Role::TabList, Some("Sections")),
            at(Role::TabList, Some("Options")),
            at(Role::RadioButton, None),
            at(Role::Link, Some("Check for updates")),
        ];
        assert!(order.is_sorted(), "{order:?} in {read:?}");
    }

    /// All of AccessKit comes from one commit of the fork, one version of each crate: the published Windows part
    /// ends the program when UI Automation refuses an event, as an older Windows' does (#345). An update that moves
    /// past the patch would bring that back without a word. Cargo.toml says when the patch can go.
    #[test]
    fn accesskit_comes_from_the_fork() {
        let lock = include_str!("../../../Cargo.lock");
        let of = |package: &str, key: &str| {
            let line = package.lines().find_map(|l| l.strip_prefix(key));
            line.unwrap_or_default().trim_matches('"').to_owned()
        };
        let all = lock.split("[[package]]");
        let all = all.map(|p| (of(p, "name = "), of(p, "source = ")));
        let (mut names, sources): (Vec<_>, Vec<_>) = all
            .filter(|(name, _)| name.starts_with("accesskit"))
            .unzip();
        assert!(names.iter().any(|n| n == "accesskit_windows"), "{names:?}");
        let fork = "git+https://github.com/anefzaoui/accesskit.git?rev=";
        assert!(sources[0].starts_with(fork), "{sources:?}");
        assert!(sources.iter().all(|s| *s == sources[0]), "{sources:?}");
        let many = names.len();
        names.dedup();
        assert_eq!(names.len(), many, "two versions of one: {names:?}");
    }

    /// Under an open question the menu on the left, the page and the bottom bar are off to a screen reader,
    /// and its presses there do nothing; after it they work.
    #[test]
    fn a_reader_cant_leave_the_page_under_a_question() {
        use crate::pages::dialog::{self, Dialog, Plain};
        use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeId};
        let mut app = App::new(Some((Section::Options, None)), theme::Choice::Light);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let frame = |app: &mut App, asks: bool, target: Option<NodeId>| {
            let click = |target_node| {
                egui::Event::AccessKitActionRequest(ActionRequest {
                    action: Action::Click,
                    target_tree: TreeId::ROOT,
                    target_node,
                    data: None,
                })
            };
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    vec2(m::CLIENT_W, m::CLIENT_H),
                )),
                events: target.map(click).into_iter().collect(),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                app.window(ui);
                if asks {
                    let d = Dialog {
                        id: egui::Id::unique("a-question"),
                        title: "Turn off Example?",
                        description: "",
                        button: "Turn off",
                        on: true,
                    };
                    dialog::show(ui, &d, &mut 0.0, &mut Plain(&["Words.".to_string()]));
                }
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.expect("a tree").nodes
        };
        frame(&mut app, true, None);
        let nodes = frame(&mut app, true, None);
        let menu = |n: &&(NodeId, egui::accesskit::Node)| {
            n.1.role() == Role::Tab && n.1.label() == Some(Section::Tools.label())
        };
        let (tools, node) = nodes.iter().find(menu).expect("Tools in the menu");
        assert!(node.is_disabled());
        let on: Vec<_> = nodes
            .iter()
            .filter(|(_, n)| n.supports_action(Action::Click) && !n.is_disabled())
            .filter_map(|(_, n)| n.label())
            .collect();
        assert!(on.contains(&"Turn off") && on.contains(&"Cancel"), "{on:?}");
        assert!(
            on.iter()
                .all(|n| ["Turn off", "Cancel", "Close", "Turn off Example?"].contains(n)),
            "{on:?}"
        );
        frame(&mut app, true, Some(*tools));
        assert_eq!(app.section, Section::Options);
        for _ in 0..2 {
            let nodes = frame(&mut app, false, None);
            let node = nodes.iter().find(menu).expect("Tools in the menu");
            assert!(!node.1.is_disabled());
        }
        frame(&mut app, false, Some(*tools));
        assert_eq!(app.section, Section::Tools);
    }

    /// Tab goes through the sidebar, then the page, then the bottom bar's link, once each round.
    #[test]
    fn tab_reaches_the_update_link_after_the_sidebar_and_the_page() {
        let (section, page) = (Section::Options, None);
        let mut app = App::new(Some((section, page)), theme::Choice::Light);
        let ctx = egui::Context::default();
        let mut frame = |events: Vec<egui::Event>| {
            let size = vec2(m::CLIENT_W, m::CLIENT_H);
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.window(ui));
            out.textures_delta.clear();
            ctx.memory(|m| m.focused())
        };
        frame(vec![]);
        let link = Some(bottom_bar::link_id());
        let mut order = Vec::new();
        for _ in 0..200 {
            frame(vec![egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
            let focused = frame(vec![]);
            if focused.is_some() && order.first() == Some(&focused) {
                break;
            }
            order.push(focused);
        }
        let at = order.iter().position(|f| *f == link);
        let at = at.expect("Tab never reaches the link");
        let stops = order.iter().filter(|f| f.is_some()).count();
        assert!(at > Section::ALL.len(), "before the page: {order:?}");
        assert_eq!(at, stops - 1, "not last: {order:?}");
        assert_eq!(order.iter().filter(|f| **f == link).count(), 1);
    }
}
