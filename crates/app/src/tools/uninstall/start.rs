//! Which program uninstalls an entry of the list, or why none is started (#21). Rules only: they read
//! the entry again and look at files, and start nothing.
//!
//! What an entry says was written by any program. So the answer is one file on this PC by its full
//! path, never a text for Windows to make sense of; and what the person was asked about is worked
//! out again after the yes ([`again`]), and is only good when it is the same.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::super::command::{self, Line};
use super::super::plain::shows;
use super::super::{Found, Hive, Pc, file_to_start};
use super::{Program, UNINSTALL, Values, product, program};
use crate::appicons::is_local;

mod arguments;

/// The endings of what is started. A shortcut or a console file would lead to something else again,
/// a script isn't started at all.
const STARTED: [&str; 2] = ["exe", "com"];

/// The endings of a script that a command line can name.
const SCRIPTS: [&str; 2] = ["bat", "cmd"];

/// Windows' own programs (and PowerShell's) that do what their arguments say: run a script or
/// another program, or change Windows. What would happen can't be told from the program's name. In
/// the Windows folder nothing we don't know is started either ([`Cant::InWindows`]).
const RUNNERS: [&str; 27] = [
    "bash",
    "cmd",
    "cmstp",
    "conhost",
    "control",
    "cscript",
    "explorer",
    "forfiles",
    "hh",
    "installutil",
    "msbuild",
    "msdt",
    "mshta",
    "pcalua",
    "powershell",
    "powershell_ise",
    "pwsh",
    "reg",
    "regasm",
    "regsvcs",
    "regsvr32",
    "runonce",
    "sc",
    "schtasks",
    "wmic",
    "wscript",
    "wsl",
];

/// Uninstallers that old installers put into the Windows folder itself: InstallShield's, Visual
/// Basic's, Installer VISE's and Setup Factory's. InstallShield's also come with a language's
/// number ([`OLD_WITH_A_LANGUAGE`]).
const OLD: [&str; 7] = [
    "isuninst", "uninst", "st5unst", "st6unst", "unvise32", "iun506", "iun6002",
];
/// `IsUn0407`, `unin0407`: this and four digits of a language's number.
const OLD_WITH_A_LANGUAGE: [&str; 2] = ["isun", "unin"];

/// The one of Windows' own libraries that `rundll32` may carry, and its one function: it uninstalls
/// programs that came from a website (ClickOnce). Its others install and open such a program, and
/// other libraries start any program they are told, or do what a file says.
const CARRIED: &str = "dfshim.dll";
const CARRIED_FOR: &str = "ShArpMaintain";

/// Parts of the names of functions that start whatever they are told, wherever the library is.
const CARRIERS: [&str; 13] = [
    "shellexec",
    "openas",
    "control_rundll",
    "fileprotocol",
    "openurl",
    "runhtml",
    "routethecall",
    "infsection",
    "launchapplication",
    "shopenverb",
    "registerocx",
    "infobject",
    "localserver",
];

/// What makes an uninstaller remove the program without asking: options of the makers of
/// installers, and how some others begin (`/silentuninstall`).
const SILENT: [&str; 14] = [
    "s",
    "q",
    "qn",
    "qb",
    "qb!",
    "qb-",
    "qn+",
    "qb+",
    "qr",
    "passive",
    "unattended",
    "suppressmsgboxes",
    "force-uninstall",
    "verysilent",
];
const SILENT_STARTS: [&str; 2] = ["silent", "quiet"];

/// The longest command that is started: the question shows all of it, and nobody reads more.
pub const MOST_SHOWN: usize = 1_000;

/// What is started for one entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    pub file: PathBuf,
    pub arguments: String,
    /// The folder it is started in: its own.
    pub folder: PathBuf,
    /// For Windows' installer, which also says how it ended: its own name for the product.
    pub product: Option<String>,
}

impl Start {
    /// The whole command, for the question.
    pub fn command(&self) -> String {
        let file = self.file.display();
        match self.arguments.as_str() {
            "" => format!("\"{file}\""),
            arguments => format!("\"{file}\" {arguments}"),
        }
    }
}

