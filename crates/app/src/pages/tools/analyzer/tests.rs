//! The page run headless with made-up drives and files: its states, its numbers and its keys.

use super::*;
use crate::text::take_drawn;
use egui::{Context, RawInput};

const SIZE: (f32, f32) = (1008.0, 669.0);

/// One frame of the page; the texts it drew.
fn frame(ctx: &Context, st: &mut State, size: (f32, f32), events: Vec<egui::Event>) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    take_drawn();
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(size.0, size.1 - 42.0));
    // As if it had been drawn in the frame before: it doesn't read the drives again.
    st.seen = Some(ctx.cumulative_frame_nr());
    let mut out = ctx.run_ui(input, |ui| analyzer(ui, area, st));
    out.textures_delta.clear();
    take_drawn().into_iter().map(|s| s.text).collect()
}

/// The page in the made-up state `which`.
fn shown(which: &str) -> (Context, State) {
    let (ctx, mut st) = (Context::default(), State::default());
    st.made_up(which);
    (ctx, st)
}

fn has(drawn: &[String], want: &str) {
    assert!(drawn.iter().any(|d| d == want), "{want} in {drawn:?}");
}

/// A click at `p`, in the frames a real one takes.
fn click(ctx: &Context, st: &mut State, p: egui::Pos2) -> Vec<String> {
    let button = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    frame(ctx, st, SIZE, vec![]);
    frame(
        ctx,
        st,
        SIZE,
        vec![egui::Event::PointerMoved(p), button(true)],
    );
    frame(ctx, st, SIZE, vec![button(false)])
}

fn key(key: Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    }
}

/// The tree's rows as text: depth and name.
fn tree_shown(st: &State) -> Vec<(usize, String)> {
    let r = st.found.as_ref().unwrap();
    let view = Folders::new(r, &st.rows, &st.open);
    let name = |row: &tree::Row| view.cell(row.id(), 0);
    st.rows.iter().map(|(row, d)| (*d, name(row))).collect()
}

/// The report's folder named `name`, as a row's id.
fn folder(st: &State, name: &str) -> usize {
    let folders = &st.found.as_ref().unwrap().folders;
    let i = folders.iter().position(|f| f.name == name).unwrap();
    tree::Row::Folder(i as u32).id()
}

#[test]
fn the_first_tab_shows_the_drives_and_the_kinds() {
    let (ctx, mut st) = shown("1");
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    for want in [
        "Windows (C:\\)",
        "476 GB",
        "121 GB",
        "Not known",
        "Holiday (F:\\)",
        "Search",
        "Choose folder...",
        "Delete",
    ] {
        has(&drawn, want);
    }
    for kind in Kind::ALL {
        has(&drawn, kind.label());
    }
    // The first drive is picked.
    assert_eq!(st.picked(), Some("C:\\".into()));
}

#[test]
fn each_state_says_what_happened() {
    for (which, want) in [
        ("searching", "Looking…"),
        (
            "stopped",
            "The search was stopped. Press Search to start it again.",
        ),
        ("unread", "Windows didn't let this folder be read."),
        ("empty", "No file of the kinds ticked was found."),
    ] {
        let (ctx, mut st) = shown(which);
        for tab in [KINDS, FOLDERS] {
            st.tab = tab;
            has(&frame(&ctx, &mut st, SIZE, vec![]), want);
        }
    }
}

/// Every reason shows whole in the narrowest and a larger window, above the last button.
#[test]
fn the_reason_delete_is_off_shows_whole() {
    for size in [SIZE, (1400.0, 900.0)] {
        for which in ["1", "kinds", "folders"] {
            let (ctx, mut st) = shown(which);
            let drawn = frame(&ctx, &mut st, size, vec![]).join(" ");
            assert!(drawn.contains(OFF), "{drawn}");
        }
    }
}

/// The kinds' rows add up to the line above them, and to the root of the tree.
#[test]
fn the_numbers_agree_on_every_tab() {
    let (ctx, mut st) = shown("kinds");
    let r = st.found.as_ref().unwrap();
    let mut all = mcl_disk::Tally::default();
    for t in &r.kinds {
        all.join(*t);
    }
    assert_eq!(all, r.total);
    let on_disk = size_text(all.on_disk);
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    has(&drawn, &on_disk);
    assert!(st.summary().contains(&on_disk), "{}", st.summary());
    st.tab = FOLDERS;
    has(&frame(&ctx, &mut st, SIZE, vec![]), &on_disk);
    // By space on disk, not by size.
    let r = st.found.as_ref().unwrap();
    let on_disk: Vec<u64> = st
        .listed
        .1
        .ids
        .iter()
        .map(|i| r.files[*i].on_disk)
        .collect();
    assert!(on_disk.is_sorted_by(|a, b| a >= b));
}

