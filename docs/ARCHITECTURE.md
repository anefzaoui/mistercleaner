# Architecture

One Rust workspace. `crates/app` (`mcl-app`) is the `mistercleaner` program; the other crates
are libraries:

| Crate | What it holds |
|---|---|
| `crates/crash` (`mcl-crash`) | the log, `<data>\logs\mcl.log` (`logs.rs`); later the crash monitor and its reports |
| `crates/ipc` (`mcl-ipc`) | the data folder (see below), the single instance (`instance.lock`) and the command channel a second launch hands `/show <section>` or `/exit` over on (127.0.0.1, a token in `ipc.json`) |
| `crates/settings` (`mcl-settings`) | the settings, `<data>\settings.json`: a generic `Store` (atomic writes, `.bak`/`.1.bak`/`.2.bak` backups, a damaged file set aside and never overwritten, version migrations, unknown keys kept, writes settled and coalesced on a thread of their own) and the first `Settings`. The app doesn't use it yet |
| `crates/update` (`mcl-update`) | signed updates: the release check against GitHub (its API, else its pages when the API refuses for its rate limit; `MCL_UPDATE_FEED`, `_WEB`, `_RAW` point it elsewhere for tests), the release files' names (`release.rs`, fixed for good once shipped), the OpenPGP check of the release's `SHA256SUMS.txt` against the release key built in (`openpgp.rs`; a placeholder until the maintainer's key exists), and one file downloaded into `<name>.download`, kept only when its SHA-256 matches. The app doesn't use it yet; the cleaners must leave `<data>\updates` alone |
| `crates/version` (`mcl-version`) | the version (Cargo.toml's one line) and its forms: Windows' four numbers, the release tag, which version is newer; with `winres`, a build script's icon and version info (the app's `build.rs`) |
| `crates/cleaners` (`mcl-cleaners`) | Custom Clean's items, read from open cleaner definitions (BleachBit's CleanerML and Winapp2.ini, vendored unchanged in `data/`), and Analyze. The app doesn't use it yet |

## The data folder

Mister Cleaner always runs as administrator, while the places its data goes can be changed by any
program of the user, unelevated. So the data folder is the first of these places that is neither
a link (a junction, symbolic link or mount point) nor under one, unless an administrator made that
link and keeps it (`trust.rs`): owned by the Administrators, the system or TrustedInstaller (an
owner an unelevated program can't give what it makes), giving the user's unelevated programs no
right to change or remove it, in a folder that doesn't let them remove what it holds (a profile
moved to another disk by a junction, Windows' own links; `win32.rs` asks Windows what those
programs may do). A link an administrator made in the user's own folders is refused: they could
move it where Mister Cleaner's folder goes.

1. `MCL_DATA_DIR`, read in debug builds (tests, `cargo run`, `tools/dev/shot.ps1`) and with the
   `dev` feature only; a release ignores it. Refused, there is no data folder: a test copy never
   falls back on the installed copy's.
2. A portable copy's `data` folder: a copy is portable when the file `mistercleaner.portable` is
   beside the program (a `data` folder alone is not enough: an elevated app can write one
   anywhere, Program Files included). The folder is made when missing, and must take a test write.
3. `%APPDATA%\MisterCleaner`, then `%LOCALAPPDATA%\MisterCleaner`.

