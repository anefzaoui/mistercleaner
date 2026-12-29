//! What each edit takes out of a file, table by table, and where the browser's own source says so.
//!
//! An edit is data ([`Edit`]): the rows that go, by table and condition, and the few columns that are
//! brought up to date after it. `sqlite.rs` applies it and proves that nothing else changed, so a
//! table or column missing here makes a file stay; it never makes more go.
//!
//! | Edit | Goes | Stays |
//! |---|---|---|
//! | [`CHROMIUM_DOWNLOADS`], in `History` | the entries of downloads that finished or were cancelled | the downloaded files; downloads that are running or can go on; the pages visited |
//! | [`CHROMIUM_FORMS`], in `Web Data` | what was typed in web forms; the addresses, cards and bank account numbers saved in this browser | those kept in the browser's account; search engines; sign-in tokens; what Chromium's `autofill_ai_*` tables hold |
//! | [`FIREFOX_DOWNLOADS`], in `places.sqlite` | the visits that were downloads, what is noted about them, and an address nothing else refers to | the downloaded files; bookmarks; every other visit; `downloads.json`, the downloads that can go on |
//! | [`COMPACT`] | the free space inside a database | every row |
//!
//! Two things a browser's own removal clears and these edits don't:
//! - Chromium's `autofill_ai_*` tables (details of documents and the like, saved by its newer form
//!   filling) aren't looked at here, so they stay whole.
//! - Firefox keeps the address of a page with its icon in a second database, `favicons.sqlite`. An
//!   address that goes from `places.sqlite` can still be read there; Firefox's own removal clears it
//!   in both.
//!
//! Sources, read on 2026-12-24:
//! - Chromium's `History`: `components/history/core/browser/download_database.cc` (its
//!   `RemoveDownload` deletes from the same tables) and `download_constants.h` (the states).
//! - Chromium's `Web Data`: `components/autofill/core/browser/webdata/` (`autocomplete_table.cc`,
//!   `address_autofill_table.cc`, `payments_autofill_table.cc`, `autofill_sync_metadata_table.cc`) and
//!   `components/sync/base/data_type.cc` (the numbers of what is synced).
//! - Firefox's `places.sqlite`: `toolkit/components/places/` (`nsPlacesTables.h`,
//!   `nsPlacesTriggers.h`, `History.sys.mjs`) and `toolkit/components/downloads/DownloadHistory.sys.mjs`.
//!   Its own "Clear Downloads" removes the visits of the type "download". Its triggers live in its
//!   connection and not in the file, so what they would do is written here.

/// What is done to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    ChromiumDownloads,
    ChromiumForms,
    /// The folder last saved in, in the text file `Preferences`.
    ChromiumLastFolder,
    FirefoxDownloads,
    Compact,
}

impl Job {
    /// The edit of a database; `None` for the settings, which are text.
    pub(crate) fn edit(self) -> Option<&'static Edit> {
        match self {
            Job::ChromiumDownloads => Some(&CHROMIUM_DOWNLOADS),
            Job::ChromiumForms => Some(&CHROMIUM_FORMS),
            Job::FirefoxDownloads => Some(&FIREFOX_DOWNLOADS),
            Job::Compact => Some(&COMPACT),
            Job::ChromiumLastFolder => None,
        }
    }
}

/// An edit of a database.
pub struct Edit {
    /// Tables and columns without which the file isn't what is expected.
    pub needs: &'static [(&'static str, &'static [&'static str])],
    /// Chromium's `meta` table names the oldest version of its code that understands the file: up to
    /// this one the tables are known. 0: the file has no such number.
    pub knows: i64,
    /// The same for Firefox, which numbers its tables in the file's `user_version` and names no
    /// oldest version: the highest number known. 0: not looked at.
    pub knows_user_version: i64,
    /// A row this finds means that the browser keeps the entries in an account too: the table, and
    /// the condition.
    pub synced: Option<(&'static str, &'static str)>,
    /// Temporary tables, made before anything goes, which the conditions below use.
    pub before: &'static [&'static str],
    /// The rows that go, in this order. A table that isn't there is passed over: browsers add and
    /// drop them.
    pub cuts: &'static [Cut],
    /// The columns brought up to date after it, where the table has them.
    pub updates: &'static [Update],
    /// Write the file anew without its free space.
    pub vacuum: bool,
}

