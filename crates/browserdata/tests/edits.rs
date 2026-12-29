//! The edits, on databases made up here with the tables the browsers' own sources have. No real
//! profile is looked at. Each test goes the whole way but the last step: the row's files are found,
//! `sets::group` lets them go, the copy is edited and read again.
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};

use mcl_browserdata::rows::Row;
use mcl_browserdata::{Prepared, Stays, prepare};
use mcl_cleaners::Env;
use mcl_cleaners::sets::{Contents, Group, Head, Lock, Set, group};
use rusqlite::Connection;

const CHROME: &str = r"Local\Google\Chrome\User Data";
const FIREFOX: &str = r"Roaming\Mozilla\Firefox\Profiles";

/// An account's folders, and one of ours for the copies.
struct Pc {
    dir: tempfile::TempDir,
    open: bool,
}

impl Contents for Pc {
    fn head(&self, path: &Path, len: usize) -> Head {
        match fs::read(path) {
            Ok(b) => Head::Bytes(b[..b.len().min(len)].to_vec()),
            Err(_) => Head::NotThere,
        }
    }
    fn lock(&self, path: &Path) -> Lock {
        match (self.open, path.exists()) {
            (true, _) => Lock::Held,
            (false, true) => Lock::Free,
            (false, false) => Lock::NotThere,
        }
    }
}

impl Pc {
    fn new() -> Pc {
        let pc = Pc {
            dir: tempfile::tempdir().unwrap(),
            open: false,
        };
        for f in [
            format!(r"{CHROME}\Default\Preferences"),
            format!(r"{FIREFOX}\a.default\parent.lock"),
        ] {
            pc.write(&f, "{}");
        }
        pc
    }
    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }
    fn write(&self, path: &str, text: &str) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
    /// A database with what `sql` makes.
    fn database(&self, path: &str, sql: &str) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch(sql).unwrap();
        path
    }
    fn env(&self) -> Env {
        let text = |p: &str| self.at(p).to_str().unwrap().to_owned();
        Env::new()
            .with("LocalAppData", text("Local"))
            .with("AppData", text("Roaming"))
    }
    fn sets(&self, id: &str) -> Vec<Set> {
        let files = Row::of(id).unwrap().find(&self.env());
        group(&files, &|_| false, self)
            .into_iter()
            .filter_map(|g| match g {
                Group::Set(set) => Some(set),
                _ => None,
            })
            .collect()
    }
    /// The one file of row `id`, prepared in a new folder.
    fn prepared(&self, id: &str) -> Result<Prepared, Stays> {
        let sets = self.sets(id);
        let [set] = &sets[..] else {
            panic!("{id}: {sets:?}");
        };
        let before = self.everything();
        let work = tempfile::tempdir_in(self.dir.path()).unwrap().keep();
        let done = prepare(set, Row::of(id).unwrap().job, &work);
        assert_eq!(
            self.everything(),
            before,
            "the browser's own files are only read"
        );
        done
    }
    /// The files of the browsers and what they hold.
    fn everything(&self) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = Vec::new();
        let mut dirs = vec![self.at("Local"), self.at("Roaming")];
        while let Some(dir) = dirs.pop() {
            for e in fs::read_dir(dir).unwrap() {
                let path = e.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    let text = fs::read(&path).unwrap();
                    out.push((path, text));
                }
            }
        }
        out.sort();
        out
    }
}

/// The rows of a query as text, one line each.
fn read(db: &Path, sql: &str) -> Vec<String> {
    let db = Connection::open(db).unwrap();
    let mut q = db.prepare(sql).unwrap();
    let n = q.column_count();
    let rows = q
        .query_map([], |r| {
            let cell = |i| r.get::<_, rusqlite::types::Value>(i);
            let cells: Result<Vec<_>, _> = (0..n).map(cell).collect();
            Ok(cells?.iter().map(shown).collect::<Vec<_>>().join("|"))
        })
        .unwrap();
    rows.map(Result::unwrap).collect()
}

fn shown(v: &rusqlite::types::Value) -> String {
    use rusqlite::types::Value::*;
    match v {
        Null => "null".into(),
        Integer(n) => n.to_string(),
        Real(x) => x.to_string(),
        Text(t) => t.clone(),
        Blob(b) => format!("{b:?}"),
    }
}