/// What the rules need to know of this Mister Cleaner.
#[derive(Clone, Copy)]
pub struct Here<'a> {
    /// The Windows folder, from Windows itself: a variable may be anybody's.
    pub windows: &'a Path,
    /// With an administrator's rights: whether only administrators can change a file and the
    /// folders it is in. What is started gets those rights too, and Windows asks nobody.
    pub raised: Option<&'a dyn Fn(&Path) -> bool>,
}

/// Why no uninstaller is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cant {
    /// The entry is no longer there.
    Gone,
    /// The entry isn't what the list showed.
    Changed,
    /// The entry couldn't be read.
    EntryUnread,
    /// The program says that it can't be uninstalled.
    NoRemove,
    /// The uninstaller isn't there.
    Missing,
    /// It couldn't be looked at.
    Unread,
    Elsewhere,
    Online,
    /// Its path has a name that Windows takes for another, and which is meant can't be told.
    Misread,
    /// The entry names no program.
    NoProgram,
    /// It is a script, or a library's function that starts whatever it is told.
    Script,
    /// It is one of Windows' own programs that do whatever they are told, or a copy of one.
    Tool,
    /// It is in the Windows folder and isn't known here.
    InWindows,
    /// The command has characters in it that the question couldn't show.
    Unshown,
    TooLong,
    /// The command removes the program without asking.
    Silent,
    /// Windows' installer has no record of the product, or it can't be read.
    NoProduct,
    /// Windows' installer knows the product by another name.
    OtherProduct,
    /// More than one program fits the command.
    Several,
    /// It would get an administrator's rights, and may not.
    Raised,
    /// The same for a file or folder it is told about, or an argument that can't be judged.
    RaisedArgument,
}

impl Cant {
    /// In plain words, beside the button.
    pub fn why(self) -> &'static str {
        match self {
            Cant::Gone => "This program is no longer in Windows' list.",
            Cant::Changed => "This program's entry has changed since the list was read.",
            Cant::EntryUnread => "This program's entry couldn't be read.",
            Cant::NoRemove => "This program says that it can't be uninstalled.",
            Cant::Missing => "This program's uninstaller is gone.",
            Cant::Unread => "This program's uninstaller couldn't be looked at.",
            Cant::Elsewhere => {
                "This program's uninstaller isn't on this PC's drives, so it isn't started."
            }
            Cant::Online => "This program's uninstaller is kept online only.",
            Cant::Misread => {
                "The path of this program's uninstaller has a name in it that Windows reads as \
                 another one, so it isn't started."
            }
            Cant::NoProgram => "This program's entry names no uninstaller that can be started.",
            Cant::Script => {
                "This program is uninstalled by a script. Mister Cleaner starts no scripts: use \
                 Windows' own list of programs."
            }
            Cant::Tool => {
                "This program is uninstalled by one of Windows' own tools, which does whatever it is \
                 told. Mister Cleaner doesn't start it: uninstall this program from Windows' own \
                 list of programs."
            }
            Cant::InWindows => {
                "This program's uninstaller is in Windows' own folder, and Mister Cleaner doesn't know \
                 it, so it isn't started: uninstall this program from Windows' own list of programs."
            }
            Cant::Unshown => {
                "This program's uninstall command has characters in it that can't be shown, so it \
                 isn't started."
            }
            Cant::TooLong => "This program's uninstall command is too long.",
            Cant::Silent => {
                "This program's uninstall command removes it without asking. Mister Cleaner doesn't \
                 start such commands: uninstall it in Windows' Settings, under Apps (before Windows \
                 10: Control Panel, Programs)."
            }
            Cant::NoProduct => {
                "Windows' installer has no name for this program, so what would be removed can't be \
                 told. Nothing is started."
            }
            Cant::OtherProduct => {
                "Windows' installer knows this program by another name, so something else might be \
                 removed. Nothing is started."
            }
            Cant::Several => {
                "This program's uninstall command fits more than one program, so none is started."
            }
            Cant::Raised => {
                "Mister Cleaner was started as administrator, and this uninstaller would get the \
                 same rights. Start Mister Cleaner normally to uninstall this program."
            }
            Cant::RaisedArgument => {
                "Mister Cleaner was started as administrator, and other programs may be able to \
                 change what this uninstall command names. Nothing is started. Start Mister Cleaner \
                 normally, or use Windows' own list of programs."
            }
        }
    }
}

