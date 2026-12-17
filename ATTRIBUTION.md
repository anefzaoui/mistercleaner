# Attribution

Third-party material in this repository that isn't code pulled in by a package manager: icons,
fonts, pictures, data, vendored code and adapted documents. One row each, with its licence and
where it lives. A pull request that adds such material adds its row.

| What | Author | Licence | Where |
|---|---|---|---|
| The project's process files (contributing, review, governance, security, releasing, the AI assistants' rules, the issue and pull request templates, the CI workflows), adapted | Project Rulebook by Ahmed Nefzaoui, <https://github.com/anefzaoui/project-rulebook> | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | the root's Markdown files, `.github/`, `.claude/skills/verify/` |
| egui and eframe | the egui authors, on the `anefzaoui/egui` fork | MIT or Apache-2.0 | pulled by Cargo from the fork |
| The logo (`art/Mister Cleaner.png`) and every icon built from it | generated with Google's Nano Banana 3 at the maintainer's direction (`tools/art/gen_logo.py`) | the project's (GPL-3.0-or-later) | `art/`, `crates/app/assets/icons/app/` |
| The version crate (`mcl-version`) and the data folder, single instance and command channel crate (`mcl-ipc`), adapted and renamed | Mister Download Manager by Ahmed Nefzaoui, <https://github.com/anefzaoui/misterdownloadmanager>, its `crates/version` and `crates/ipc` at commit `f8f341e45b93af20a95890f63752522cb464bbc3` | GPL-3.0-or-later | `crates/version/`, `crates/ipc/` |
| The log (`crates/crash/src/logs.rs` and its tests), adapted | Mister Download Manager by Ahmed Nefzaoui, <https://github.com/anefzaoui/misterdownloadmanager>, `crates/crash/src/logs.rs` at commit `f8f341e45b93af20a95890f63752522cb464bbc3` | GPL-3.0-or-later | `crates/crash/src/logs.rs`, `crates/crash/src/logs/tests.rs` |
| The crash monitor and its reports (the app's connection, the monitor, the 127.0.0.1 connection, dump reading, the report text, symbol stores, `mcl-symbolicate`, the test program and its end-to-end test), adapted | Mister Download Manager by Ahmed Nefzaoui, <https://github.com/anefzaoui/misterdownloadmanager>, `crates/crash/` (`src/client.rs`, `monitor.rs`, `loopback.rs`, `protocol.rs`, `analyze.rs`, `report.rs`, `symbols.rs`, `bin/mdm-symbolicate.rs`, `examples/crashy.rs`, `tests/e2e.rs`) and `crates/app/src/crashui.rs` (the monitor's start) at commit `f8f341e45b93af20a95890f63752522cb464bbc3` | GPL-3.0-or-later | `crates/crash/src/` (`client.rs`, `monitor.rs`, `loopback.rs`, `protocol.rs`, `analyze.rs`, `report.rs`, `report/tests.rs`, `symbols.rs`, `bin/mcl-symbolicate.rs`), `crates/crash/examples/crashy.rs`, `crates/crash/tests/e2e.rs` |
| The settings store (`crates/settings/src/file.rs`, `saver.rs` and tests), adapted | Mister Download Manager by Ahmed Nefzaoui, <https://github.com/anefzaoui/misterdownloadmanager>, `crates/app/src/store.rs` and `crates/app/src/settings.rs` at commit `f8f341e45b93af20a95890f63752522cb464bbc3` | GPL-3.0-or-later | `crates/settings/src/` |
| The signed updates (`crates/update`: the OpenPGP signature check, the GitHub release check and its way around the API's rate limit, the release file names, the signed checksum list and the checked download), adapted | Mister Download Manager by Ahmed Nefzaoui, <https://github.com/anefzaoui/misterdownloadmanager>, its `crates/tools/src/openpgp.rs`, `crates/tools/src/github.rs`, `crates/tools/src/update.rs`, `crates/tools/src/lib.rs` and `crates/app/src/help.rs` at commit `f8f341e45b93af20a95890f63752522cb464bbc3` | GPL-3.0-or-later | `crates/update/` |
| The CI analyzer (`tools/ci/affected.py`, its planning action and the build job's cache), adapted | Mister Download Manager by Ahmed Nefzaoui, <https://github.com/anefzaoui/misterdownloadmanager>, `tools/ci/affected.py`, `.github/actions/affected/action.yml` and `.github/workflows/ci.yml` at commit `f8f341e45b93af20a95890f63752522cb464bbc3` | GPL-3.0-or-later | `tools/ci/`, `.github/actions/affected/`, `.github/workflows/ci.yml` |
| Contributor Covenant 2.1 | Contributor Covenant, <https://www.contributor-covenant.org> | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | `CODE_OF_CONDUCT.md` |

Material made for this project by its own contributors needs no row.

Code adapted from Windows debloater scripts gets its row (repository, commit, licence) in the same change that adapts it; only GPL-3.0-compatible licences.
