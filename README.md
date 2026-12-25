# Mister Cleaner

<p align="center">
  <img src="docs/images/logo.png" alt="Mister Cleaner's logo: a big red letter C whose lower end breaks up into small red cubes, crossed by a blue broom with a black moustache on its handle and yellow cube bristles, under a black top hat with a red band" width="160">
</p>

<h3 align="center">The PC cleaner layout you know, and a whole Windows toolkit to come. Free and open source.</h3>

<p align="center"><b>Early days:</b> Custom Clean can look for what to clean; nothing cleans yet. Every feature below says whether it is done, being built or planned.</p>

<p align="center">
  <a href="#build-from-source"><img src="https://img.shields.io/badge/No%20release%20yet-build%20from%20source-2a78d6?style=flat-square&logo=rust&logoColor=white" alt="No release yet: build from source" height="34"></a>
  <a href="https://github.com/anefzaoui/mistercleaner/releases"><img src="https://img.shields.io/badge/Releases-the%20first%20one%20lands%20here-6e7781?style=flat-square&logo=github&logoColor=white" alt="Releases: the first one lands here" height="34"></a>
</p>

<p align="center">
  <a href="https://github.com/anefzaoui/mistercleaner"><img src="https://img.shields.io/github/stars/anefzaoui/mistercleaner?style=social&label=Star%20Mister%20Cleaner" alt="Star Mister Cleaner on GitHub" height="28"></a><br>
  <sub>⭐ <b>Want it when it cleans?</b> Star the project, or choose <b>Watch → Custom → Releases</b> at the top of this page, to hear about the first release.</sub>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/main-custom-clean-dark.webp">
    <img src="docs/images/main-custom-clean.webp" alt="Mister Cleaner's main window on Custom Clean: the sidebar of sections on the left, the list of items to clean, and the Analyze and Run Cleaner buttons" width="920">
  </picture>
</p>

<p align="center">
  Made for Windows 7 SP1 to 11 · 64-bit and 32-bit · pictured on Windows 11<br>
  no ads, no trial, no sign-up · GPL-3.0-or-later
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/strip-dark.svg">
    <img src="docs/images/strip.svg" alt="6 sections in place today. 8 tools planned, from Uninstall to Drive Wiper. Debloat planned: one section for apps, privacy, services, updates and more. 0 ads, trials or sign-ups: free and open source." width="880">
  </picture><br>
  <sub><b>6 sections</b> in place today, Health Check to Options · <b>8 tools</b> planned, Uninstall to Drive Wiper · <b>Debloat</b> planned: one section for apps, privacy, services, updates and more · <b>0</b> ads, trials or sign-ups</sub>
</p>

<p align="center">
  <a href="https://github.com/anefzaoui/mistercleaner/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/anefzaoui/mistercleaner/ci.yml?branch=main&logo=github&label=ci" alt="CI"></a>
  <a href="https://github.com/anefzaoui/mistercleaner"><img src="https://img.shields.io/github/stars/anefzaoui/mistercleaner?logo=github" alt="GitHub stars"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/anefzaoui/mistercleaner" alt="GPL-3.0 license"></a>
</p>