impl From<Found> for Cant {
    fn from(found: Found) -> Cant {
        match found {
            Found::Missing | Found::NoSuchName => Cant::Missing,
            Found::Unread => Cant::Unread,
            Found::Elsewhere => Cant::Elsewhere,
            Found::Online => Cant::Online,
            Found::Misread => Cant::Misread,
            Found::TooLong => Cant::TooLong,
            Found::File(_) | Found::Folder | Found::NoFile => Cant::NoProgram,
        }
    }
}

/// What uninstalls `p`, from its entry as it is now.
pub fn start(p: &Program, here: Here, pc: &dyn Pc) -> Result<Start, Cant> {
    let (hive, key) = &p.at;
    let values = pc.values(*hive, &format!(r"{UNINSTALL}\{key}"));
    let v = Values(values.map_err(|_| Cant::EntryUnread)?);
    let now = program(*hive, "", key, &v, pc).ok_or(Cant::Gone)?;
    if !same(p, &now) {
        return Err(Cant::Changed);
    }
    if v.number("NoRemove") == Some(1) {
        return Err(Cant::NoRemove);
    }
    // Any program of the account can write its entries.
    if here.raised.is_some() && *hive == Hive::Account {
        return Err(Cant::Raised);
    }
    // The program's own command, silent by itself. It is never changed, so it isn't started; the
    // other command Windows keeps, for silent uninstalls alone, isn't even read.
    if v.text("UninstallString").is_some_and(is_silent) {
        return Err(Cant::Silent);
    }
    // Windows' installer is told the product, not what the entry says: that often opens "change".
    if v.number("WindowsInstaller") == Some(1) && product(key).is_some() {
        return installer(&p.name, key, format!("/X{key}"), here, pc);
    }
    if v.too_long("UninstallString") {
        return Err(Cant::TooLong);
    }
    let line = v.text("UninstallString").ok_or(Cant::NoProgram)?;
    let (file, arguments) = match command::to_start(line, pc) {
        Line::One(file, arguments) => (file, arguments),
        Line::Several => return Err(Cant::Several),
        Line::Not(found) => return Err(found.into()),
    };
    let file = as_it_is(&file, pc)?;
    let (name, ending) = (file.file_stem(), file.extension());
    if one_of(&SCRIPTS, ending) {
        return Err(Cant::Script);
    }
    if one_of(&RUNNERS, name) {
        return Err(Cant::Tool);
    }
    let old = is_old(&file, here.windows);
    let judged = one_of(&["msiexec", "rundll32"], name) && is_system(&file, here.windows);
    if carries(&file, here.windows) && !old && !judged {
        return Err(Cant::InWindows);
    }
    if !one_of(&STARTED, ending) {
        return Err(Cant::NoProgram);
    }
    // With its variables in place: they may have held the option.
    if is_silent(&arguments) {
        return Err(Cant::Silent);
    }
    if old {
        arguments::of_an_old_one(&arguments, pc)?;
    }
    // Windows' installer named in the command: only for a product and nothing more, never for a
    // package's file.
    if one_of(&["msiexec"], name) {
        let code = code_in(&arguments).ok_or(Cant::NoProgram)?;
        return installer(&p.name, code, arguments.clone(), here, pc);
    }
    if let Some(only_administrators) = here.raised
        && (!says_it_all(line) || carries(&file, here.windows) || !only_administrators(&file))
    {
        return Err(Cant::Raised);
    }
    let folder = file.parent().unwrap_or(&file);
    if let Some(only_administrators) = here.raised
        && !arguments::all_kept(&arguments, folder, pc, only_administrators)
    {
        return Err(Cant::RaisedArgument);
    }
    // What `rundll32` carries is the program here: a library that is on this PC.
    if one_of(&["rundll32"], name) {
        let (library, function) = arguments::library(&arguments)?;
        let library = carried(&file, library, here.windows, pc)?;
        let low = arguments.to_lowercase();
        let good = if one_of(&[CARRIED], library.file_name()) {
            is_system(&library, here.windows) && function == CARRIED_FOR
        } else {
            !carries(&library, here.windows)
        };
        if !good || CARRIERS.iter().any(|c| low.contains(c)) {
            return Err(Cant::Script);
        }
    }
    let start = started(file, arguments);
    let command = start.command();
    if command.chars().count() > MOST_SHOWN {
        return Err(Cant::TooLong);
    }
    if !shows(&command) {
        return Err(Cant::Unshown);
    }
    Ok(start)
}

