//! Account folders hidden in the log's lines. A cleaner walks the folders where people keep
//! their files (its own account's, and other accounts' in a clean for every user), and a path
//! names whose folder it is.
//!
//! The rule, by the paths' text (the crate has no `unsafe`): the folder name right
//! after a folder that holds accounts' folders (`C:\Users`) is an account's name. This account's
//! home folder shows as `~`, whether written in its long form or in the short (8.3) form its own
//! `TEMP` holds; any other account's name shows as `<user>`, its root kept, so a line still says
//! it was another account's folder. The folders that are no one's (`Public`, `Default`, `All
//! Users`) stay as they are.
//!
//! A folder may be written by another path than its variable's: a folder held open gives its
//! real path, links resolved (the data folder's, on a profile moved to another disk by a
//! junction: `D:\<name>\...` for `C:\Users\<name>\...`), and a share's path may come as
//! `\\?\UNC\server\share\...`. This account's folders are found by those too
//! ([`Homes::of_this_account`] asks the disk once, when the log starts).
//!
//! An account's SID (`S-1-5-21-...`, Microsoft's accounts' `S-1-12-1-...`) says whose it is too: it
//! shows as `<account>`. The ones every Windows has (`S-1-5-32-544`) stay.

use std::ffi::OsString;

/// What another account's folder name shows as.
pub const OTHER: &str = "<user>";

/// What an account's SID shows as.
const SID: &str = "<account>";

/// The end of the account's SID that starts at `at`, if one does.
fn sid_at(t: &[u8], at: usize) -> Option<usize> {
    if at > 0 && t[at - 1].is_ascii_alphanumeric() {
        return None;
    }
    let numbers = ["S-1-5-21-", "S-1-12-1-"]
        .iter()
        .find_map(|start| prefix_at(t, at, start.as_bytes()))?;
    let digits = |b: &&u8| b.is_ascii_digit() || **b == b'-';
    let mut end = numbers + t[numbers..].iter().take_while(digits).count();
    while t[end - 1] == b'-' {
        end -= 1;
    }
    (end > numbers).then_some(end)
}

/// The account folders a log hides, read from one account's variables.
#[derive(Clone, Debug, Default)]
pub struct Homes {
    /// This account's home folder, in its long form and the short forms its own variables hold,
    /// longest first, each with whether a root holds it.
    homes: Vec<(String, bool)>,
    /// Folders that hold accounts' folders (`C:\Users`, `/home`).
    roots: Vec<String>,
    /// This account's folder name, long and short.
    mine: Vec<String>,
    /// Names under a root that are no one's account.
    shared: Vec<String>,
}

impl Homes {
    /// This process's account, its folders also by their real paths ([`real_path`]).
    pub fn of_this_account() -> Homes {
        Homes::from_vars_and_links(|k| std::env::var_os(k), real_path)
    }

    /// The account whose variables `var` gives: `USERPROFILE` (or `HOME`) is its home, `TEMP`,
    /// `TMP`, `LOCALAPPDATA` and `APPDATA` may hold its short form (everything before
    /// `\AppData`), and `PUBLIC` is the shared folder beside the accounts'.
    pub fn from_vars(var: impl Fn(&str) -> Option<OsString>) -> Homes {
        Homes::from_vars_and_links(var, |_| None)
    }