| 🧹 [What it is](#what-it-is) | ✨ [Features](#features) | 🖼️ [Screenshots](#screenshots) | 🛠️ [Build from source](#build-from-source) | 🗺️ [Roadmap](ROADMAP.md) |
| --- | --- | --- | --- | --- |

## What it is

**A PC cleaner and system toolkit for Windows, written in Rust.** Mister Cleaner keeps the
window people already know from the classic cleaners: a sidebar with Health Check, Custom Clean,
Registry, Tools and Options, the list of things to clean, and **Analyze** and **Run Cleaner**
under it. It adds **System Info** as a section of the same window, so the PC's hardware is one
click away.

The plan goes well beyond a cleaner. Mister Cleaner is to **debloat** Windows, switch off
**telemetry**, Copilot and Recall, tame **services** and scheduled tasks, control **Windows
Update**, **harden security** and **tweak the interface**: each tweak its own switch, with a risk
label and an exact undo, never one "run everything" button. Before an app is removed, you see
whether it can come back.

One rule holds for all of it: **nothing changes before you have seen it.** Every clean, fix,
uninstall or tweak is previewed first, and has a way back wherever there can be one (a registry
backup, a restore point, or the item's own undo; cleaned files are kept for 7 days, or until you
free the space). It is tested in a virtual machine, never on a real PC first.

Some things can't be undone by Mister Cleaner: what a program's own uninstaller does, files you
choose to delete for good, and a drive you wipe. A Store app you remove can at best be installed
again, without its settings and sign-ins. Mister Cleaner is to say so before you click, every
time.

**Where it is today:** an early version. The window, its sections and their pages are in place,
in light and dark. **Analyze** in Custom Clean lists what each ticked item would remove, System Info
reads this PC's facts, Check for updates in the bottom bar asks GitHub for the latest version, and
after a crash the next start offers a report. The theme and the last section are kept between runs.
**Uninstall** in Tools starts a program's own uninstaller, after a question each time. The change engine
is built but not wired into the window yet: nothing cleans or fixes the system, and Run Cleaner is off
until the engine is behind it. **Scan for Issues** in Registry lists entries that lead nowhere, and
fixes none yet. The Tools pages other than Uninstall and Startup show placeholders
([ROADMAP.md](ROADMAP.md)).

## Features

✅ done · 🔄 being built · 📋 planned. Each line links to its issue, where the design is
discussed. The whole plan, phase by phase: [ROADMAP.md](ROADMAP.md).

**The window**

- ✅ The header, the sidebar, the bottom bar, **Custom Clean** and **Registry**, laid out pixel
  for pixel from measured screens, and filling a larger window
  ([#1](https://github.com/anefzaoui/mistercleaner/issues/1),
  [#110](https://github.com/anefzaoui/mistercleaner/issues/110)).
- ✅ **System Info** reads this PC's operating system, processor, memory, motherboard, graphics,
  storage, optical drives and network, and changes nothing. Audio and peripherals come later
  ([#1](https://github.com/anefzaoui/mistercleaner/issues/1)).
- 🔄 System Info in full detail: Summary, Operating System, CPU, RAM and Motherboard have every
  detail Windows gives without a driver; the other categories show a few facts so far
  ([#77](https://github.com/anefzaoui/mistercleaner/issues/77)).
- 🔄 One list behind every list and table: scrolling, selection, the keys, a context menu and
  sorting by a column's header as Windows does them; System Info's tables sort, and get the rest next
  ([#112](https://github.com/anefzaoui/mistercleaner/issues/112),
  [#111](https://github.com/anefzaoui/mistercleaner/issues/111)).
- 📋 **Health Check**, every **Tools** page and every **Options** page laid out exactly: they
  show a first form today, and wait on measured reference screens
  ([#3](https://github.com/anefzaoui/mistercleaner/issues/3)).
- 🔄 **Dark mode** for the whole app, title bar included: it follows Windows, or light or dark by
  choice, kept for the next start
  ([#39](https://github.com/anefzaoui/mistercleaner/issues/39),
  [#67](https://github.com/anefzaoui/mistercleaner/issues/67)).
- 🔄 New icons, our own artwork, sharp at every usual display scale: the sidebar, Health Check, Custom
  Clean's and Registry's lists, System Info and the Tools and Options lists have theirs; the rest follow
  ([#38](https://github.com/anefzaoui/mistercleaner/issues/38)).
- 🔄 Every program, browser and device listed shows its own icon: in Custom Clean and on System
  Info's finished pages so far ([#87](https://github.com/anefzaoui/mistercleaner/issues/87)).
- 📋 ClearType text drawn by the interface library itself
  ([#2](https://github.com/anefzaoui/mistercleaner/issues/2)).

**Cleaning and the classic tools**

- 🔄 **The change engine**: a preview of exactly what will change, a restore point before
  changes to the system, a journal of every old value, and an exact undo for each change that can have one
  ([#18](https://github.com/anefzaoui/mistercleaner/issues/18)). Everything below goes through it.
  Files, the registry and restore points are built and tested in Windows 10 and Windows 7 virtual
  machines; services, scheduled tasks and apps come next, and the app doesn't use it yet.
- 🔄 **Custom Clean**: **Analyze** lists what each item would remove, files and sizes, before
  anything is deleted; the items come from open cleaner definitions (BleachBit's CleanerML,
  Winapp2) ([#19](https://github.com/anefzaoui/mistercleaner/issues/19)). The page lists
  them with the applications found on the PC, and Analyze works, with its progress and a Cancel
  button; it has been run on test profiles only so far. Registry entries and Run Cleaner come next.
- 🔄 **Registry**: low-risk issue checks, with a backup before every fix
  ([#20](https://github.com/anefzaoui/mistercleaner/issues/20)). The scan works for the first six
  checks, says why each entry is listed, and saves the list as text; fixing comes next.
- 📋 **Health Check**: a guided check, with repairs for protections that were switched off
  ([#29](https://github.com/anefzaoui/mistercleaner/issues/29)).
- 📋 **Tools**:
  - **Uninstall** with leftover cleanup, bulk and silent uninstall, and a link to Debloat for Store apps ([#21](https://github.com/anefzaoui/mistercleaner/issues/21))
  - **Startup**: Run keys, scheduled tasks, services and context menu entries ([#22](https://github.com/anefzaoui/mistercleaner/issues/22))
  - **Browser Plugins** ([#23](https://github.com/anefzaoui/mistercleaner/issues/23))
  - **Software Updater**, through winget ([#24](https://github.com/anefzaoui/mistercleaner/issues/24))
  - **System Restore** ([#25](https://github.com/anefzaoui/mistercleaner/issues/25))
  - **Disk Analyzer** ([#26](https://github.com/anefzaoui/mistercleaner/issues/26))
  - **Duplicate Finder**, on czkawka's core ([#27](https://github.com/anefzaoui/mistercleaner/issues/27))
  - **Drive Wiper** ([#28](https://github.com/anefzaoui/mistercleaner/issues/28))

**Beyond a cleaner**

One new section, **Debloat**, with a page for each part of Windows
([the agreed layout](docs/debloat.md)), each tweak its own switch with a risk label and an exact
undo; what is removed says first whether it can come back. Protections that are off are shown and can be turned back on; Mister Cleaner never turns one
off. Its first page, Apps, already lists your Store apps by group, with each one's size; it only
shows them for now. Used another debloater? [Where each of its menus is planned](docs/coming-from-another-debloater.md).
Where the tweaks come from: a catalogue of
open-source Windows debloat, privacy and tweak projects
([#9](https://github.com/anefzaoui/mistercleaner/issues/9)); only code under a GPL-compatible
licence is adapted, and it is credited.

- 📋 **Apps** and **Windows components** ([#30](https://github.com/anefzaoui/mistercleaner/issues/30))
- 📋 **Privacy** and **AI features**, Copilot and Recall included ([#31](https://github.com/anefzaoui/mistercleaner/issues/31))
- 📋 **Edge and other programs** ([#143](https://github.com/anefzaoui/mistercleaner/issues/143))
- 📋 **Services and tasks** ([#32](https://github.com/anefzaoui/mistercleaner/issues/32))
- 📋 **Performance** ([#33](https://github.com/anefzaoui/mistercleaner/issues/33))
- 📋 **Update settings** ([#34](https://github.com/anefzaoui/mistercleaner/issues/34))
- 📋 **Network** ([#35](https://github.com/anefzaoui/mistercleaner/issues/35))
- 📋 **Security**: hardening, and protections turned back on ([#36](https://github.com/anefzaoui/mistercleaner/issues/36))
- 📋 **Taskbar and Start**, **File Explorer**, **Desktop and input** ([#37](https://github.com/anefzaoui/mistercleaner/issues/37))

**Under the hood**

- 🔄 Foundations from [Mister Download Manager](https://github.com/anefzaoui/misterdownloadmanager),
  the same maintainer's download manager
  ([#5](https://github.com/anefzaoui/mistercleaner/issues/5)):
  - ✅ the version, the data folder, a single instance, and `/show` and `/exit` handed to the running copy ([#7](https://github.com/anefzaoui/mistercleaner/issues/7))
  - ✅ the log: rotated, written on its own thread, every account's folder name hidden ([#8](https://github.com/anefzaoui/mistercleaner/issues/8))
  - ✅ wired into the app: a second launch brings the running window forward; the data folder refuses links, gets its own access rule and is held in place while the app runs ([#41](https://github.com/anefzaoui/mistercleaner/issues/41))
  - ✅ a crash watcher: after a crash or a freeze, the next start offers the report to read, copy or open as a GitHub issue; nothing is sent by itself ([#15](https://github.com/anefzaoui/mistercleaner/issues/15)).
  - 🔄 settings: the theme and the last section are kept, with backups, and the window says when they can't be; each other option comes with the feature it changes ([#16](https://github.com/anefzaoui/mistercleaner/issues/16))
  - 🔄 a signed update check and download: the check runs from the bottom bar's link, and the verified download is built; the window and applying the update come next ([#17](https://github.com/anefzaoui/mistercleaner/issues/17))
- 📋 Translations: every visible text through one catalogue ([#45](https://github.com/anefzaoui/mistercleaner/issues/45)).
- ✅ One build for Windows 7 SP1 to 11, 64-bit and 32-bit
  ([#91](https://github.com/anefzaoui/mistercleaner/issues/91)); a PC without OpenGL 2.0 gets a message
  that says what to do, not the window yet ([#99](https://github.com/anefzaoui/mistercleaner/issues/99)).
- 📋 An installer and zips, signed releases
  ([#44](https://github.com/anefzaoui/mistercleaner/issues/44)).

## Screenshots

At 100 % scale, in light and dark, with placeholder content where the features aren't built yet.
System Info's is a little older than the others.

<table>
  <tr>
    <td width="50%"><img src="docs/images/health-check.webp" alt="The Health Check section, with its Start button"><br><sub><b>Health Check</b>: one button to check privacy, space, speed and security (planned).</sub></td>
    <td width="50%"><img src="docs/images/registry.webp" alt="The Registry section: the list of registry checks, the results table, and the Scan for Issues button"><br><sub><b>Registry</b>: the checks to run, and a backup before every fix (planned).</sub></td>
  </tr>
  <tr>
    <td><img src="docs/images/tools-uninstall.webp" alt="The Tools section on its Uninstall page, with the list of tools on the left"><br><sub><b>Tools</b>: Uninstall, Startup, Disk Analyzer and the others (planned).</sub></td>
    <td><img src="docs/images/system-info.webp" alt="The System Info section's Summary in foldable cards: Windows and its uptime, the processor with its clock and load bar, memory in use and committed with bars, and the motherboard"><br><sub><b>System Info</b>: this PC's hardware and its live values, every line selectable and copyable (Summary, Operating System, CPU, RAM and Motherboard so far).</sub></td>
  </tr>
  <tr>
    <td><img src="docs/images/main-custom-clean-dark.webp" alt="Custom Clean in dark mode: the dark sidebar and lists, the items to clean, and the Analyze and Run Cleaner buttons"><br><sub><b>Dark mode</b>: Custom Clean, following Windows or chosen.</sub></td>
    <td><img src="docs/images/tools-uninstall-dark.webp" alt="The Tools section in dark mode on its Uninstall page, each tool in the list with its own icon"><br><sub><b>Dark mode</b>: Tools, each page with its own icon.</sub></td>
  </tr>
</table>

## Windows versions

Mister Cleaner is made for **Windows 7 SP1 to Windows 11**. There are no releases
yet: today you build it from source, and the build made with Rust's Windows 7 targets, 64-bit or
32-bit, is the one for all of them. CI checks that Windows 7 SP1 has every function it imports
([Windows 7](docs/windows-7.md), [#91](https://github.com/anefzaoui/mistercleaner/issues/91)).
It has been tried on Windows 11, and in virtual machines on Windows 7 SP1 (64-bit and 32-bit) and
Windows 10. It draws with OpenGL 2.0 or later, which a PC gets with its graphics driver. Installers
and zips come with the first releases ([#44](https://github.com/anefzaoui/mistercleaner/issues/44)).
It is a Windows program only: there is no macOS or Linux version.

## Not a reverse-engineering project

Mister Cleaner is an independent, clean-room program: a new implementation of a familiar way of
working, not a copy of anyone's software.

- **No one else's code or assets.** It contains no code, binaries, artwork, icons, sounds or
  text beyond short functional labels (such as "Custom Clean" or "Run Cleaner") from CCleaner,
  Speccy or any other Piriform or Gen Digital product. The logo was
  generated for Mister Cleaner with Google's Nano Banana 3, and every icon is drawn for it
  ([ATTRIBUTION.md](ATTRIBUTION.md)).
- **Nothing taken apart.** Their programs are never disassembled, decompiled, debugged or
  patched, and their licensing and trials are never touched.
- **Learned as a user learns.** The layout comes from using the programs as a user and from
  their public documentation; the measured layout is written in our own words in
  [docs/spec/](docs/spec/README.md).
- **Not affiliated.** Mister Cleaner isn't affiliated with, endorsed by or connected to Piriform
  or Gen Digital. "CCleaner" and "Speccy" are trademarks of their owner, named here only to
  describe the layout people already know.

## For developers

### Build from source

There is no release yet, so building it is the way to try it. You need Windows, Git and
[Rust](https://rustup.rs) (stable, 1.98 or later; `rust-toolchain.toml` picks it):

```sh
git clone https://github.com/anefzaoui/mistercleaner
cd mistercleaner
cargo run -p mcl-app
```

`cargo build --release` makes `target\release\mistercleaner.exe`, for this computer: it needs
Microsoft's Visual C++ runtime, so don't pass it on. The program for other people is built as
[docs/windows-7.md](docs/windows-7.md) says, for every Windows from 7 on. Nothing in it changes your
system yet: a page only reads, or says that it isn't built yet.

| Command | What it does |
| --- | --- |
| `cargo run -p mcl-app -- --section <id>` | Opens straight on a section: `health`, `custom`, `registry`, `tools`, `debloat`, `sysinfo`, `options`; a sub-page as `tools/startup` |
| `cargo test --workspace --locked` | The tests |
| `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings` | The lint CI runs |
| `MCL_DATA_DIR=<empty folder>` | Gives a test copy its own data folder (debug builds only; a release ignores it) |
| `mistercleaner /show <id>`, `mistercleaner /exit` | A second launch: the running copy shows that section and comes forward, or closes |
| `tools\dev\shot.ps1 -Section <id> -Out <png>` | A screenshot of one section, from a copy opened off the screen and not activated, then closed: how these pictures were made |

### Layout

A Cargo workspace; [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) explains how the pieces fit.

| Crate | What it is |
| --- | --- |
| [`mcl-app`](crates/app) | The desktop app (`mistercleaner.exe`), on [egui](https://github.com/emilk/egui) |
| [`mcl-changes`](crates/changes) | The change engine: preview, restore point, journal, and an exact undo wherever there can be one (not used by the app yet) |
| [`mcl-cleaners`](crates/cleaners) | Custom Clean's items, read from BleachBit's CleanerML and Winapp2, and a read-only Analyze of what each would remove |
| [`mcl-crash`](crates/crash) | The log, and the crash watcher with its reports |
| [`mcl-ipc`](crates/ipc) | The data folder, the single instance, and the commands a second launch hands to the running copy |
| [`mcl-settings`](crates/settings) | The settings file: backups, damaged files set aside, migrations, written on its own thread |
| [`mcl-sysinfo`](crates/sysinfo) | System Info's facts: each category's readers, pages and copies |
| [`mcl-update`](crates/update) | The signed update check and download: GitHub's latest release, verified against its signed checksums (the app runs the check from its bottom bar; the download isn't used yet) |
| [`mcl-version`](crates/version) | The version and its forms: Windows' four numbers, the release tag, which version is newer; the program's version info |

## Contributing

Mister Cleaner is young, and help is welcome.

- **Bugs:** open an [issue](https://github.com/anefzaoui/mistercleaner/issues/new/choose).
- **Ideas:** start a [discussion](https://github.com/anefzaoui/mistercleaner/discussions); an
  agreed idea becomes an issue before any code.
- **Pull requests:** start with [CONTRIBUTING.md](CONTRIBUTING.md). Every change is run for real
  and says how (`Verified:`), names its issue with `Refs #N`, and updates
  [ROADMAP.md](ROADMAP.md). AI assistants follow [AGENTS.md](AGENTS.md).
- **Security problems:** privately, as [SECURITY.md](SECURITY.md) says.

How the project is run is in [GOVERNANCE.md](GOVERNANCE.md), and everyone who takes part follows
the [Code of conduct](CODE_OF_CONDUCT.md).

## Licence and credits

Copyright (c) 2026 Ahmed Nefzaoui. Mister Cleaner is free software under the
[GNU General Public License, version 3](LICENSE) or (at your option) any later version.

Built on [egui](https://github.com/emilk/egui) through the
[anefzaoui/egui fork](https://github.com/anefzaoui/egui) (MIT OR Apache-2.0), shared with
[Mister Download Manager](https://github.com/anefzaoui/misterdownloadmanager), whose log it
adapts. Third-party material and its licences are listed in [ATTRIBUTION.md](ATTRIBUTION.md).
