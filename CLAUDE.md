# Mister Cleaner (MCL) — agent guide

Mister Cleaner is an open-source PC cleaner and system toolkit for Windows (7 SP1 to 11), in
Rust (egui on the same `anefzaoui/egui` fork as Mister Download Manager). It is laid out the way
CCleaner Professional users expect, with Speccy's job (System Info) as an extra section of the
same window (defrag and file recovery were dropped on 2026-12-17: not worth their cost). Start
with [README.md](README.md), [ROADMAP.md](ROADMAP.md) and [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Rules

1. **Clean room.** MCL contains no code, binaries, artwork, icons, sounds or prose from CCleaner,
   Defraggler, Recuva, Speccy or any other Piriform/Gen Digital product. Never disassemble,
   decompile, debug-attach or patch any of their files, never read their program folders,
   settings or resources, and never bypass licensing or trial. Behaviour and layout are learned
   only from black-box use of the maintainer's licensed copies and from public documentation.
   Short functional labels a user needs to find their way ("Custom Clean", "Startup",
   "Analyze") may match; longer texts are written in our own words; every icon is drawn by us.
   Observation notes and screenshots of those products are private: they live outside this
   repository (where: the maintainer's private notes).
   On the maintainer's own PC the reference apps are only **looked at and navigated**: no scan,
   analysis or check of any kind (Analyze, Scan for Issues, Health Check, Defraggler's Analyze,
   Recuva's scan), since they act on his real browsers and files and ask to close his programs.
   Result and progress screens are observed only in a VM with its own copies of the apps.
   No agent sends real mouse or keyboard input on the maintainer's desktop (other agents and
   the maintainer work there at the same time): observation there is passive (reading the
   screen while he clicks), and anything that needs input runs in a VM.
2. **Debloater scripts as references.** Cleaning and tweak features may follow what open-source
   Windows debloater scripts do, one item per tweak in MCL's layout (never a bulk "run all").
   Only code under a GPL-3.0-compatible licence may be adapted, its source and licence written
   in [ATTRIBUTION.md](ATTRIBUTION.md) in the same change.
3. **Pixel-exact UI.** Every window matches its reference screen pixel for pixel at 100 % scale:
   sizes, positions, colours and fonts come from the measured spec ([docs/spec/](docs/spec/)),
   never from a guess. A visible change is checked side by side with the reference (the
   `verify` skill).
4. Windows-only calls live in `crates/app/src/win32.rs`; the rest of the workspace is safe Rust
   (`unsafe_code = "deny"`). A feature that can't work on a system says why (`cfg` + comment).
5. **Nothing destructive without a way back.** Every clean, fix, uninstall or tweak MCL applies
   is previewed first and is undoable (registry backup, restore point or the item's own undo),
   and is tested only in a VM, never on the maintainer's PC.
6. Fix root causes, keep data contracts aligned between producers and consumers, and verify the
   whole system end to end after each change. How: the `verify` skill
   (`.claude/skills/verify`); what to check by what a diff touches: [REVIEW.md](REVIEW.md). Every
   change says `Verified:` and `Not verified:`.
7. Every change updates [ROADMAP.md](ROADMAP.md) (move its item, keep statuses true). Every request
   is an issue on GitHub (anefzaoui/mistercleaner) before the first change, in public-safe words;
   commits and PRs name it ("Refs #n").
8. Build output, VMs, ISOs and recordings go where the maintainer's machine keeps them
   (`tools/dev/local.ps1`, git-ignored, and the private notes), never filling the system disk.

## Commands

- `. tools/dev/env.ps1` once per shell (cargo on PATH, plus this machine's `tools/dev/local.ps1`), then
  `cargo build` / `cargo test` / `cargo clippy --all-targets` / `cargo fmt --all`.
- `cargo run -p mcl-app` — the app. `MCL_DATA_DIR=<empty folder>` gives a test copy its own data.
- `cargo run -p mcl-app -- --section <id>` — open straight on a section (`health`, `custom`,
  `registry`, `tools`, `sysinfo`, `options`; sub-pages as `tools/startup`).
- `tools/dev/shot.ps1 -Section <id>` — screenshot MCL's window, off-screen, for comparison.

## Working rules

The owner's AI Rulebook (https://github.com/anefzaoui/ai-rulebook, read fresh from `main`)
applies: its Work Rules (`rules/work-rules.md`) for every task, and its agent rows
(`agents/roles/*.md`) plus `agents/common.md` for every subagent brief. Briefs point at the
verify skill instead of retyping it.

## Maintainer notes

The maintainer's private notes, when present, add to these rules:

@notes/private/CLAUDE.private.md