    /// [`Homes::from_vars`], with `real` giving the path a folder really has, links resolved: a
    /// profile moved to another disk by a junction (`C:\Users\<name>` is `D:\<name>`) shows in
    /// a line by that path too (a folder held open gives its real path, as the data folder's
    /// does). `None` when it has no other.
    ///
    /// Asked of the home folders, of the application data folders (that folder alone may have
    /// moved: its real path's part before `\AppData` is a home too) and of the folders that hold
    /// accounts' folders (moved as a whole, the other accounts in it are found there too). The
    /// folder a moved home is in isn't taken for one that holds accounts' folders: a profile moved
    /// to `D:\Data\Ann` doesn't hide every folder in `D:\Data`.
    pub fn from_vars_and_links(
        var: impl Fn(&str) -> Option<OsString>,
        real: impl Fn(&str) -> Option<String>,
    ) -> Homes {
        let text = |k: &str| {
            var(k)
                .map(|v| trim(&v.to_string_lossy()).to_owned())
                .filter(|v| !v.is_empty())
        };
        let real = |p: &str| real(p).map(|r| trim(&r).to_owned());
        let mut homes: Vec<String> = ["USERPROFILE", "HOME"]
            .into_iter()
            .filter_map(text)
            .collect();
        let data: Vec<String> = ["TEMP", "TMP", "LOCALAPPDATA", "APPDATA"]
            .into_iter()
            .filter_map(text)
            .collect();
        homes.extend(
            data.iter()
                .filter_map(|d| before_appdata(d))
                .map(str::to_owned),
        );
        let mut moved: Vec<String> = homes.iter().filter_map(|h| real(h)).collect();
        moved.extend(
            data.iter()
                .filter_map(|d| real(d))
                .filter_map(|d| before_appdata(&d).map(str::to_owned)),
        );
        // Too short to replace safely ("/", "C:").
        homes.retain(|h| h.len() >= 3);
        dedup(&mut homes);

        let mut shared: Vec<String> = ["Public", "Default", "Default User", "All Users"]
            .map(String::from)
            .to_vec();
        let mut roots: Vec<String> = homes.iter().filter_map(|h| parent(h)).collect();
        if let Some(public) = text("PUBLIC") {
            roots.extend(parent(&public));
            shared.extend(name(&public));
        }
        let moved_roots: Vec<String> = roots.iter().filter_map(|r| real(r)).collect();
        roots.extend(moved_roots);
        let mut roots: Vec<String> = roots.into_iter().flat_map(spellings).collect();
        roots.retain(|r| is_root(r));
        dedup(&mut roots);
        homes.extend(moved);
        let mut homes: Vec<String> = homes.into_iter().flat_map(spellings).collect();
        homes.retain(|h| h.len() >= 3);
        dedup(&mut homes);
        homes.sort_by_key(|h| std::cmp::Reverse(h.len()));
        let mut mine: Vec<String> = homes.iter().filter_map(|h| name(h)).collect();
        dedup(&mut mine);
        dedup(&mut shared);
        let homes = homes
            .into_iter()
            .map(|h| {
                let held = parent(&h).is_some_and(|p| roots.iter().any(|r| same_path(r, &p)));
                (h, held)
            })
            .collect();
        Homes {
            homes,
            roots,
            mine,
            shared,
        }
    }

    /// Nothing to hide (no variable gave a home folder).
    pub fn is_empty(&self) -> bool {
        self.homes.is_empty() && self.roots.is_empty()
    }

