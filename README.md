# Mister Cleaner

An open-source PC cleaner and system toolkit for Windows 7 SP1 to Windows 11, written in Rust:
cleaning, registry, startup and uninstall tools, defragmentation, file recovery and system
information in one window, laid out the way users of the classic cleaners expect.

Status: early. The first user interface is being built; nothing cleans yet. See
[ROADMAP.md](ROADMAP.md).

Mister Cleaner is an independent project. It is not affiliated with Piriform or Gen Digital, and
contains none of their code, artwork or text.

## Build

```
. tools/dev/env.ps1     # cargo on PATH, plus this machine's tools/dev/local.ps1
cargo run -p mcl-app
```

## Licence

GPL-3.0-or-later. See [LICENSE](LICENSE) and [ATTRIBUTION.md](ATTRIBUTION.md).