const HISTORY: &str = "
  CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
  INSERT INTO meta VALUES ('version', '70'), ('last_compatible_version', '16');
  CREATE TABLE urls(id INTEGER PRIMARY KEY AUTOINCREMENT, url LONGVARCHAR, title LONGVARCHAR);
  INSERT INTO urls(url, title) VALUES ('https://example.com/', 'Example');
  CREATE TABLE downloads (id INTEGER PRIMARY KEY, target_path LONGVARCHAR NOT NULL, state INTEGER NOT NULL);
  CREATE TABLE downloads_url_chains (id INTEGER NOT NULL, chain_index INTEGER NOT NULL,
    url LONGVARCHAR NOT NULL, PRIMARY KEY (id, chain_index));
  CREATE TABLE downloads_slices (download_id INTEGER NOT NULL, offset INTEGER NOT NULL,
    received_bytes INTEGER NOT NULL, PRIMARY KEY (download_id, offset));
  INSERT INTO downloads VALUES (1, 'D:\\SecretReport.pdf', 1), (2, 'D:\\b', 2), (3, 'D:\\c', 0), (4, 'D:\\d', 4);
  INSERT INTO downloads_url_chains VALUES (1,0,'https://a/'),(1,1,'https://a/2'),(2,0,'https://b/'),
    (3,0,'https://c/'),(4,0,'https://d/');
  INSERT INTO downloads_slices VALUES (1,0,5),(4,0,6),(4,6,7);";

fn history(pc: &Pc, more: &str) -> PathBuf {
    pc.database(
        &format!(r"{CHROME}\Default\History"),
        &format!("{HISTORY}{more}"),
    )
}

const CHROME_DOWNLOADS: &str = "mcl/chrome/download-history";

#[test]
fn chromium_downloads_go_and_unfinished_ones_stay() {
    let pc = Pc::new();
    let file = history(&pc, "");
    let ready = pc.prepared(CHROME_DOWNLOADS).unwrap();
    assert_eq!(ready.entries, 2);
    assert_eq!(ready.file, file);
    assert_eq!(ready.old.len(), 1);
    assert!(!ready.locks.is_empty());
    let copy = &ready.copy;
    assert_eq!(
        read(copy, "SELECT id, state FROM downloads ORDER BY id"),
        ["3|0", "4|4"]
    );
    assert_eq!(
        read(copy, "SELECT id FROM downloads_url_chains ORDER BY id"),
        ["3", "4"]
    );
    assert_eq!(
        read(copy, "SELECT download_id, offset FROM downloads_slices"),
        ["4|0", "4|6"]
    );
    assert_eq!(read(copy, "SELECT url FROM urls"), ["https://example.com/"]);
    // Not to be found in the file's free space either.
    let bytes = fs::read(copy).unwrap();
    let found = |b: &[u8]| b.windows(12).any(|w| w == b"SecretReport");
    assert!(found(&fs::read(&file).unwrap()) && !found(&bytes));
}

/// Edge's profile is laid out as Chrome's is.
#[test]
fn edge_has_the_same_files_in_its_own_place() {
    let pc = Pc::new();
    history(&pc, "");
    pc.write(
        r"Local\Microsoft\Edge\User Data\Profile 2\Preferences",
        "{}",
    );
    let file = pc.database(r"Local\Microsoft\Edge\User Data\Profile 2\History", HISTORY);
    // Not a profile.
    pc.database(r"Local\Microsoft\Edge\User Data\Snapshots\History", HISTORY);
    let ready = pc.prepared("mcl/edge/download-history").unwrap();
    assert_eq!((ready.file, ready.entries), (file, 2));
}

