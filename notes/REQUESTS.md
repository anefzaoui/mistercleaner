# Requests

Requests now live as issues on https://github.com/anefzaoui/mistercleaner/issues (R1 is #1, R2 is
#2, R3's capture work is #3). This file keeps the first ones, as they were logged before the repo.

## R1 — 2026-12-17 — Start the project; first UI as fast as possible

> "Okay, this is a new project. We are going to make it exactly like my hyper-successful project
> [Mister Download Manager] … another black box re-implementation. Of course, we are not allowed
> to steal code, to steal icons or text or anything from the original CCleaner project. … copy
> its UI like verbatim. So the very first task is to come up with the exact UI and have all the
> exact tabs … with placeholder content until we start getting the actual features in. … Windows
> 7 up to Windows 11 … use the debloater code … not as a bulk, but as a structuring in the same
> layout of CCleaner, so that each one is an individual feature … Eventually, we will include all
> of the added items in the screenshots: CCleaner, Defraggler, Recuva, and Speccy. … everything is
> gonna be local until I see an entire dashboard, an entire user interface. … I want the first UI
> to be ASAP."

> (Plan approval) "I need the CCleaner … implementation of the UI to be pixel by pixel … all the
> details. And we add an extra tab for Speccy and any other."

Decisions:
- Name: **Mister Cleaner** (MCL).
- Defraggler, Recuva and Speccy become extra sidebar sections (Defrag, Recover, System Info)
  between Tools and Options.
- Stack: Rust + egui on the same `anefzaoui/egui` fork commits as MDM; GPL-3.0-or-later.
- Local only (no GitHub) until the owner has seen the whole UI.
- Reference observation: black-box, by use of the maintainer's licensed copies; notes private,
  outside the repository.
- Windows 7 build: after the first UI, the way MDM did it (Rust's win7 targets, OpenGL).

## R2 — 2026-12-17 — Missing UI-library features go into the library

> "If our libraries for UI can't do something, we have the feature, okay? We add it to the
> library and we send it, and to GitHub and all that." … "You just make sure that anything you
> add to the UI library doesn't break MDM."

First case: CCleaner's text is Tahoma drawn by GDI with ClearType; egui's glyph atlas holds one
coverage value per pixel, so it can't draw ClearType's colour fringes. Stopgap for the first UI:
MCL draws each string with GDI on its known background (`crates/app/src/win32.rs`, `text.rs`).
Then: the egui fork (`anefzaoui/egui`) gets ClearType text on a known background through its
glyph-rasterizer hook, on its own branch, additive and off by default; MDM is built and tested
against that commit before it's pushed; MCL pins it and drops its stopgap.

## R3 — 2026-12-17 — Care on the maintainer's PC

An observation run started a scan in a reference app on the maintainer's PC, and drove his mouse
pointer while he and other agents were working; the scan reached into his own programs (nothing
was deleted). The maintainer: observing the apps is fine, carefully; his data is not to be touched.

Rules (CLAUDE.md rule 1, verify skill §3): on the maintainer's own PC the reference apps are only
looked at and navigated, never scanned; no agent sends real mouse or keyboard input on his
desktop; anything that needs input or a scan runs in a VM.