    /// `text` with this account's home folder as `~` and other accounts' names as `<user>`: in
    /// paths of either kind of separator, in any letter case (Windows' paths ignore it), with
    /// the `\\?\` prefix, and as `Debug` writes a path too (each `\` doubled). A name is a whole
    /// folder name: home `…\ann` leaves `…\anna` and `…\ann (2)` alone, as another account's.
    pub fn scrub(&self, text: &str) -> String {
        let t = text.as_bytes();
        let mut out = String::with_capacity(text.len());
        let (mut at, mut from) = (0, 0);
        // Each match starts on an ASCII byte or the first byte of a character (the folders' first
        // bytes are) and ends before an ASCII byte or at the end, so every slice below is on
        // character boundaries.
        'scan: while at < t.len() {
            if let Some(end) = sid_at(t, at) {
                out.push_str(&text[from..at]);
                out.push_str(SID);
                (at, from) = (end, end);
                continue;
            }
            for (home, held) in &self.homes {
                if let Some(end) = prefix_at(t, at, home.as_bytes())
                    && self.ends_home(t, end, *held)
                {
                    out.push_str(&text[from..at]);
                    out.push('~');
                    (at, from) = (end, end);
                    continue 'scan;
                }
            }
            for root in &self.roots {
                let Some(start) =
                    prefix_at(t, at, root.as_bytes()).and_then(|end| separator_at(t, end))
                else {
                    continue;
                };
                let end = self.name_end(t, start);
                let name = &text[start..end];
                if name.is_empty() || self.shared.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                    continue;
                }
                out.push_str(&text[from..at]);
                if self.mine.iter().any(|m| m.eq_ignore_ascii_case(name)) {
                    out.push('~');
                } else {
                    out.push_str(&text[at..start]);
                    out.push_str(OTHER);
                }
                (at, from) = (end, end);
                continue 'scan;
            }
            at += 1;
        }
        out.push_str(&text[from..]);
        out
    }

    /// A home or a root starts at `at` (the next path on a line).
    fn starts_folder(&self, t: &[u8], at: usize) -> bool {
        let starts = |p: &String| prefix_at(t, at, p.as_bytes()).is_some();
        self.homes.iter().any(|(h, _)| starts(h)) || self.roots.iter().any(starts)
    }

    /// The end of the name that starts at `at`: up to a byte no name holds or the start of the
    /// next home or root on the line, without the drive letter of a next path (`, D:\…`) and
    /// without the dots and spaces Windows doesn't allow at a name's end (a sentence's full
    /// stop).
    fn name_end(&self, t: &[u8], at: usize) -> usize {
        let mut end = at;
        while end < t.len() && !ends_a_name(t[end]) && !(end > at && self.starts_folder(t, end)) {
            end += 1;
        }
        if t.get(end) == Some(&b':')
            && end >= at + 2
            && t[end - 1].is_ascii_alphabetic()
            && !t[end - 2].is_ascii_alphanumeric()
        {
            end -= 1;
        }
        while end > at && matches!(t[end - 1], b'.' | b' ') {
            end -= 1;
        }
        end
    }

    /// This account's home folder found up to `end` ends there. Under a root, its name must end
    /// as a name does (`Ann (2)` is another account's); a home no root holds (`D:\Ann`,
    /// `/root`) ends wherever its name can't go on (`D:\Ann, 3 files`).
    fn ends_home(&self, t: &[u8], end: usize, held: bool) -> bool {
        if held {
            return self.name_end(t, end) == end;
        }
        match t.get(end) {
            Some(&b) => !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || !b.is_ascii()),
            None => true,
        }
    }
}

/// The path the folder `path` really has, links resolved (a junction, a symbolic link, a moved
/// profile's), in the form a final path takes without its `\\?\` ([`plain`]); `None` when it
/// isn't there or can't be opened.
pub(crate) fn real_path(path: &str) -> Option<String> {
    let real = std::fs::canonicalize(path).ok()?;
    Some(plain(&real.to_string_lossy()))
}

/// `path` without the `\\?\` a final path starts with: `\\?\D:\x` is `D:\x`, and
/// `\\?\UNC\server\share\x` is `\\server\share\x`.
fn plain(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
}

/// `path`, and a share's path (`\\server\share\...`) also as a final path writes it after its
/// `\\?\` (`UNC\server\share\...`): the log may hold either.
fn spellings(path: String) -> Vec<String> {
    let unc = path
        .strip_prefix(r"\\")
        .filter(|rest| !rest.starts_with(['?', '.']))
        .map(|rest| format!(r"UNC\{rest}"));
    std::iter::once(path).chain(unc).collect()
}

/// Two paths name the same folder (letter case and separators aside).
fn same_path(a: &str, b: &str) -> bool {
    let key = |p: &str| p.replace('/', "\\").to_ascii_lowercase();
    key(a) == key(b)
}

fn is_separator(b: u8) -> bool {
    b == b'\\' || b == b'/'
}

/// A byte that can't be in a Windows file or folder name: it ends a name in a line.
fn ends_a_name(b: u8) -> bool {
    b < 0x20 || b"\\/:*?\"<>|".contains(&b)
}