/// The newest rows are in the `-wal` until the browser puts them into the database.
#[test]
fn what_is_only_in_the_wal_goes_and_stays_too() {
    let pc = Pc::new();
    let file = history(&pc, "");
    let writer = Connection::open(&file).unwrap();
    writer
        .execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
             INSERT INTO downloads VALUES (5, 'D:\\e', 1), (6, 'D:\\f', 4);
             INSERT INTO urls(url) VALUES ('https://new.example/')",
        )
        .unwrap();
    // As a browser leaves it that ended without closing the database: the files as they are now.
    let other = Pc::new();
    for name in ["History", "History-wal"] {
        let to = other.at(&format!(r"{CHROME}\Default\{name}"));
        fs::copy(file.with_file_name(name), to).unwrap();
    }
    drop(writer);
    let ready = other.prepared(CHROME_DOWNLOADS).unwrap();
    assert_eq!((ready.entries, ready.old.len()), (3, 2));
    let ids = read(&ready.copy, "SELECT id FROM downloads ORDER BY id");
    assert_eq!(ids, ["3", "4", "6"]);
    assert_eq!(read(&ready.copy, "SELECT COUNT(*) FROM urls"), ["2"]);
    assert_eq!(read(&ready.copy, "PRAGMA journal_mode"), ["wal"]);
}