#[test]
fn what_wasnt_counted_is_said() {
    let (ctx, mut st) = shown("kinds");
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    let line = drawn.iter().find(|d| d.starts_with("Not counted: "));
    let line = line.unwrap_or_else(|| panic!("{drawn:?}"));
    for part in [
        "1 folder that couldn't be read",
        "2 files kept online only",
        "1 link to another place",
    ] {
        assert!(line.contains(part), "{part} in {line}");
    }
}

#[test]
fn picking_a_kind_lists_only_its_files() {
    let (ctx, mut st) = shown("kinds");
    frame(&ctx, &mut st, SIZE, vec![]);
    let all = st.listed.1.ids.len();
    st.kind_rows.list.sel = Selection::one(Kind::Email as usize);
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    let r = st.found.as_ref().unwrap();
    assert!(!st.listed.1.ids.is_empty() && st.listed.1.ids.len() < all);
    assert!(
        st.listed
            .1
            .ids
            .iter()
            .all(|i| r.files[*i].kind == Kind::Email)
    );
    has(&drawn, "2 files of these kinds: Email.");
}

/// Leaving out moves every number, is kept for the next search, and can be taken back.
#[test]
fn what_is_excluded_goes_from_the_numbers_and_the_next_search() {
    let (ctx, mut st) = shown("kinds");
    let before = st.found.as_ref().unwrap().total;
    let gone = st.found.as_ref().unwrap().files[0].clone();
    st.leave_out(&[0], &[]);
    let after = st.found.as_ref().unwrap().total;
    assert_eq!(after.files, before.files - 1);
    assert_eq!(after.on_disk, before.on_disk - gone.on_disk);

    let videos = folder(&st, "Videos");
    st.leave_out(&[], &[videos]);
    let after = st.found.as_ref().unwrap().total;
    assert_eq!(st.left_out.len(), 2);
    assert!(!tree_shown(&st).iter().any(|r| r.1 == "Videos"));

    // The same numbers from a new search.
    frame(&ctx, &mut st, SIZE, vec![]);
    search_now(&ctx, &mut st);
    assert_eq!(st.found.as_ref().unwrap().total, after);
    st.bring_back();
    search_now(&ctx, &mut st);
    assert_eq!(st.found.as_ref().unwrap().total, before);

    // The folder looked through itself stays, and the page says why.
    st.leave_out(&[], &[tree::Row::Folder(0).id()]);
    assert_eq!(st.found.as_ref().unwrap().total, before);
    assert!(st.said.is_some());
}