fn trim(path: &str) -> &str {
    path.trim_end_matches(['\\', '/'])
}

/// The folder a path is in, if it has one.
fn parent(path: &str) -> Option<String> {
    let path = trim(path);
    let cut = path.rfind(['\\', '/'])?;
    Some(trim(&path[..cut]).to_owned())
}

/// The last name of a path.
fn name(path: &str) -> Option<String> {
    let path = trim(path);
    let name = &path[path.rfind(['\\', '/']).map_or(0, |c| c + 1)..];
    (!name.is_empty()).then(|| name.to_owned())
}

/// A folder named past its drive (`C:\Users`, `/home`): never `/`, `C:` or `\\?\C:` alone,
/// under which every first folder name would be hidden.
fn is_root(path: &str) -> bool {
    path.split(['\\', '/'])
        .any(|part| !part.is_empty() && part != "?" && part != "." && !part.ends_with(':'))
}

/// The part of `path` before its `\AppData` folder: the home folder, in `TEMP` often in its short
/// (8.3) form.
fn before_appdata(path: &str) -> Option<&str> {
    let lower = path.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("appdata") {
        let at = from + found;
        let after = lower.as_bytes().get(at + "appdata".len());
        if at > 0
            && is_separator(lower.as_bytes()[at - 1])
            && after.is_none_or(|&b| is_separator(b))
        {
            return Some(trim(&path[..at - 1])).filter(|h| !h.is_empty());
        }
        from = at + 1;
    }
    None
}