#[test]
fn what_is_not_known_stays() {
    for (more, what) in [
        ("DELETE FROM downloads WHERE state IN (1, 2); DELETE FROM downloads_url_chains WHERE id < 3;
          DELETE FROM downloads_slices WHERE download_id = 1;", Stays::Nothing),
        ("DROP TABLE downloads_url_chains;", Stays::Unknown("no table downloads_url_chains".into())),
        ("ALTER TABLE downloads RENAME COLUMN state TO phase;", Stays::Unknown("no state in downloads".into())),
        ("UPDATE meta SET value = '71' WHERE key = 'last_compatible_version';", Stays::Unknown("version 71".into())),
        ("DELETE FROM meta;", Stays::Unknown("no version".into())),
        ("CREATE TRIGGER t AFTER DELETE ON downloads BEGIN DELETE FROM urls; END;", Stays::Unknown("a trigger".into())),
        // A table nobody here knows of that would lose rows with the downloads.
        ("CREATE TABLE notes (id INTEGER PRIMARY KEY, d INTEGER REFERENCES downloads(id) ON DELETE CASCADE);
          INSERT INTO notes VALUES (1, 1);", Stays::Differs("the table notes".into())),
    ] {
        let pc = Pc::new();
        history(&pc, more);
        assert_eq!(pc.prepared(CHROME_DOWNLOADS), Err(what), "{more}");
    }
}

#[test]
fn a_damaged_or_unfinished_database_stays() {
    let pc = Pc::new();
    let file = history(&pc, "");
    let mut bytes = fs::read(&file).unwrap();
    // The start of the second page.
    bytes[4096..4696].fill(0xff);
    fs::write(&file, bytes).unwrap();
    assert_eq!(pc.prepared(CHROME_DOWNLOADS), Err(Stays::Damaged));

    let pc = Pc::new();
    history(&pc, "");
    pc.write(
        &format!(r"{CHROME}\Default\History-journal"),
        "a write cut short",
    );
    assert_eq!(pc.prepared(CHROME_DOWNLOADS), Err(Stays::Unfinished));
}

#[test]
fn an_open_browsers_files_are_not_even_copied() {
    let mut pc = Pc::new();
    history(&pc, "");
    pc.open = true;
    assert_eq!(pc.sets(CHROME_DOWNLOADS), []);
}

#[test]
fn a_file_that_changed_since_it_was_sorted_stays() {
    let pc = Pc::new();
    history(&pc, "");
    let sets = pc.sets(CHROME_DOWNLOADS);
    pc.write(&format!(r"{CHROME}\Default\History-wal"), "came since");
    let work = tempfile::tempdir().unwrap();
    let job = Row::of(CHROME_DOWNLOADS).unwrap().job;
    assert_eq!(prepare(&sets[0], job, work.path()), Err(Stays::Changed));
    // And never over what is in the folder already.
    assert!(matches!(
        prepare(&sets[0], job, work.path()),
        Err(Stays::Failed(_))
    ));
}

const FORMS: &str = "
  CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR);
  INSERT INTO meta VALUES ('version', '163'), ('last_compatible_version', '162');
  CREATE TABLE autofill (name VARCHAR, value VARCHAR, count INTEGER, PRIMARY KEY (name, value));
  INSERT INTO autofill VALUES ('email', 'someone@example.com', 3), ('q', 'cats', 1);
  CREATE TABLE addresses (guid VARCHAR PRIMARY KEY, record_type INTEGER);
  INSERT INTO addresses VALUES ('here', 0), ('account', 1);
  CREATE TABLE address_type_tokens (guid VARCHAR, type INTEGER, value VARCHAR, PRIMARY KEY (guid, type));
  INSERT INTO address_type_tokens VALUES ('here', 7, 'Someone'), ('account', 7, 'Someone else');
  CREATE TABLE credit_cards (guid VARCHAR PRIMARY KEY, name_on_card VARCHAR, card_number_encrypted BLOB);
  INSERT INTO credit_cards VALUES ('card', 'Someone', x'0102');
  CREATE TABLE local_stored_cvc (guid VARCHAR PRIMARY KEY, value_encrypted VARCHAR);
  INSERT INTO local_stored_cvc VALUES ('card', 'x');
  CREATE TABLE masked_credit_cards (id VARCHAR, last_four VARCHAR);
  INSERT INTO masked_credit_cards VALUES ('account card', '4242');
  CREATE TABLE keywords (id INTEGER PRIMARY KEY, short_name VARCHAR);
  INSERT INTO keywords VALUES (1, 'My search engine');
  CREATE TABLE token_service (service VARCHAR PRIMARY KEY, encrypted_token BLOB);
  INSERT INTO token_service VALUES ('account', x'0a');
  CREATE TABLE autofill_sync_metadata (model_type INTEGER, storage_key VARCHAR, value BLOB,
    PRIMARY KEY (model_type, storage_key));
  INSERT INTO autofill_sync_metadata VALUES (36, 'k', x'00');";

#[test]
fn form_entries_go_and_what_the_account_keeps_stays() {
    let id = "mcl/chrome/saved-form-information";
    let web_data = format!(r"{CHROME}\Default\Web Data");
    let pc = Pc::new();
    pc.database(&web_data, FORMS);
    let ready = pc.prepared(id).unwrap();
    // Two entries, an address, a card.
    assert_eq!(ready.entries, 4);
    for (table, left) in [
        ("autofill", vec![]),
        ("addresses", vec!["account|1"]),
        ("address_type_tokens", vec!["account|7|Someone else"]),
        ("credit_cards", vec![]),
        ("local_stored_cvc", vec![]),
        ("masked_credit_cards", vec!["account card|4242"]),
        ("keywords", vec!["1|My search engine"]),
        ("token_service", vec!["account|[10]"]),
    ] {
        let rows = read(&ready.copy, &format!("SELECT * FROM {table}"));
        assert_eq!(rows, left, "{table}");
    }

    // 7 is the form entries, 6 the addresses; one never heard of counts too.
    for kind in [6, 7, 999] {
        let pc = Pc::new();
        let synced = format!("INSERT INTO autofill_sync_metadata VALUES ({kind}, 'k', x'00');");
        pc.database(&web_data, &format!("{FORMS}{synced}"));
        assert_eq!(pc.prepared(id), Err(Stays::Synced), "{kind}");
    }
}

const PLACES: &str = "
  CREATE TABLE moz_origins (id INTEGER PRIMARY KEY, prefix TEXT NOT NULL, host TEXT NOT NULL,
    frecency INTEGER NOT NULL, recalc_frecency INTEGER NOT NULL DEFAULT 0);
  CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url LONGVARCHAR, visit_count INTEGER DEFAULT 0,
    frecency INTEGER DEFAULT -1 NOT NULL, last_visit_date INTEGER, foreign_count INTEGER DEFAULT 0 NOT NULL,
    origin_id INTEGER REFERENCES moz_origins(id), recalc_frecency INTEGER NOT NULL DEFAULT 0);
  CREATE TABLE moz_historyvisits (id INTEGER PRIMARY KEY, from_visit INTEGER, place_id INTEGER,
    visit_date INTEGER, visit_type INTEGER);
  CREATE TABLE moz_historyvisits_extra (visit_id INTEGER PRIMARY KEY NOT NULL, sync_json TEXT,
    FOREIGN KEY (visit_id) REFERENCES moz_historyvisits(id) ON DELETE CASCADE);
  CREATE TABLE moz_inputhistory (place_id INTEGER NOT NULL, input LONGVARCHAR NOT NULL, use_count INTEGER,
    PRIMARY KEY (place_id, input));
  CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, fk INTEGER DEFAULT NULL, title LONGVARCHAR);
  CREATE TABLE moz_anno_attributes (id INTEGER PRIMARY KEY, name VARCHAR(32) UNIQUE NOT NULL);
  CREATE TABLE moz_annos (id INTEGER PRIMARY KEY, place_id INTEGER NOT NULL, anno_attribute_id INTEGER,
    content LONGVARCHAR);
  INSERT INTO moz_origins VALUES (1, 'https://', 'files.example', 5, 0), (2, 'https://', 'pages.example', 9, 0),
    (3, 'https://', 'other.example', 9, 0);
  INSERT INTO moz_places VALUES
    (1, 'https://files.example/only-downloaded.zip', 0, 10, 700, 0, 1, 0),
    (2, 'https://pages.example/visited-too', 1, 10, 800, 0, 2, 0),
    (3, 'https://pages.example/bookmarked', 0, 10, 900, 1, 2, 0),
    (4, 'https://pages.example/downloaded-too', 0, 0, 950, 0, 2, 0),
    (5, 'https://other.example/never-downloaded', 1, 10, 100, 0, 3, 0),
    (6, 'https://other.example/miscounted-bookmark', 0, 10, 960, 0, 3, 0);
  INSERT INTO moz_historyvisits VALUES (1,0,1,700,7), (2,0,2,300,1), (3,0,2,800,7), (4,0,3,900,7),
    (5,0,4,950,7), (6,0,5,100,1), (7,0,6,960,7), (8,0,1,600,7);
  INSERT INTO moz_historyvisits_extra VALUES (3, 'x'), (6, 'y');
  INSERT INTO moz_bookmarks VALUES (1, 3, 'My bookmark'), (2, 6, 'Mine too'), (3, NULL, 'A folder');
  INSERT INTO moz_inputhistory VALUES (1, 'fil', 1), (2, 'vis', 1);
  INSERT INTO moz_anno_attributes VALUES (1, 'downloads/destinationFileURI'), (2, 'downloads/metaData'),
    (3, 'something/else');
  INSERT INTO moz_annos VALUES (1,1,1,'file:///D:/x'), (2,1,2,'{}'), (3,2,1,'file:///D:/y'), (4,3,3,'keep'),
    (5,1,3,'on the page that goes');";

