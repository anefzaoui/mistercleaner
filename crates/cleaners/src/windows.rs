//! Our own definitions, for the Windows tab's items (Explorer, System, Advanced) that no vendored
//! file does as the page means them: files and registry keys only, read by Analyze and cleaned as
//! every other item. Each says where its places are documented. What needs more than files and
//! registry keys is in [`crate::steps`].
//!
//! They are sorted in `kinds/own.txt`, and the tests of the vendored definitions hold for them too.

use crate::kinds::ItemKind;
use crate::model::{EntryKind, FileRule, FolderPolicy, Item, RegexFilter, Rule, WindowsRange};
use crate::pattern::Dialect;
use crate::registry::{Hive, RegKey};
use crate::sources::Source;

/// Files named like one of `names` in `folder`; no folder ever goes.
fn files(folder: &str, names: &[&str], recurse: bool) -> Rule {
    Rule::Files(FileRule {
        folder: folder.into(),
        names: names.iter().map(|n| n.to_string()).collect(),
        recurse,
        folders: FolderPolicy::Keep,
        only: Some(EntryKind::File),
        filter: RegexFilter::default(),
        truncate: false,
        // For its `[0-9]`.
        dialect: Dialect::CleanerMl,
    })
}

/// A key of the account, with all below it.
fn key(path: &str) -> Rule {
    Rule::Registry {
        key: RegKey {
            hive: Hive::CurrentUser,
            path: path.into(),
        },
        value: None,
    }
}

fn item(id: &str, name: &str, rules: Vec<Rule>) -> Item {
    Item {
        id: format!("{}/windows/{id}", Source::Own.id()),
        source: Source::Own,
        file: "src/windows.rs",
        application: "Windows".into(),
        name: name.into(),
        description: None,
        // As every definition before it is sorted ([`crate::kinds`]).
        kind: ItemKind::Safe,
        unread: true,
        warning: None,
        min_age: None,
        only_dead_shortcuts: false,
        default_on: false,
        windows: WindowsRange::default(),
        detect: Vec::new(),
        close_first: Vec::new(),
        rules,
        lines: Vec::new(),
        excludes: Vec::new(),
    }
}

/// Only the shortcuts that surely lead nowhere ([`crate::shortcut`]).
fn dead_shortcuts(id: &str, name: &str, rules: Vec<Rule>) -> Item {
    Item {
        only_dead_shortcuts: true,
        ..item(id, name, rules)
    }
}

/// The definitions, not sorted yet.
pub fn items() -> Vec<Item> {
    vec![
        // The whole dump and the small ones where Windows writes them unless told otherwise
        // (learn.microsoft.com, "Memory dump file options"), and the live ones of Windows 8.1 and
        // later, in the folder itself and one folder for each part of Windows ("Kernel live dump code
        // reference"). A place set under `CrashControl` isn't followed. The dumps of programs are
        // Windows Error Reporting's.
        item(
            "memory_dumps",
            "Memory Dumps",
            vec![
                files("%WinDir%", &["MEMORY.DMP"], false),
                files(r"%WinDir%\Minidump", &["*.dmp"], false),
                files(r"%WinDir%\LiveKernelReports", &["*.dmp"], false),
                files(r"%WinDir%\LiveKernelReports\*", &["*.dmp"], false),
            ],
        ),
        // What `chkdsk /f` saves as `FILEnnnn.CHK` (TechNet, "Troubleshooting Tools and Strategies"),
        // in the folders `FOUND.nnn`; newer Windows writes eight digits. Never the `DIRnnnn.CHK`
        // folders beside them: those hold whole files of the person, with their names. Windows'
        // drive only.
        item(
            "chkdsk_fragments",
            "Chkdsk File Fragments",
            vec![files(
                r"%SystemDrive%\FOUND.[0-9][0-9][0-9]",
                &[
                    "FILE[0-9][0-9][0-9][0-9].CHK",
                    "FILE[0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9].CHK",
                ],
                false,
            )],
        ),
        dead_shortcuts(
            "start_menu_shortcuts",
            "Start Menu Shortcuts",
            vec![
                files(r"%AppData%\Microsoft\Windows\Start Menu", &["*.lnk"], true),
                files(
                    r"%ProgramData%\Microsoft\Windows\Start Menu",
                    &["*.lnk"],
                    true,
                ),
            ],
        ),
        // Not in the folders on the desktop: those are the person's.
        dead_shortcuts(
            "desktop_shortcuts",
            "Desktop Shortcuts",
            vec![
                files(r"%UserProfile%\Desktop", &["*.lnk"], false),
                files(r"%Public%\Desktop", &["*.lnk"], false),
            ],
        ),
        // One file for each program, written again when it starts: one left alone for a month is of a
        // program nobody started since. Never `Layout.ini`, `ReadyBoot` and the `Ag*.db` files,
        // which speed up Windows' own start.
        item(
            "old_prefetch",
            "Old Prefetch data",
            vec![files(r"%WinDir%\Prefetch", &["*.pf"], false)],
        ),
        // Windows 7's Start menu and Favorites; later ones have it only after an upgrade.
        item(
            "menu_order",
            "Menu Order Cache",
            vec![key(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\MenuOrder",
            )],
        ),
        // Where Windows 7 and later keep each folder's view and window (support.microsoft.com, KB
        // 813711; the same keys as BleachBit's "Shellbags"). Not `Software\Microsoft\Windows\Shell`,
        // which has the places of the desktop's icons.
        item(
            "folder_windows",
            "Window Size/Location Cache",
            [
                r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\BagMRU",
                r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\Bags",
                r"Software\Classes\Wow6432Node\Local Settings\Software\Microsoft\Windows\Shell\BagMRU",
                r"Software\Classes\Wow6432Node\Local Settings\Software\Microsoft\Windows\Shell\Bags",
            ]
            .map(key)
            .into(),
        ),
        // The two lists of Windows 7 and later, programs and shortcuts, as BleachBit names them.
        item(
            "user_assist",
            "User Assist History",
            [
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}\Count",
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist\{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}\Count",
            ]
            .map(key)
            .into(),
        ),
        // Each site's folder where IIS puts it unless told otherwise (learn.microsoft.com, "Managing
        // IIS Log File Storage"), and the errors HTTP.sys writes itself.
        item(
            "iis_logs",
            "IIS Log Files",
            vec![
                files(r"%SystemDrive%\inetpub\logs\LogFiles\*", &["*.log"], false),
                files(r"%WinDir%\System32\LogFiles\HTTPERR", &["*.log"], false),
            ],
        ),
    ]
}