/// The library that `rundll32` at `file` surely loads for the text `library`: by its full path with
/// its ending, or [`CARRIED`] by its name alone. Any other text Windows looks for in several folders,
/// or adds an ending to.
fn carried(file: &Path, library: &str, windows: &Path, pc: &dyn Pc) -> Result<PathBuf, Cant> {
    let path = if library.eq_ignore_ascii_case(CARRIED) && carries(file, windows) {
        // Looked for beside `rundll32` first.
        file.with_file_name(CARRIED)
    } else {
        PathBuf::from(library)
    };
    let ending = path.extension();
    if !path.is_absolute() || !ending.is_some_and(|e| e.eq_ignore_ascii_case("dll")) {
        return Err(Cant::Script);
    }
    match file_to_start(&path, pc) {
        // `rundll32` gets the text, not what a link in it led to when it was judged.
        Found::File(found) if low(&found) == low(&path) => as_it_is(&found, pc),
        Found::File(_) => Err(Cant::Misread),
        other => Err(other.into()),
    }
}

/// Windows' own installer with `arguments`, which name the product `code`: only when it knows that
/// product by the `name` the person sees.
fn installer(
    name: &str,
    code: &str,
    arguments: String,
    here: Here,
    pc: &dyn Pc,
) -> Result<Start, Cant> {
    let names = products_names(code, pc);
    let known = names.first().ok_or(Cant::NoProduct)?.clone();
    if names.iter().any(|n| n != name) {
        return Err(Cant::OtherProduct);
    }
    let file = here.windows.join("System32").join("msiexec.exe");
    match file_to_start(&file, pc) {
        Found::File(file) => Ok(Start {
            product: Some(known),
            ..started(file, arguments)
        }),
        other => Err(other.into()),
    }
}

/// Windows' installer's names for the product `code`, one for each account it is installed for (one
/// of them stands for the whole computer), from its own records: only administrators write them,
/// unlike what an account's part of the registry says. Another account's may be closed to this one.
fn products_names(code: &str, pc: &dyn Pc) -> Vec<String> {
    const RECORDS: &str = r"Software\Microsoft\Windows\CurrentVersion\Installer\UserData";
    let Some(packed) = product(code) else {
        return Vec::new();
    };
    let accounts = pc.keys(Hive::Machine, RECORDS).unwrap_or_default();
    let records = accounts.iter().filter_map(|account| {
        let key = format!(r"{RECORDS}\{account}\Products\{packed}\InstallProperties");
        let v = Values(pc.values(Hive::Machine, &key).ok()?);
        // Without a name it is a product all the same, and not the one that is seen.
        (!v.0.is_empty()).then(|| v.shown("DisplayName").unwrap_or_default())
    });
    records.collect()
}

/// The product's code when the arguments of Windows' installer are that and nothing more:
/// `/I{...}`, `/X {...}`, `/x "{...}"`. With anything else it may not ask, or do something else.
fn code_in(arguments: &str) -> Option<&str> {
    let option = arguments.get(..2)?;
    let known = ["/i", "/x", "-i", "-x"];
    let known = known.iter().any(|k| option.eq_ignore_ascii_case(k));
    let code = arguments[2..].trim();
    let code = match code.strip_prefix('"') {
        Some(quoted) => quoted.strip_suffix('"')?,
        None => code,
    };
    (known && product(code).is_some()).then_some(code)
}

/// Whether a command tells an uninstaller not to ask. Rather once too often: such a program is
/// uninstalled from Windows' own list.
fn is_silent(command: &str) -> bool {
    let quiet = |option: &str| {
        let low = option.trim_start_matches('-').to_lowercase();
        let name = low.split(['=', ':']).next().unwrap_or_default();
        SILENT.contains(&name) || SILENT_STARTS.iter().any(|s| name.starts_with(s))
    };
    let words = command.split(|c: char| c.is_whitespace() || c == '"');
    words.map(|w| w.trim_end_matches('\\')).any(|word| {
        // `/s/v/qn` is three options.
        match word.strip_prefix('/') {
            Some(rest) => rest.split('/').any(quiet),
            // `--mode unattended`
            None => {
                word.eq_ignore_ascii_case("unattended") || (word.starts_with('-') && quiet(word))
            }
        }
    })
}