/// Starts a search of the picked place (made-up files) and waits for its end.
fn search_now(ctx: &Context, st: &mut State) {
    st.places.list.sel = Selection::one(2);
    st.start(ctx);
    assert!(st.search.is_some());
    while st.search.is_some() {
        frame(ctx, st, SIZE, vec![]);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(matches!(st.ended, Ended::Done), "{:?}", st.ended);
}

#[test]
fn search_needs_a_place_and_a_kind() {
    let (ctx, mut st) = shown("1");
    frame(&ctx, &mut st, SIZE, vec![]);
    assert_eq!(st.cant_search(), None);
    st.kinds = Kinds::NONE;
    assert!(st.cant_search().unwrap().contains("kind"));
    st.start(&ctx);
    assert!(st.search.is_none());
    st.kinds = Kinds::EVERY;
    st.places.list.sel = Selection::default();
    assert!(st.cant_search().unwrap().contains("folder"));
}

/// The button is Cancel while a search runs, and the page goes on at once.
#[test]
fn cancel_ends_the_search() {
    let (ctx, mut st) = shown("searching");
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    has(&drawn, "Cancel");
    assert!(st.search.is_some());
    click(&ctx, &mut st, pos2(940.0, 120.0));
    assert!(st.search.is_none());
    assert!(matches!(st.ended, Ended::Stopped));
}

#[test]
fn a_kind_is_ticked_with_a_click_and_a_tab_opened() {
    let (ctx, mut st) = shown("1");
    // The first kind's box: the frame ends at 617, the kinds take 132 of it.
    let p = pos2(268.0 + 12.0 + 5.0, SIZE.1 - 52.0 - 1.0 - 132.0 + 34.0 + 5.0);
    click(&ctx, &mut st, p);
    assert!(!st.kinds.has(Kind::ALL[0]), "{:?}", st.kinds);
    click(&ctx, &mut st, p);
    assert_eq!(st.kinds, Kinds::EVERY);
    click(&ctx, &mut st, pos2(570.0, 120.0));
    assert_eq!(st.tab, KINDS);
}

/// A folder is picked once, stays in the list, and a drive's own folder is the drive's row.
#[test]
fn a_chosen_folder_joins_the_places() {
    let (ctx, mut st) = shown("1");
    let folder = PathBuf::from(r"C:\Users\someone\Pictures");
    for _ in 0..2 {
        st.add(folder.clone());
    }
    assert_eq!(st.added.len(), 1);
    assert_eq!(st.picked(), Some(folder));
    has(
        &frame(&ctx, &mut st, SIZE, vec![]),
        r"C:\Users\someone\Pictures",
    );
    st.add("D:\\".into());
    assert_eq!((st.added.len(), st.picked()), (1, Some("D:\\".into())));
}

#[test]
fn the_keys_open_and_close_the_tree() {
    let (ctx, mut st) = shown("folders");
    let id = Id::unique("analyzer-folders");
    let videos = folder(&st, "Videos");
    st.folders.list.sel = Selection::one(videos);
    frame(&ctx, &mut st, SIZE, vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    frame(&ctx, &mut st, SIZE, vec![]);
    let closed = st.rows.len();
    frame(&ctx, &mut st, SIZE, vec![key(Key::ArrowRight)]);
    assert!(st.rows.len() > closed);
    // Again: to the first thing in it.
    frame(&ctx, &mut st, SIZE, vec![key(Key::ArrowRight)]);
    let ids: Vec<usize> = st.rows.iter().map(|(row, _)| row.id()).collect();
    let at = ids.iter().position(|i| *i == videos).unwrap();
    assert_eq!(st.folders.list.sel.focus_in(&ids), Some(at + 1));
    // Left: back to the folder, then closed.
    frame(&ctx, &mut st, SIZE, vec![key(Key::ArrowLeft)]);
    assert_eq!(st.folders.list.sel.focus_in(&ids), Some(at));
    frame(&ctx, &mut st, SIZE, vec![key(Key::ArrowLeft)]);
    assert_eq!(st.rows.len(), closed);
}

#[test]
fn a_sort_orders_the_folders_inside_each() {
    let (ctx, mut st) = shown("folders");
    st.folders.list.sort = Some((0, true));
    frame(&ctx, &mut st, SIZE, vec![]);
    let names: Vec<String> = tree_shown(&st)
        .into_iter()
        .filter(|(depth, _)| *depth == 1)
        .map(|r| r.1)
        .collect();
    assert!(names.is_sorted(), "{names:?}");
    assert_eq!(st.rows[0].0, tree::Row::Folder(0));
}

/// The text holds the tab's list: the titles, a line for each row, as many cells in each.
#[test]
fn the_saved_text_is_what_the_tab_shows() {
    let (_, mut st) = shown("kinds");
    let text = st.text().unwrap();
    assert!(text.starts_with("Disk Analyzer: C:\\: "), "{text}");
    assert!(text.contains("\r\nName\tOn disk\tSize\tChanged\tFolder\r\nTest machine.vhdx\t"));
    let rows = text.lines().filter(|l| l.contains('\t'));
    assert!(rows.clone().all(|l| l.split('\t').count() == 5));
    assert_eq!(rows.count(), 2 + Kind::COUNT + st.listed.1.ids.len());
    st.tab = FOLDERS;
    let text = st.text().unwrap();
    assert!(
        text.contains("\r\nFolder\tOn disk\tShare\tSize\tFiles\r\nC:\\\t"),
        "{text}"
    );
}

/// Programs and icon files are asked for their own icon, the others show their kind's.
#[test]
fn every_row_has_its_icon() {
    let (_, st) = shown("kinds");
    let r = st.found.as_ref().unwrap();
    let files = Files(r, &st.icons);
    for i in &st.listed.1.ids {
        let known = files.icon(*i).unwrap();
        let program = r.files[*i].name.to_string_lossy().ends_with(".exe");
        assert_eq!(!known.files.is_empty(), program, "{:?}", r.files[*i].name);
        if program {
            assert!(known.files[0].0.starts_with("C:\\"));
        }
    }
    let kinds = KindRows(r);
    assert!((0..Kind::COUNT).all(|k| kinds.icon(k).is_some()));
}

/// The drives are read when the page opens and with F5, not in every frame.
#[test]
fn the_drives_are_read_when_the_page_opens_and_with_f5() {
    let (ctx, mut st) = (Context::default(), State::default());
    let run = |st: &mut State, events: Vec<egui::Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(SIZE.0, SIZE.1))),
            events,
            ..Default::default()
        };
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(SIZE.0, SIZE.1 - 42.0));
        ctx.run_ui(input, |ui| analyzer(ui, area, st))
            .textures_delta
            .clear();
        !std::mem::take(&mut st.drives).is_empty()
    };
    assert!(run(&mut st, vec![]), "opened");
    assert!(!run(&mut st, vec![]), "shown on");
    assert!(run(&mut st, vec![key(Key::F5)]), "F5");
}

