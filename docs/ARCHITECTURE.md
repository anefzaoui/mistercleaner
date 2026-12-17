# Architecture

One Rust workspace. `crates/app` (`mcl-app`) is the `mistercleaner` program; the other crates
are libraries:

| Crate | What it holds |
|---|---|
| `crates/crash` (`mcl-crash`) | the log, `<data>\logs\mcl.log` (`logs.rs`); later the crash monitor and its reports. The app doesn't use it yet |
| `crates/ipc` (`mcl-ipc`) | the data folder (`MCL_DATA_DIR`, else a writable `data` folder beside the program, else `%APPDATA%\MisterCleaner`), the single instance (`instance.lock`) and the command channel a second launch hands `/show <section>` or `/exit` over on (127.0.0.1, a token in `ipc.json`). The app doesn't use it yet |
| `crates/settings` (`mcl-settings`) | the settings, `<data>\settings.json`: a generic `Store` (atomic writes, `.bak`/`.1.bak`/`.2.bak` backups, a damaged file set aside and never overwritten, version migrations, unknown keys kept, writes settled and coalesced on a thread of their own) and the first `Settings`. The app doesn't use it yet |
| `crates/update` (`mcl-update`) | signed updates: the release check against GitHub (its API, else its pages when the API refuses for its rate limit; `MCL_UPDATE_FEED`, `_WEB`, `_RAW` point it elsewhere for tests), the release files' names (`release.rs`, fixed for good once shipped), the OpenPGP check of the release's `SHA256SUMS.txt` against the release key built in (`openpgp.rs`; a placeholder until the maintainer's key exists), and one file downloaded into `<name>.download`, kept only when its SHA-256 matches. The app doesn't use it yet; the cleaners must leave `<data>\updates` alone |
| `crates/version` (`mcl-version`) | the version (Cargo.toml's one line) and its forms: Windows' four numbers, the release tag, which version is newer; with `winres`, a build script's icon and version info. The app doesn't use it yet |

The log never names what Mister Cleaner cleans: it says counts, sizes and categories. Every line
is also scrubbed of account folders. The folder name after a folder of accounts' folders
(`C:\Users`, as the account's own variables name it) shows as `~` for this account, in its long
or short (8.3) form, and as `<user>` for any other account.

The app's own files:

| File | What it holds |
|---|---|
| `main.rs` | the program: calls `lib.rs`'s `main`, nothing else |
| `lib.rs` | start: the command line picks the role (the app, `--measure`, the `--crash-monitor` stub); the app's options (`--section`, `--theme`, `MCL_POS`, `MCL_THEME`), fonts, window, icon |
| `app.rs` | the main window: header, sidebar, bottom bar, the selected section; picks the theme each frame (the user's choice or Windows' app mode) |
| `nav.rs` | the sections and their sub-pages, with their ids and labels |
| `metrics.rs` | every measured size and position of the window's frame |
| `theme.rs` | every colour, one table per theme: light (the measured colours of the reference screens) and our own dark palette |
| `pages/` | one file per section (`custom.rs`, `registry.rs`, `sysinfo.rs`, ...) |
| `text.rs` | text drawn by GDI (ClearType) and shown 1:1, until the egui fork can (#2) |
| `widgets.rs`, `icons.rs` | pixel-exact rectangles, small controls, our own drawn icons |
| `win32.rs` | the only module with `unsafe`: Windows calls (GDI text, registry reads, Windows' app mode, the title bar's theme) |

The window is laid out by measured pixel positions, not by egui's flowing layout, so it can match
its reference screens exactly (see [spec/](spec/README.md)). Text is drawn by Windows' GDI, which
is what makes the exact pixels possible. Nothing in the app changes the system yet: every page
shows placeholder or read-only content.