/// Whether the entry is still in Windows' list: none when it can't be read.
pub fn is_listed(p: &Program, pc: &dyn Pc) -> Option<bool> {
    let (hive, key) = &p.at;
    // The list shows an entry that both of the computer's views have once.
    let twin = (*hive == Hive::Machine && pc.has_32_bit_view()).then_some(Hive::Machine32);
    for hive in [Some(*hive), twin].into_iter().flatten() {
        let values = pc.values(hive, &format!(r"{UNINSTALL}\{key}")).ok()?;
        let there = program(hive, "", key, &Values(values), pc);
        if there.is_some_and(|now| hive == p.at.0 || now.name == p.name) {
            return Some(true);
        }
    }
    Some(false)
}

/// After the yes: `asked` again, when it is still what would be started.
pub fn again(p: &Program, asked: &Start, here: Here, pc: &dyn Pc) -> Result<Start, Cant> {
    let now = start(p, here, pc)?;
    if now == *asked {
        Ok(now)
    } else {
        Err(Cant::Changed)
    }
}

fn started(file: PathBuf, arguments: String) -> Start {
    Start {
        folder: file.parent().map(Path::to_path_buf).unwrap_or_default(),
        file,
        arguments,
        product: None,
    }
}

/// Whether two readings of an entry show the same program with the same uninstaller.
fn same(a: &Program, b: &Program) -> bool {
    a.name == b.name
        && a.publisher == b.publisher
        && a.version == b.version
        && a.icon.uninstaller == b.icon.uninstaller
        && a.icon.product == b.icon.product
}

/// Whether a line names its program by its full path and holds no variable: the account can change
/// what a variable says, and where a bare name is looked for.
fn says_it_all(line: &str) -> bool {
    let path = line.trim_start().trim_start_matches('"').as_bytes();
    !line.contains('%') && path.get(1) == Some(&b':') && matches!(path.get(2), Some(b'\\' | b'/'))
}

fn one_of(all: &[&str], name: Option<&OsStr>) -> bool {
    name.is_some_and(|n| all.iter().any(|a| n.eq_ignore_ascii_case(a)))
}

/// The file at `path` by the path it really has: a short name (`POWERS~1.EXE`) says nothing, and a
/// drive's letter may stand for the Windows folder.
fn as_it_is(path: &Path, pc: &dyn Pc) -> Result<PathBuf, Cant> {
    let real = pc.final_path(path).ok_or(Cant::Unread)?;
    if is_local(&real, pc) {
        Ok(real)
    } else {
        Err(Cant::Elsewhere)
    }
}

/// Whether `file` is directly in one of the folders where Windows keeps its own programs and
/// libraries. In others below the Windows folder any program may write.
fn is_system(file: &Path, windows: &Path) -> bool {
    let folder = file.parent().map(low);
    ["System32", "SysWOW64"]
        .iter()
        .any(|name| folder == Some(low(&windows.join(name))))
}

/// Whether `file` is an old uninstaller in the Windows folder itself. What it does comes from a file
/// that its arguments name ([`arguments::of_an_old_one`]).
fn is_old(file: &Path, windows: &Path) -> bool {
    let name = file.file_stem();
    let low_name = name.unwrap_or_default().to_string_lossy().to_lowercase();
    let with_language = |start: &&str| {
        let number = low_name.strip_prefix(*start);
        number.is_some_and(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    file.parent()
        .is_some_and(|folder| low(folder) == low(windows))
        && (one_of(&OLD, name) || OLD_WITH_A_LANGUAGE.iter().any(with_language))
}

/// Whether `file` is one of Windows' own programs: as an uninstaller it only carries something
/// else (`rundll32`, `cmd`, a script's program), which would have to be judged as well.
fn carries(file: &Path, windows: &Path) -> bool {
    low(file).starts_with(low(windows))
}

/// A path without its letter case: two that are equal so are one for Windows.
fn low(path: &Path) -> PathBuf {
    path.to_string_lossy().to_lowercase().into()
}

#[cfg(test)]
mod tests;
