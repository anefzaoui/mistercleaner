# Roadmap

What is planned for Mister Cleaner, what is being built, and what is done. Each item links to
its issue, where the details and the discussion are. Released changes are in
[CHANGELOG.md](CHANGELOG.md).

✅ done · 🔄 being built · 📋 planned · 🔍 looking into it

Every pull request updates this file in the same pull request: it moves its item (or adds it), and
an internal step adds or ticks a sub-line under the item it belongs to. Keep the statuses true, and the words public-safe: no security details beyond what the
changelog says.

## Next version

- 🔄 First UI: every section and sub-page laid out pixel for pixel, with placeholder content ([#1](https://github.com/anefzaoui/mistercleaner/issues/1))
  - ✅ Header, sidebar, bottom bar, Custom Clean, Registry, the logo
  - ✅ System Info, with this PC's facts
  - 📋 Health Check, every Tools and Options page (waiting on reference captures, [#3](https://github.com/anefzaoui/mistercleaner/issues/3))
- 🔄 Foundations from Mister Download Manager: crash watcher and reports, settings, translations, signed updates ([#5](https://github.com/anefzaoui/mistercleaner/issues/5))
  - ✅ Version source, data folder, single instance and /show, /exit (crates only; wiring next) ([#7](https://github.com/anefzaoui/mistercleaner/issues/7))
  - ✅ The log: rotated, on its own thread, every account's folder hidden (crate only; wiring next) ([#8](https://github.com/anefzaoui/mistercleaner/issues/8))
  - 🔄 Settings store: backups, damaged files set aside, migrations, written on its own thread (crate; Options binding next) ([#16](https://github.com/anefzaoui/mistercleaner/issues/16))
- 📋 ClearType text drawn by the egui fork instead of the app ([#2](https://github.com/anefzaoui/mistercleaner/issues/2))

## Later

- 📋 Translations: every visible text through one catalog
- 📋 Windows 7 SP1 build (Rust's win7 targets, OpenGL), tested in VMs
- 📋 Installer and portable zip
- 📋 Custom Clean: Analyze and Run Cleaner, previewed and undoable
- 📋 Registry: scan, backup, fix
- 📋 Tools: Uninstall, Software Updater, Startup, Browser Plugins, Disk Analyzer, Duplicate Finder, System Restore, Drive Wiper
- 📋 Debloat items, one per tweak, from GPL-compatible debloater scripts
- 📋 Options