#[test]
fn firefox_downloads_go_and_bookmarks_and_visits_stay() {
    let id = "mcl/firefox/download-history";
    let pc = Pc::new();
    pc.database(&format!(r"{FIREFOX}\a.default\places.sqlite"), PLACES);
    let ready = pc.prepared(id).unwrap();
    assert_eq!(ready.entries, 6);
    let copy = &ready.copy;
    assert_eq!(
        read(copy, "SELECT id FROM moz_historyvisits ORDER BY id"),
        ["2", "6"]
    );
    // Its last visit is the one that is left; the page nobody downloaded is as it was.
    assert_eq!(
        read(
            copy,
            "SELECT id, visit_count, last_visit_date, recalc_frecency FROM moz_places ORDER BY id"
        ),
        ["2|1|300|1", "3|0|null|1", "5|1|100|0", "6|0|null|1"]
    );
    assert_eq!(
        read(
            copy,
            "SELECT id, recalc_frecency FROM moz_origins ORDER BY id"
        ),
        ["2|1", "3|0"]
    );
    assert_eq!(
        read(copy, "SELECT id, fk FROM moz_bookmarks ORDER BY id"),
        ["1|3", "2|6", "3|null"]
    );
    assert_eq!(read(copy, "SELECT content FROM moz_annos"), ["keep"]);
    assert_eq!(read(copy, "SELECT place_id FROM moz_inputhistory"), ["2"]);
    assert_eq!(
        read(copy, "SELECT visit_id FROM moz_historyvisits_extra"),
        ["6"]
    );
}

