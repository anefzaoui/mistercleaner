# Architecture

One Rust workspace. `crates/app` (`mcl-app`) is the `mistercleaner` program; the other crates
are libraries:

| Crate | What it holds |
|---|---|
| `crates/crash` (`mcl-crash`) | the log, `<data>\logs\mcl.log` (`logs.rs`); later the crash monitor and its reports. The app doesn't use it yet |

The log never names what Mister Cleaner cleans: it says counts, sizes and categories. Every line
is also scrubbed of account folders. The folder name after a folder of accounts' folders
(`C:\Users`, as the account's own variables name it) shows as `~` for this account, in its long
or short (8.3) form, and as `<user>` for any other account.

The app's own files:

| File | What it holds |
|---|---|
| `main.rs` | the program: calls `lib.rs`'s `main`, nothing else |
| `lib.rs` | start: the command line picks the role (the app, `--measure`, the `--crash-monitor` stub); the app's options (`--section`, `MCL_POS`), fonts, window, icon |
| `app.rs` | the main window: header, sidebar, bottom bar, the selected section |
| `nav.rs` | the sections and their sub-pages, with their ids and labels |
| `metrics.rs` | every measured size, position and colour of the window's frame |
| `pages/` | one file per section (`custom.rs`, `registry.rs`, `sysinfo.rs`, ...) |
| `text.rs` | text drawn by GDI (ClearType) and shown 1:1, until the egui fork can (#2) |
| `widgets.rs`, `icons.rs` | pixel-exact rectangles, small controls, our own drawn icons |
| `win32.rs` | the only module with `unsafe`: Windows calls (GDI text, registry reads, DWM) |

The window is laid out by measured pixel positions, not by egui's flowing layout, so it can match
its reference screens exactly (see [spec/](spec/README.md)). Text is drawn by Windows' GDI, which
is what makes the exact pixels possible. Nothing in the app changes the system yet: every page
shows placeholder or read-only content.