fn dedup(list: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::new();
    list.retain(|item| {
        let key = item.replace('/', "\\").to_ascii_lowercase();
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
}

/// Where the folder `p` found at `t[at..]` ends, or None when it isn't there: as written, or as
/// `Debug` writes it (each `\` doubled), or a mix of both (a line made of pieces written each way).
/// Each run of separators is told apart as a whole rather than guessed at one by one: a share's
/// path starts with two (`\\server\share`), which a guess would take for one doubled.
fn prefix_at(t: &[u8], mut at: usize, p: &[u8]) -> Option<usize> {
    let mut i = 0;
    while let Some(&want) = p.get(i) {
        if is_separator(want) {
            let run = p[i..].iter().take_while(|&&b| is_separator(b)).count();
            let got = t.get(at..)?.iter().take_while(|&&b| is_separator(b));
            let doubled = got.clone().take(2 * run).filter(|&&b| b == b'\\').count() == 2 * run;
            if doubled {
                at += 2 * run;
            } else if got.count() >= run {
                at += run;
            } else {
                return None;
            }
            i += run;
            continue;
        }
        let &got = t.get(at)?;
        if got.eq_ignore_ascii_case(&want) || (want == b':' && got == b'$') {
            // `C$` is drive C: in a share's path (`\\host\C$\Users\…`).
            at += 1;
            i += 1;
        } else {
            return None;
        }
    }
    Some(at)
}

/// Past the separator at `at` (`\`, `/`, or `\\` as `Debug` writes it), if there is one.
fn separator_at(t: &[u8], at: usize) -> Option<usize> {
    match (t.get(at), t.get(at + 1)) {
        (Some(b'\\'), Some(b'\\')) => Some(at + 2),
        (Some(&b), _) if is_separator(b) => Some(at + 1),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// An account whose variables are `vars`.
    fn account(vars: &[(&str, &str)]) -> Homes {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), OsString::from(v)))
            .collect();
        Homes::from_vars(|k| vars.get(k).cloned())
    }

    /// An account like this machine's: a long name with a space, its short form in `TEMP`.
    fn mega() -> Homes {
        account(&[
            ("USERPROFILE", r"C:\Homes\Ann Lee"),
            ("TEMP", r"C:\Homes\ANNLEE~1\AppData\Local\Temp"),
            ("TMP", r"C:\Homes\ANNLEE~1\AppData\Local\Temp"),
            ("LOCALAPPDATA", r"C:\Homes\Ann Lee\AppData\Local"),
            ("PUBLIC", r"C:\Homes\Public"),
        ])
    }

    #[test]
    fn this_accounts_home_shows_as_a_tilde_in_every_form() {
        let homes = mega();
        for (text, want) in [
            (r"C:\Homes\Ann Lee\AppData\x.tmp", r"~\AppData\x.tmp"),
            ("C:/Homes/Ann Lee/AppData/x.tmp", "~/AppData/x.tmp"),
            // The short (8.3) form, as TEMP holds it: a cleaner's first target.
            (
                r"C:\Homes\ANNLEE~1\AppData\Local\Temp\x.tmp",
                r"~\AppData\Local\Temp\x.tmp",
            ),
            (r"c:\homes\annlee~1\x", r"~\x"),
            // Windows' paths ignore the letter case.
            (r"c:\homes\ann lee\Desktop", r"~\Desktop"),
            // As `{:?}` or tracing's `?path` writes it, and with the long-path prefix.
            (r#""C:\\Homes\\Ann Lee\\Desktop""#, r#""~\\Desktop""#),
            (r"\\?\C:\Homes\Ann Lee\Desktop", r"\\?\~\Desktop"),
            (r"C:\Homes\Ann Lee", "~"),
            (r"C:\Homes\Ann Lee.", "~."),
            (
                r#"from "C:\Homes\Ann Lee" and C:\Homes\Ann Lee\b"#,
                r#"from "~" and ~\b"#,
            ),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
    }

    #[test]
    fn other_accounts_show_as_user() {
        let homes = mega();
        for (text, want) in [
            (r"C:\Homes\Bob\AppData\x", r"C:\Homes\<user>\AppData\x"),
            (r"C:\Homes\BOBSMI~1\x", r"C:\Homes\<user>\x"),
            (r#""C:\\Homes\\Bob\\x""#, r#""C:\\Homes\\<user>\\x""#),
            ("C:/Homes/Bob Smith", "C:/Homes/<user>"),
            // A folder whose name only starts like this account's is another's, whole.
            (r"C:\Homes\Ann Lee (2)\x", r"C:\Homes\<user>\x"),
            (r"C:\Homes\Ann Lee.CORP\x", r"C:\Homes\<user>\x"),
            (r"C:\Homes\Ann Leeds\x", r"C:\Homes\<user>\x"),
            (r"C:\Homes\Ann_Lee\x", r"C:\Homes\<user>\x"),
            // Its name runs to the end of the line, or to a character no name holds.
            (r"cleaned C:\Homes\Bob", r"cleaned C:\Homes\<user>"),
            (r"cleaned C:\Homes\Bob.", r"cleaned C:\Homes\<user>."),
            (r#"("C:\Homes\Bob")"#, r#"("C:\Homes\<user>")"#),
            (r"a|C:\Homes\Bob|b", r"a|C:\Homes\<user>|b"),
            (r"C:\Homes\Bob, 3 files", r"C:\Homes\<user>"),
            // The folders that are no one's stay.
            (
                r"C:\Homes\Public\Desktop\x.lnk",
                r"C:\Homes\Public\Desktop\x.lnk",
            ),
            (
                r"C:\Homes\Default\NTUSER.DAT",
                r"C:\Homes\Default\NTUSER.DAT",
            ),
            (r"C:\Homes\All Users\x", r"C:\Homes\All Users\x"),
            // The root alone, or another drive's: nothing to hide.
            (r"C:\Homes", r"C:\Homes"),
            (r"C:\Homes\", r"C:\Homes\"),
            (r"D:\Homes\Bob\x", r"D:\Homes\Bob\x"),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
    }

    #[test]
    fn every_path_on_a_line_is_hidden() {
        let homes = mega();
        for (text, want) in [
            // A name that ends a path runs to the next path, never into it: the words between
            // them go with the name (hiding too much is the safe side).
            (
                r"moved C:\Homes\Bob, then C:\Homes\Ann Lee\Documents\secret.docx",
                r"moved C:\Homes\<user> ~\Documents\secret.docx",
            ),
            (
                r"profile C:\Homes\Bob and C:\Homes\Carol\x",
                r"profile C:\Homes\<user> C:\Homes\<user>\x",
            ),
            (
                r"C:\Homes\Bob C:\Homes\ANNLEE~1\x C:\Homes\Carol Ray",
                r"C:\Homes\<user> ~\x C:\Homes\<user>",
            ),
            (r"C:\Homes\Bob, D:\x", r"C:\Homes\<user> D:\x"),
            (r"C:\Homes\Ann Lee, then D:\x", r"C:\Homes\<user> D:\x"),
            // A share's path to a drive.
            (r"\\host\C$\Homes\Ann Lee\x", r"\\host\~\x"),
            (
                r"\\?\UNC\host\C$\Homes\Bob\x",
                r"\\?\UNC\host\C$\Homes\<user>\x",
            ),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
    }

    /// An account like [`mega`]'s whose folders have real paths of their own (`real`: the link
    /// path, the path it leads to).
    fn moved(real: &'static [(&'static str, &'static str)]) -> Homes {
        let vars: HashMap<&str, &str> = [
            ("USERPROFILE", r"C:\Homes\Ann Lee"),
            ("TEMP", r"C:\Homes\ANNLEE~1\AppData\Local\Temp"),
            ("LOCALAPPDATA", r"C:\Homes\Ann Lee\AppData\Local"),
            ("APPDATA", r"C:\Homes\Ann Lee\AppData\Roaming"),
            ("PUBLIC", r"C:\Homes\Public"),
        ]
        .into_iter()
        .collect();
        Homes::from_vars_and_links(
            |k| vars.get(k).map(OsString::from),
            |p| {
                real.iter()
                    .find(|(link, _)| link.eq_ignore_ascii_case(p))
                    .map(|(_, to)| to.to_string())
            },
        )
    }

    /// A profile moved to another disk by a junction: a folder held open gives its real path (the
    /// data folder's), and that path shows as `~` too, in every spelling a line may have.
    #[test]
    fn a_moved_profile_shows_as_a_tilde_by_its_real_path() {
        let homes = moved(&[(r"C:\Homes\Ann Lee", r"D:\Ann Lee")]);
        for (text, want) in [
            (
                r"data folder: D:\Ann Lee\AppData\Roaming\MisterCleaner",
                r"data folder: ~\AppData\Roaming\MisterCleaner",
            ),
            (r"\\?\D:\Ann Lee\x", r"\\?\~\x"),
            (r"d:/ann lee/x", "~/x"),
            (r#""D:\\Ann Lee\\x""#, r#""~\\x""#),
            (r"D:\Ann Lee", "~"),
            (r"D:\Ann Lee, 3 files", "~, 3 files"),
            // The link's path as before.
            (r"C:\Homes\Ann Lee\x", r"~\x"),
            // A folder whose name only starts like it: no account's, left as it is.
            (r"D:\Ann Leeds\x", r"D:\Ann Leeds\x"),
            (r"D:\Ann Lee2\x", r"D:\Ann Lee2\x"),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
        // Its real folder holds no accounts: nothing else on D: is hidden.
        assert_eq!(homes.scrub(r"D:\Bob\x"), r"D:\Bob\x");
    }

    /// The folder of accounts' folders moved as a whole: the other accounts there show as
    /// `<user>` by its real path too.
    #[test]
    fn a_moved_folder_of_accounts_hides_the_others_there_too() {
        let homes = moved(&[
            (r"C:\Homes", r"D:\Homes"),
            (r"C:\Homes\Ann Lee", r"D:\Homes\Ann Lee"),
        ]);
        for (text, want) in [
            (r"D:\Homes\Ann Lee\x", r"~\x"),
            (r"D:\Homes\Bob\x", r"D:\Homes\<user>\x"),
            (r"D:\Homes\Public\x", r"D:\Homes\Public\x"),
            (r"C:\Homes\Bob\x", r"C:\Homes\<user>\x"),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
    }

    /// Only the application data moved (its folder a junction to another disk): its real path's
    /// home shows as `~`.
    #[test]
    fn moved_application_data_shows_as_a_tilde_by_its_real_path() {
        let homes = moved(&[
            (
                r"C:\Homes\Ann Lee\AppData\Roaming",
                r"E:\Ann\AppData\Roaming",
            ),
            (r"C:\Homes\Ann Lee\AppData\Local", r"E:\Ann\AppData\Local"),
        ]);
        assert_eq!(
            homes.scrub(r"E:\Ann\AppData\Roaming\MisterCleaner"),
            r"~\AppData\Roaming\MisterCleaner"
        );
        assert_eq!(homes.scrub(r"E:\Annex\x"), r"E:\Annex\x");
    }

    /// A home on a share (application data redirected to a server): also in the form a final
    /// path writes it, `\\?\UNC\server\share\...`.
    #[test]
    fn a_home_on_a_share_shows_as_a_tilde_in_its_long_form_too() {
        let homes = account(&[("APPDATA", r"\\srv\home$\Ann\AppData\Roaming")]);
        for (text, want) in [
            (r"\\srv\home$\Ann\AppData\Roaming\x", r"~\AppData\Roaming\x"),
            (r"\\?\UNC\srv\home$\Ann\x", r"\\?\~\x"),
            (r"\\srv\home$\Bob\x", r"\\srv\home$\<user>\x"),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
    }

    /// For real: a home reached through a junction (made here, in a temporary folder) is found
    /// by the path the junction leads to as well, as this account's own would be.
    #[cfg(windows)]
    #[test]
    fn a_home_behind_a_real_junction_is_found_by_its_real_path() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("disk").join("Ann Moved");
        std::fs::create_dir_all(&disk).unwrap();
        let accounts = tmp.path().join("accounts");
        std::fs::create_dir(&accounts).unwrap();
        let link = accounts.join("Ann");
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let made = std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(&link)
            .arg(&disk)
            .stdout(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .unwrap()
            .success();
        assert!(made, "the junction");
        let var = link.clone().into_os_string();
        let homes =
            Homes::from_vars_and_links(|k| (k == "USERPROFILE").then(|| var.clone()), real_path);
        // As a held folder's path is written: links resolved, long names, no `\\?\`.
        let held = plain(&std::fs::canonicalize(&disk).unwrap().to_string_lossy());
        let line = format!(r"data folder: {held}\AppData");
        assert_eq!(homes.scrub(&line), r"data folder: ~\AppData", "{homes:?}");
        assert_eq!(
            homes.scrub(&link.join("x").display().to_string()),
            r"~\x",
            "{homes:?}"
        );
    }

    /// A path whose separators are written partly single, partly doubled (one piece of a line as
    /// `Debug` writes it, another as written): still found, as a share's path in either form.
    #[test]
    fn a_path_with_single_and_doubled_separators_is_found() {
        let homes = mega();
        for (text, want) in [
            (r"C:\Homes\\Ann Lee\x", r"~\x"),
            (r"C:\\Homes\Ann Lee", "~"),
            (r"C:\\Homes\Bob\\x", r"C:\\Homes\<user>\\x"),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
        let share = account(&[("APPDATA", r"\\srv\home$\Ann\AppData\Roaming")]);
        assert_eq!(share.scrub(r"\\srv\\home$\Ann\x"), r"~\x");
        assert_eq!(share.scrub(r"\\\\srv\\home$\\Ann\\x"), r"~\\x");
    }

    /// A home no root holds: its name ends wherever it can't go on, as a plain home did.
    #[test]
    fn a_home_with_no_root_above_it() {
        let homes = account(&[("USERPROFILE", r"D:\Ann"), ("HOME", "/root")]);
        assert!(homes.roots.is_empty(), "{homes:?}");
        for (text, want) in [
            (r"D:\Ann, 3 files", "~, 3 files"),
            (r"D:\Ann\x and D:\Ann", r"~\x and ~"),
            ("/root and x", "~ and x"),
            ("/root/x", "~/x"),
            (r"D:\Anna\x", r"D:\Anna\x"),
            ("/rooted", "/rooted"),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
    }

    #[test]
    fn a_line_without_a_path_stays_whole() {
        let homes = mega();
        for text in [
            "",
            "nothing here",
            "Edge cache: 312 files, 48 MB",
            "Homes and Ann Lee, ~ and <user> as they are",
            r"C:\Windows\Temp\x.tmp",
            r"C:\HomesX\Bob\x",
            "2026-12-17T10:50:02Z  WARN mcl log mcl_crash::logs: 3 log lines were dropped",
            "é ü € 漢字",
        ] {
            assert_eq!(homes.scrub(text), text);
        }
    }

    #[test]
    fn text_that_is_not_ascii_stays_whole() {
        let homes = account(&[("HOME", "/srv/people/Zoë")]);
        assert_eq!(homes.scrub("é /srv/people/Zoë/ü é"), "é ~/ü é");
        assert_eq!(homes.scrub("/srv/people/zoë/x"), "~/x");
        assert_eq!(homes.scrub("/srv/people/Zoëy/x"), "/srv/people/<user>/x");
        assert_eq!(homes.scrub("/srv/people/Zoë€/x"), "/srv/people/<user>/x");
        assert_eq!(homes.scrub("/srv/people/Ånne/x"), "/srv/people/<user>/x");
    }

    #[test]
    fn what_the_variables_give() {
        let homes = mega();
        // Longest first: of two homes that start alike, the longer is the one in a line.
        assert_eq!(
            homes.homes,
            [
                (r"C:\Homes\ANNLEE~1".to_owned(), true),
                (r"C:\Homes\Ann Lee".to_owned(), true)
            ]
        );
        assert_eq!(homes.roots, [r"C:\Homes"]);
        assert_eq!(homes.mine, ["ANNLEE~1", "Ann Lee"]);
        // No variables: nothing is hidden and nothing changes.
        let none = account(&[]);
        assert!(none.is_empty());
        assert_eq!(none.scrub(r"C:\Homes\Bob\x"), r"C:\Homes\Bob\x");
        // A home whose folder is a drive's or the system's root names no root: only the home
        // itself is hidden, never every first folder.
        let root = account(&[("HOME", "/root"), ("USERPROFILE", r"C:\")]);
        assert!(root.roots.is_empty(), "{root:?}");
        assert_eq!(root.scrub("/root/x /etc/y"), "~/x /etc/y");
        // A TEMP outside the home folder (the system's) says nothing about it.
        let system = account(&[("TEMP", r"C:\Windows\Temp"), ("APPDATA", r"C:\AppData")]);
        assert!(system.is_empty(), "{system:?}");
    }

    /// An account's SID is hidden wherever it is written; those of every Windows aren't, nor what
    /// only looks like one.
    #[test]
    fn an_accounts_sid_is_hidden() {
        let homes = Homes::default();
        for (text, want) in [
            (
                r"data folder: C:\ProgramData\x\S-1-5-21-1-22-333-1001\logs",
                r"data folder: C:\ProgramData\x\<account>\logs",
            ),
            (
                "s-1-5-21-1-2-3-500, S-1-12-1-9-8-7-6.",
                "<account>, <account>.",
            ),
            ("é S-1-5-21-1-2-3-500é", "é <account>é"),
            ("S-1-5-21-7-", "<account>-"),
            ("S-1-5-32-544 and S-1-5-18", "S-1-5-32-544 and S-1-5-18"),
            ("S-1-5-21-", "S-1-5-21-"),
            ("XS-1-5-21-1-2", "XS-1-5-21-1-2"),
        ] {
            assert_eq!(homes.scrub(text), want, "{text}");
        }
    }
}
