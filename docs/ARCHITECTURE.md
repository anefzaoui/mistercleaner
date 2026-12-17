# Architecture

One Rust workspace. `crates/app` (`mcl-app`) is the `mistercleaner` program; the other crates
are libraries:

| Crate | What it holds |
|---|---|
| `crates/crash` (`mcl-crash`) | the log, `<data>\logs\mcl.log` (`logs.rs`); the crash monitor and its reports (below). The app doesn't use it yet |
| `crates/ipc` (`mcl-ipc`) | the data folder (`MCL_DATA_DIR`, else a writable `data` folder beside the program, else `%APPDATA%\MisterCleaner`), the single instance (`instance.lock`) and the command channel a second launch hands `/show <section>` or `/exit` over on (127.0.0.1, a token in `ipc.json`). The app doesn't use it yet |
| `crates/settings` (`mcl-settings`) | the settings, `<data>\settings.json`: a generic `Store` (atomic writes, `.bak`/`.1.bak`/`.2.bak` backups, a damaged file set aside and never overwritten, version migrations, unknown keys kept, writes settled and coalesced on a thread of their own) and the first `Settings`. The app doesn't use it yet |
| `crates/update` (`mcl-update`) | signed updates: the release check against GitHub (its API, else its pages when the API refuses for its rate limit; `MCL_UPDATE_FEED`, `_WEB`, `_RAW` point it elsewhere for tests), the release files' names (`release.rs`, fixed for good once shipped), the OpenPGP check of the release's `SHA256SUMS.txt` against the release key built in (`openpgp.rs`; a placeholder until the maintainer's key exists), and one file downloaded into `<name>.download`, kept only when its SHA-256 matches. The app doesn't use it yet; the cleaners must leave `<data>\updates` alone |
| `crates/version` (`mcl-version`) | the version (Cargo.toml's one line) and its forms: Windows' four numbers, the release tag, which version is newer; with `winres`, a build script's icon and version info. The app doesn't use it yet |
| `crates/cleaners` (`mcl-cleaners`) | Custom Clean's items, read from open cleaner definitions (BleachBit's CleanerML and Winapp2.ini, vendored unchanged in `data/`), and Analyze. The app doesn't use it yet |

The log never names what Mister Cleaner cleans: it says counts, sizes and categories. Every line
is also scrubbed of account folders. The folder name after a folder of accounts' folders
(`C:\Users`, as the account's own variables name it) shows as `~` for this account, in its long
or short (8.3) form, and as `<user>` for any other account.

Crash and freeze reports work as Mister Download Manager's do. The app starts a second copy of
itself, the monitor (`--crash-monitor --data <dir> --parent <pid>`), and never writes its own
dump: when it crashes, panics or its window stops answering, it asks, and the monitor writes a
minidump of every thread from outside (`client.rs`, `monitor.rs`), of the app's process only. The
two meet on 127.0.0.1 (`loopback.rs`): the app hands the monitor a random key over the monitor's
standard input, the monitor says its port over its standard output (both pipes only the two
hold), and each connection proves both sides with that key before anything else is said. The
standard input also tells the monitor the app has ended: Windows closes it however the app ends.
An app gone without its clean mark leaves a report too (kind `exit`, no dump), unless Windows
was ending the session. A report (`report.rs`, in `<data>\crashes\` beside its `.dmp`, both new
files, never written through a junction or a link) has a stable signature (the first of Mister
Cleaner's own functions on the stack that matters), a freeze's verdict (running, waiting,
starved, over before the snapshot), the stacks named from a release's `.sym` files or the
program's own PDB (`analyze.rs`), the log's last lines, and every account's folder hidden as in
the log. `mcl-symbolicate` reads a `.dmp` with a release's symbols zip; it opens the files the
dump names only with `--native-debug-info`, and only on a local drive. The app's side (the panic
hook, the freeze watchdog, starting the monitor, the session's end, the report window) comes
with its wiring.

The app's own files:

| File | What it holds |
|---|---|
| `main.rs` | the program: calls `lib.rs`'s `main`, nothing else |
| `lib.rs` | start: the command line picks the role (the app, `--measure`, the `--crash-monitor` stub); the app's options (`--section`, `--theme`, `MCL_POS`, `MCL_THEME`, and in debug builds `MCL_ZOOM` for high-DPI shots), fonts, window, icon |
| `app.rs` | the main window: header, sidebar, bottom bar, the selected section; picks the theme each frame (the user's choice or Windows' app mode) |
| `nav.rs` | the sections and their sub-pages, with their ids and labels |
| `metrics.rs` | every measured size and position of the window's frame |
| `theme.rs` | every colour, one table per theme: light (the measured colours of the reference screens) and our own dark palette |
| `pages/` | one file per section (`custom.rs`, `registry.rs`, `sysinfo.rs`, ...) |
| `text.rs` | text drawn by GDI (ClearType) and shown 1:1, until the egui fork can (#2) |
| `widgets.rs`, `icons.rs` | pixel-exact rectangles, small controls; the icons: masters in `assets/icons/ui/` (built by `tools/icon/build_ui_icons.py`), resampled to the screen's exact pixel size and cached per display scale |
| `win32.rs` | the only module with `unsafe`: Windows calls (GDI text, registry reads, Windows' app mode, the title bar's theme) |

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