The place taken is made when missing, then held for the run (`win32.rs`): opened without sharing
delete, so no one can rename, remove or replace it, nor move a folder above it, until the app
ends, and checked through that handle, so what was checked is what stays: a folder, not a link
nor a file; and, in an elevated copy, one the user's unelevated programs neither made nor can
change (owned by the Administrators, the system or TrustedInstaller, giving them no right to
change it). A folder they made beforehand, waiting where Mister Cleaner's goes or left by a copy
that wasn't elevated, is refused rather than given the app's rule: whatever they put or linked in
it would stay. From then on the data folder is the path the held folder has, links resolved (a
moved profile's log shows its real disk). On a disk without access rules (FAT, a USB stick), an
elevated copy refuses a portable `data` folder for the same reason and uses the profile's.

Why a place was passed over goes to the log. The folder is checked again each time it is made or
used, and every folder Mister Cleaner makes gets its own access rule (`win32.rs`), nothing
inherited, and owned by the Administrators when Mister Cleaner runs elevated: full control for
the Administrators and the system; for the account, read only when Mister Cleaner runs elevated (the account's other programs run unelevated under it, so they can
read the log but can't add, change or remove anything in the folder, nor rewrite its rule; the
folder above it is theirs, so the hold is what keeps the folder itself where it is), full control
in a development copy that isn't elevated. No one else.

With no usable place, or a log that can't go there, the run logs to a new folder in the temporary
folder (`MisterCleaner-` and 16 random hex digits, made and held as the data folder is), and its
first lines say why; it runs without settings or single instance.

## One running copy

The first copy takes `instance.lock`, marks itself running (the named mutex
`MisterCleaner.Running`, for the installer) and listens before its window opens. A second launch
hands its command line over and ends: `/show <section>` (or `--section`) selects that section and
brings the window forward, a plain launch brings it forward, `/exit` closes it. Debug test copies
run with `MCL_NO_FOREGROUND=1` never take the foreground.

A launch that finds the lock held by a copy that doesn't answer yet (starting, or ending) tries
again for 10 s: a starting copy takes its command once it listens, and an ending one, which
answers `gone` once its window has closed, leaves it the lock, so closing the window and starting
the app again at once still leaves one copy. A launch still turned away after 10 s (a copy that
holds the lock but doesn't take commands) ends, and says why in `logs\launch.log` in the data
folder (`mcl.log` is the running copy's alone). A lock nobody can take (no data folder, a file in
its place, an access rule) is not waited for: the copy runs on its own and its log says why. The
launch passes its right to the foreground on only once the running copy has taken its command,
to that copy; the window tries to come forward for a second, then flashes its taskbar button.

When the window closes, the channel's gate closes first, under the lock it hands commands over
under, and what came before it is taken: a command is either taken by the window, which then
stays open for it, or answered `gone` and taken by the next copy, never answered `ok` and lost.
The copy lets go of the lock only after the log's last line.

## The log

The log never names what Mister Cleaner cleans: it says counts, sizes and categories. Every line
is also scrubbed of account folders. The folder name after a folder of accounts' folders
(`C:\Users`, as the account's own variables name it) shows as `~` for this account, in its long
or short (8.3) form, and as `<user>` for any other account.

The app's own files:

| File | What it holds |
|---|---|
| `main.rs` | the program: calls `lib.rs`'s `main`, nothing else |
| `lib.rs` | start: the command line picks the role (the app, `--measure`, the `--crash-monitor` stub); the app's options (`--section`, `--theme`, `MCL_POS`, `MCL_THEME`, and in debug builds `MCL_ZOOM` for high-DPI shots), fonts, window, icon |
| `startup.rs` | the folders' access rule, the link check and the hold, the log's start (its first lines: version, Windows, elevation, the data folder; the temporary folder when there is none) and its end |
| `instance.rs` | one running copy: a second launch's hand-over, and the commands the window takes at each frame |
| `app.rs` | the main window: header, sidebar, bottom bar, the selected section; picks the theme each frame (the user's choice or Windows' app mode) |
| `nav.rs` | the sections and their sub-pages, with their ids and labels |
| `metrics.rs` | every measured size and position of the window's frame |
| `theme.rs` | every colour, one table per theme: light (the measured colours of the reference screens) and our own dark palette |
| `pages/` | one file per section (`custom.rs`, `registry.rs`, `sysinfo.rs`, ...) |
| `text.rs` | text drawn by GDI (ClearType) and shown 1:1, until the egui fork can (#2) |
| `widgets.rs`, `icons.rs` | pixel-exact rectangles, small controls; the icons: masters in `assets/icons/ui/` (built by `tools/icon/build_ui_icons.py`), resampled to the screen's exact pixel size and cached per display scale |
| `win32.rs` | the only module with `unsafe`: Windows calls (GDI text, registry reads, Windows' app mode, the title bar's theme, the folders' access rule, links and folders kept from the user's unelevated programs, the data folder's hold, elevation, the running mark, the window coming forward) |

The window is laid out by measured pixel positions, not by egui's flowing layout, so it can match
its reference screens exactly (see [spec/](spec/README.md)). Text is drawn by Windows' GDI, which
is what makes the exact pixels possible. Nothing in the app changes the system yet: every page
shows placeholder or read-only content.

## Custom Clean's definitions and Analyze (`crates/cleaners`)

The items come from three open sources, each kept unchanged in `crates/cleaners/data/` with its
licence beside it, at the commit `sources.rs` and ATTRIBUTION.md name: BleachBit's own cleaners
and its community cleaners (CleanerML, XML) and Winapp2.ini. Only Windows definitions are
vendored, and only their Windows actions are read. Each source is read into one model (`Item`):
the application, the item, its file rules (a folder pattern, name masks, recursion, which
folders go once empty), its registry keys and values, the Windows versions, whether it starts
ticked, how its application is detected, and its source. Edits inside a file (a browser's
history database, a JSON setting) are named, not measured: each needs its own handler later.
`page.rs` maps the Custom Clean page's own items onto the definitions; the ones with none need
Mister Cleaner's own code (Recycle Bin, clipboard, DNS cache and the others).

Variables (`%LocalAppData%`, `%ProgramFiles%` with its two values on 64-bit Windows) expand
through an environment map the caller fills for the account being cleaned, never from the
process's own environment: the app always runs as administrator, maybe as another account.
Values from the map are always literal; only the definition's own text has wildcards.

Analyze lists what the selected items would clean (files and sizes, folders, registry values)
and changes nothing. It never follows a reparse point (junction, symbolic link, mount point),
never leaves the folders an item declares (it only goes down from them and refuses `.` and `..`,
and names ending in a dot or a space), never lists anything in or above a protected folder
(Mister Cleaner's own), and stops at its limits (entries looked at, targets, depth, time), saying
which. Every path it builds is the folder's real one (long names, never a short 8.3 name or a
`\\?\` form), and protected folders and exclusions are made real the same way, so another spelling
can't slip past them. The registry is asked through a `RegistryView` the caller passes. A whole
key is never a target when one of the item's exclusions lies inside it, nor when it is too broad
(fewer than two names under its root, or a root Windows and other programs share); Analyze says
so instead.

The hand-over to the change engine is `Analysis::plan()`: a list of `Target`s, each once, in
the order to apply them: files (delete, or empty with `truncate`), then folders deepest first
(each removed only if empty by then), then registry values, then keys (with everything under
them). The change engine backs each one up before it applies it.

Analyze's list can go stale before it is applied: a folder may have been swapped for a junction,
a file replaced or hard-linked meanwhile. So the change engine checks every target again at
apply time, without trusting the list:

- it opens each target and each folder above it without following links, and refuses a reparse
  point anywhere on the way;
- it re-checks that the target is still inside a folder its item declares and not in or above a
  protected folder, by the opened handle's real path (and its file identity, where it has one);
- it refuses to empty (`truncate`) a file with more than one hard link, which would empty the
  other names too (Analyze can't see link counts: this crate is safe stable Rust);
- for a registry key, it re-checks that no exclusion lies inside it and that it isn't one of the
  shared roots, and it opens keys without following registry links.