/// The tables of a newer Firefox may mean something else; the newest one known is edited.
#[test]
fn a_newer_firefoxs_history_stays() {
    for (version, goes) in [(89, true), (90, false)] {
        let pc = Pc::new();
        pc.database(
            &format!(r"{FIREFOX}\a.default\places.sqlite"),
            &format!("{PLACES} PRAGMA user_version = {version};"),
        );
        let ready = pc.prepared("mcl/firefox/download-history");
        if goes {
            assert_eq!(ready.unwrap().entries, 6);
        } else {
            assert_eq!(ready, Err(Stays::Unknown("version 90".into())));
        }
    }
}

/// The second time there is nothing left to do.
#[test]
fn an_edited_file_has_nothing_more_to_clean() {
    for (id, file, sql) in [
        (
            CHROME_DOWNLOADS,
            format!(r"{CHROME}\Default\History"),
            HISTORY,
        ),
        (
            "mcl/chrome/saved-form-information",
            format!(r"{CHROME}\Default\Web Data"),
            FORMS,
        ),
        (
            "mcl/firefox/download-history",
            format!(r"{FIREFOX}\a.default\places.sqlite"),
            PLACES,
        ),
    ] {
        let pc = Pc::new();
        let path = pc.database(&file, sql);
        let ready = pc.prepared(id).unwrap();
        fs::copy(&ready.copy, &path).unwrap();
        assert_eq!(pc.prepared(id), Err(Stays::Nothing), "{id}");
    }
}

#[test]
fn compacting_changes_the_size_and_no_row() {
    let id = "mcl/chrome/compact-databases";
    let pc = Pc::new();
    let file = history(
        &pc,
        "CREATE TABLE big (t TEXT); WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2000)
           INSERT INTO big SELECT hex(randomblob(100)) FROM n;
         DELETE FROM big WHERE rowid % 10 <> 0;",
    );
    let ready = pc.prepared(id).unwrap();
    assert_eq!(ready.entries, 0);
    let (was, is) = (
        fs::metadata(&file).unwrap().len(),
        fs::metadata(&ready.copy).unwrap().len(),
    );
    assert!(
        ready.freed > 100_000 && is == was - ready.freed,
        "{was} {is}"
    );
    for sql in [
        "SELECT t FROM big",
        "SELECT * FROM downloads",
        "SELECT * FROM urls",
    ] {
        assert_eq!(read(&ready.copy, sql), read(&file, sql));
    }
    // Compact already: it is left.
    fs::copy(&ready.copy, &file).unwrap();
    assert_eq!(pc.prepared(id), Err(Stays::Nothing));
}

#[test]
fn the_last_folder_goes_and_the_chosen_one_stays() {
    let id = "mcl/chrome/last-download-location";
    let pc = Pc::new();
    let text = r#"{"download":{"default_directory":"D:\\Mine"},"savefile":{"default_directory":"D:\\Last","type":0}}"#;
    pc.write(&format!(r"{CHROME}\Default\Preferences"), text);
    let ready = pc.prepared(id).unwrap();
    assert_eq!(ready.entries, 1);
    assert_eq!(
        fs::read_to_string(&ready.copy).unwrap(),
        r#"{"download":{"default_directory":"D:\\Mine"},"savefile":{"type":0}}"#
    );
}

#[test]
fn each_row_finds_its_files_in_every_profile_and_no_password_file() {
    let pc = Pc::new();
    for profile in ["Default", "Profile 1", "Guest Profile"] {
        for name in ["History", "Web Data", "Login Data", r"Network\Cookies"] {
            pc.write(&format!(r"{CHROME}\{profile}\{name}"), "x");
        }
    }
    let found = |id: &str| -> Vec<String> {
        let home = pc.at(CHROME);
        let files = Row::of(id).unwrap().find(&pc.env());
        let short = |f: &PathBuf| f.strip_prefix(&home).unwrap().display().to_string();
        files.iter().map(short).collect()
    };
    assert_eq!(
        found(CHROME_DOWNLOADS),
        [r"Default\History", r"Profile 1\History"]
    );
    let all = found("mcl/chrome/compact-databases");
    assert_eq!(all.len(), 6, "{all:?}");
    assert!(
        all.iter()
            .all(|f| !f.contains("Login Data") && !f.contains("Guest"))
    );
    // Edge isn't there.
    assert!(
        Row::of("mcl/edge/download-history")
            .unwrap()
            .find(&pc.env())
            .is_empty()
    );
}