/// The rows of `table` for which `goes` is true.
pub struct Cut {
    pub table: &'static str,
    pub goes: &'static str,
    /// Each of its rows is an entry the person would count.
    pub counts: bool,
}

pub struct Update {
    pub table: &'static str,
    pub column: &'static str,
    pub value: &'static str,
    pub rows: &'static str,
}

const fn part(table: &'static str, goes: &'static str) -> Cut {
    Cut {
        table,
        goes,
        counts: false,
    }
}

const fn entries(table: &'static str, goes: &'static str) -> Cut {
    Cut {
        table,
        goes,
        counts: true,
    }
}

const NOTHING: Edit = Edit {
    needs: &[],
    knows: 0,
    knows_user_version: 0,
    synced: None,
    before: &[],
    cuts: &[],
    updates: &[],
    vacuum: false,
};

pub const COMPACT: Edit = Edit {
    vacuum: true,
    ..NOTHING
};

/// 1 is finished, 2 cancelled. 0 (running) and 4 (interrupted, can go on) stay: their entry is what
/// the browser goes on from.
const DONE: &str = "id IN (SELECT id FROM downloads WHERE state IN (1, 2))";
const OF_DONE: &str = "download_id IN (SELECT id FROM downloads WHERE state IN (1, 2))";

pub const CHROMIUM_DOWNLOADS: Edit = Edit {
    needs: &[
        ("downloads", &["id", "state"]),
        ("downloads_url_chains", &["id"]),
    ],
    knows: 70,
    cuts: &[
        part("downloads_slices", OF_DONE),
        part("downloads_reroute_info", OF_DONE),
        part("downloads_url_chains", DONE),
        entries("downloads", "state IN (1, 2)"),
    ],
    ..NOTHING
};

/// The addresses saved in this browser; the other numbers are the account's.
const LOCAL: &str = "record_type = 0";
const OF_LOCAL: &str = "guid IN (SELECT guid FROM addresses WHERE record_type = 0)";
const ALL: &str = "1";

pub const CHROMIUM_FORMS: Edit = Edit {
    needs: &[("autofill", &["name", "value"])],
    knows: 163,
    // Only the cards of a payment account (35 and 36) say nothing about these entries. A number not
    // known here counts as one that does.
    synced: Some(("autofill_sync_metadata", "model_type NOT IN (35, 36)")),
    cuts: &[
        entries("autofill", ALL),
        part("autofill_dates", ALL),
        part("address_type_tokens", OF_LOCAL),
        entries("addresses", LOCAL),
        part("local_addresses_type_tokens", ALL),
        entries("local_addresses", ALL),
        part("autofill_profile_names", ALL),
        part("autofill_profile_emails", ALL),
        part("autofill_profile_phones", ALL),
        part("autofill_profile_addresses", ALL),
        part("autofill_profile_birthdates", ALL),
        entries("autofill_profiles", ALL),
        part("local_stored_cvc", ALL),
        entries("credit_cards", ALL),
        entries("ibans", ALL),
        entries("local_ibans", ALL),
    ],
    ..NOTHING
};

const GONE_PLACE: &str = "place_id IN (SELECT id FROM temp.mcl_gone)";
const LOOKED_AT: &str = "id IN (SELECT id FROM temp.mcl_places)";

