# Architecture

One Rust workspace. The program is `crates/app` (`mcl-app`, the `mistercleaner` program); the
libraries beside it hold what doesn't need a window, and depend on nothing of the app's:

| Crate | What it holds |
|---|---|
| `crates/version` (`mcl-version`) | the version (Cargo.toml's one line) and its forms: Windows' four numbers, the release tag, which version is newer; with `winres`, a build script's icon and version info |
| `crates/ipc` (`mcl-ipc`) | the data folder (`MCL_DATA_DIR`, else a writable `data` folder beside the program, else `%APPDATA%\MisterCleaner`), the single instance (`instance.lock`) and the command channel a second launch hands `/show <section>` or `/exit` over on (127.0.0.1, a token in `ipc.json`) |

The app does not use the libraries yet ([#5](https://github.com/anefzaoui/mistercleaner/issues/5)).
Its own files:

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
