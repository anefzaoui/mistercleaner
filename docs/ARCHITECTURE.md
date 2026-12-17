# Architecture

One Rust workspace. `crates/app` (`mcl-app`) is the `mistercleaner` program; the other crates
are libraries:

| Crate | What it holds |
|---|---|
| `crates/crash` (`mcl-crash`) | the log, `<data>\logs\mcl.log` (`logs.rs`); later the crash monitor and its reports |
| `crates/ipc` (`mcl-ipc`) | the data folder (see below), the single instance (`instance.lock`) and the command channel a second launch hands `/show <section>` or `/exit` over on (127.0.0.1, a token in `ipc.json`) |
| `crates/settings` (`mcl-settings`) | the settings, `<data>\settings.json`: a generic `Store` (atomic writes, `.bak`/`.1.bak`/`.2.bak` backups, a damaged file set aside and never overwritten, version migrations, unknown keys kept, writes settled and coalesced on a thread of their own) and the first `Settings`. The app doesn't use it yet |
| `crates/version` (`mcl-version`) | the version (Cargo.toml's one line) and its forms: Windows' four numbers, the release tag, which version is newer; with `winres`, a build script's icon and version info (the app's `build.rs`) |

## The data folder

Mister Cleaner always runs as administrator, while the places its data goes can be changed by any
program of the user, unelevated. So the data folder is the first of these places that is neither
a link (a junction, symbolic link or mount point) nor under one, unless an administrator made that
link (`trust.rs`): a link owned by the Administrators, the system or TrustedInstaller, an owner an
unelevated program can't give what it makes, is passed (a profile moved to another disk by a
junction, Windows' own links; `win32.rs` reads the owner):

1. `MCL_DATA_DIR`, read in debug builds (tests, `cargo run`, `tools/dev/shot.ps1`) and with the
   `dev` feature only; a release ignores it. Refused, there is no data folder: a test copy never
   falls back on the installed copy's.
2. A portable copy's `data` folder: a copy is portable when the file `mistercleaner.portable` is
   beside the program (a `data` folder alone is not enough: an elevated app can write one
   anywhere, Program Files included). The folder is made when missing, and must take a test write.
3. `%APPDATA%\MisterCleaner`, then `%LOCALAPPDATA%\MisterCleaner`.

Why a place was passed over goes to the log. The folder is checked again each time it is made or
used, and every folder Mister Cleaner makes gets its own access rule (`win32.rs`), nothing
inherited: full control for the Administrators and the system; for the account, read only when
Mister Cleaner runs elevated (the account's other programs run unelevated under it, so they can
read the log but can't change, empty or replace the folder, nor rewrite its rule), full control in
a development copy that isn't elevated. No one else.

With no usable place, or a log that can't go there, the run logs to a new folder in the temporary
folder (`MisterCleaner-` and 16 random hex digits), and its first lines say why; it runs without
settings or single instance.

## One running copy

The first copy takes `instance.lock`, marks itself running (the named mutex
`MisterCleaner.Running`, for the installer) and listens before its window opens. A second launch
hands its command line over and ends: `/show <section>` (or `--section`) selects that section and
brings the window forward, a plain launch brings it forward, `/exit` closes it. Debug test copies
run with `MCL_NO_FOREGROUND=1` never take the foreground.

A launch that finds the lock held by a copy that doesn't answer yet (starting, or ending) tries
again for 10 s: a starting copy takes its command once it listens, and an ending one, which
answers `gone` once its window has closed, leaves it the lock, so closing the window and starting
the app again at once still leaves one copy. A lock nobody can take (no data folder, a file in its
place, an access rule) is not waited for: the copy runs on its own and its log says why. The
launch passes its right to the foreground on only once the running copy has taken its command,
to that copy; the window tries to come forward for a second, then flashes its taskbar button.

## The log

The log never names what Mister Cleaner cleans: it says counts, sizes and categories. Every line
is also scrubbed of account folders. The folder name after a folder of accounts' folders
(`C:\Users`, as the account's own variables name it) shows as `~` for this account, in its long
or short (8.3) form, and as `<user>` for any other account.

The app's own files:

| File | What it holds |
|---|---|
| `main.rs` | the program: calls `lib.rs`'s `main`, nothing else |
| `lib.rs` | start: the command line picks the role (the app, `--measure`, the `--crash-monitor` stub); the app's options (`--section`, `--theme`, `MCL_POS`, `MCL_THEME`), fonts, window, icon |
| `startup.rs` | the folders' access rule and the link check, the log's start (its first lines: version, Windows, elevation, the data folder; the temporary folder when there is none) and its end |
| `instance.rs` | one running copy: a second launch's hand-over, and the commands the window takes at each frame |
| `app.rs` | the main window: header, sidebar, bottom bar, the selected section; picks the theme each frame (the user's choice or Windows' app mode) |
| `nav.rs` | the sections and their sub-pages, with their ids and labels |
| `metrics.rs` | every measured size and position of the window's frame |
| `theme.rs` | every colour, one table per theme: light (the measured colours of the reference screens) and our own dark palette |
| `pages/` | one file per section (`custom.rs`, `registry.rs`, `sysinfo.rs`, ...) |
| `text.rs` | text drawn by GDI (ClearType) and shown 1:1, until the egui fork can (#2) |
| `widgets.rs`, `icons.rs` | pixel-exact rectangles, small controls, our own drawn icons |
| `win32.rs` | the only module with `unsafe`: Windows calls (GDI text, registry reads, Windows' app mode, the title bar's theme, the folders' access rule, links' owners, elevation, the running mark, the window coming forward) |

The window is laid out by measured pixel positions, not by egui's flowing layout, so it can match
its reference screens exactly (see [spec/](spec/README.md)). Text is drawn by Windows' GDI, which
is what makes the exact pixels possible. Nothing in the app changes the system yet: every page
shows placeholder or read-only content.