/// A name with a line break or a mark that turns the text round stays one honest line.
#[test]
fn a_hostile_name_stays_on_its_line() {
    let (_, mut st) = shown("kinds");
    st.found.as_mut().unwrap().files[0].name = "a\tb\nc\u{202E}gpj.exe".into();
    let text = st.text().unwrap();
    assert!(text.contains("a b cgpj.exe\t"), "{text}");
}

/// Made-up pictures: 1,000 large ones in one folder, and three smaller, which the list doesn't have.
struct Many;

impl mcl_disk::Source for Many {
    fn list(
        &self,
        dir: &std::path::Path,
        each: &mut dyn FnMut(mcl_disk::Entry) -> bool,
    ) -> Result<(), String> {
        let entry = |name: String, what, size| mcl_disk::Entry {
            name: name.into(),
            what,
            size,
            on_disk: size,
            modified: 1,
            id: None,
        };
        let top = !dir.ends_with("large");
        if top {
            each(entry("large".into(), mcl_disk::What::Folder, 0));
        }
        let (n, size) = if top { (3, 10) } else { (1000, 5000) };
        for i in 0..n {
            each(entry(format!("{i}.jpg"), mcl_disk::What::File, size + i));
        }
        Ok(())
    }
}

/// The list never says there is no file of a kind when it only doesn't know which come next: it says
/// so, with a button that searches again.
#[test]
fn a_list_emptied_by_excluding_asks_for_a_new_search() {
    let (ctx, mut st) = shown("kinds");
    let progress = mcl_disk::Progress::default();
    st.end(disk::through(
        &Many,
        "C:\\".into(),
        Kinds::EVERY,
        Vec::new(),
        &progress,
    ));
    let again = |drawn: &[String]| drawn.iter().any(|d| d == "Search again");
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    has(&drawn, "The 1,000 largest of 1,003 files.");
    assert!(!again(&drawn));

    let large = folder(&st, "large");
    st.leave_out(&[], &[large]);
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(!drawn.iter().any(|d| d == "No file of this kind."));
    has(
        &drawn,
        "None listed of 3 files. Search again to list those that come next.",
    );
    assert!(again(&drawn));

    // The button's search leaves the same out and knows every file there is.
    st.start_again(&ctx);
    while st.search.is_some() {
        frame(&ctx, &mut st, SIZE, vec![]);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(st.left_out.len(), 1);
    assert!(!st.listed.1.short);
}

/// Delete is off: nothing takes a click where it is drawn. Search, above it, does.
#[test]
fn delete_takes_no_click() {
    let (ctx, mut st) = shown("kinds");
    frame(&ctx, &mut st, SIZE, vec![]);
    frame(&ctx, &mut st, SIZE, vec![]);
    let clicked = |y: f32| {
        ctx.viewport(|v| {
            v.prev_pass.widgets.layers().flat_map(|(_, w)| w).any(|w| {
                let there = w.rect.contains(pos2(940.0, y));
                there && w.enabled && w.sense.contains(egui::Sense::click())
            })
        })
    };
    assert!(clicked(120.0), "Search");
    assert!(!clicked(195.0), "Delete");
}