/// `7` is `TRANSITION_DOWNLOAD`. An address goes only when nothing is left that needs it, as
/// Firefox's `cleanupPages` has it: `foreign_count` counts the bookmarks and keywords.
///
/// `visit_count` stays: Firefox never counts a download in it.
pub const FIREFOX_DOWNLOADS: Edit = Edit {
    needs: &[
        (
            "moz_places",
            &[
                "id",
                "last_visit_date",
                "foreign_count",
                "origin_id",
                "frecency",
            ],
        ),
        (
            "moz_historyvisits",
            &["id", "place_id", "visit_date", "visit_type"],
        ),
        ("moz_annos", &["place_id", "anno_attribute_id"]),
        ("moz_anno_attributes", &["id", "name"]),
        ("moz_origins", &["id"]),
        ("moz_bookmarks", &["fk"]),
    ],
    // `DATABASE_SCHEMA_VERSION` in `nsINavHistoryService.idl`.
    knows_user_version: 89,
    before: &[
        "CREATE TEMP TABLE mcl_visits AS
           SELECT id, place_id FROM main.moz_historyvisits WHERE visit_type = 7",
        "CREATE TEMP TABLE mcl_places AS SELECT DISTINCT place_id AS id FROM mcl_visits",
        // The bookmarks are looked at themselves too, not only their count.
        "CREATE TEMP TABLE mcl_gone AS
           SELECT id, origin_id FROM main.moz_places p
           WHERE id IN (SELECT id FROM mcl_places) AND foreign_count = 0
             AND NOT EXISTS (SELECT 1 FROM main.moz_bookmarks b WHERE b.fk = p.id)
             AND NOT EXISTS (SELECT 1 FROM main.moz_historyvisits v
                             WHERE v.place_id = p.id AND v.visit_type IS NOT 7)",
        "CREATE TEMP TABLE mcl_origins AS
           SELECT DISTINCT origin_id AS id FROM mcl_gone g WHERE origin_id NOT NULL
             AND NOT EXISTS (SELECT 1 FROM main.moz_places p
                             WHERE p.origin_id = g.origin_id
                               AND p.id NOT IN (SELECT id FROM mcl_gone))",
    ],
    cuts: &[
        part(
            "moz_annos",
            "anno_attribute_id IN (SELECT id FROM main.moz_anno_attributes
               WHERE name IN ('downloads/destinationFileURI', 'downloads/metaData'))
             OR place_id IN (SELECT id FROM temp.mcl_gone)",
        ),
        part("moz_inputhistory", GONE_PLACE),
        part(
            "moz_historyvisits_extra",
            "visit_id IN (SELECT id FROM temp.mcl_visits)",
        ),
        part("moz_places_extra", GONE_PLACE),
        part(
            "moz_places_metadata",
            "place_id IN (SELECT id FROM temp.mcl_gone)
             OR referrer_place_id IN (SELECT id FROM temp.mcl_gone)",
        ),
        part("moz_newtab_shortcuts_interaction", GONE_PLACE),
        entries(
            "moz_historyvisits",
            "id IN (SELECT id FROM temp.mcl_visits)",
        ),
        part("moz_places", "id IN (SELECT id FROM temp.mcl_gone)"),
        part("moz_origins", "id IN (SELECT id FROM temp.mcl_origins)"),
    ],
    updates: &[
        Update {
            table: "moz_places",
            column: "last_visit_date",
            value: "(SELECT MAX(visit_date) FROM main.moz_historyvisits v
                     WHERE v.place_id = moz_places.id)",
            rows: LOOKED_AT,
        },
        // Firefox works the rank out again where these are set.
        Update {
            table: "moz_places",
            column: "recalc_frecency",
            value: "(frecency <> 0)",
            rows: LOOKED_AT,
        },
        Update {
            table: "moz_places",
            column: "recalc_alt_frecency",
            value: "(frecency <> 0)",
            rows: LOOKED_AT,
        },
        Update {
            table: "moz_origins",
            column: "recalc_frecency",
            value: "1",
            rows: "id IN (SELECT origin_id FROM temp.mcl_gone)",
        },
        Update {
            table: "moz_origins",
            column: "recalc_alt_frecency",
            value: "1",
            rows: "id IN (SELECT origin_id FROM temp.mcl_gone)",
        },
    ],
    ..NOTHING
};

/// The settings of a Chromium browser that hold the folder last used: for a saved page or download
/// ("ask where to save"), and in Windows' own file window (`chrome/common/pref_names.h`). Neither is
/// one of the settings Chromium protects with a checksum (`kTrackedPrefs`). The folder the person
/// chose for downloads, `download.default_directory`, is another setting and stays.
pub const LAST_FOLDER: &[&[&str]] = &[
    &["savefile", "default_directory"],
    &["selectfile", "last_directory"],
];
