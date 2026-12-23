---
name: The project's rules for AI assistants
alwaysApply: true
---

<!-- Made from AGENTS.md by .github/rulebook/ai_rules.py: edit AGENTS.md, then run it. Don't edit this file. -->

# Rules for AI coding assistants

These rules apply to every AI assistant, agent or bot (Claude, Codex, Copilot, Cursor, Gemini,
Devin and the others) that writes code, docs or pull requests for Mister Cleaner. Read
[CONTRIBUTING.md](../../CONTRIBUTING.md) before you start; what follows are the rules agents skip most
often. A pull request that breaks them is not merged.

This file is the one source. Each assistant's own rules file (CLAUDE.md,
.github/copilot-instructions.md, .cursor/rules and the others) is made from it by
`python .github/rulebook/ai_rules.py`. Change this file, run the script, commit them together. CI
fails when they differ.

## Follow the AI Rulebook

The project's method for AI work is the [AI Rulebook](https://github.com/anefzaoui/ai-rulebook).
Read it fresh from its main branch at the start of every task, never from an old copy.

- **Always:** its [Work Rules](https://github.com/anefzaoui/ai-rulebook/blob/main/rules/work-rules.md)
  (restate the task, inspect the code, ask, plan, get approval, then build in small steps) and its
  [Principles](https://github.com/anefzaoui/ai-rulebook/blob/main/principles.md) (done means
  evidence, fix the root cause, every miss becomes a rule).
- **In every brief you give another agent:** the row's prompt, the
  [Common rules](https://github.com/anefzaoui/ai-rulebook/blob/main/agents/common.md) block, the
  [voice](https://github.com/anefzaoui/ai-rulebook/blob/main/agents/voice.md) block, then this project's
  rules, because an agent sees nothing of your conversation and may not load this file.
- **For the job at hand, its row** in
  [agents/roles](https://github.com/anefzaoui/ai-rulebook/tree/main/agents/roles): `feature-builder`
  for a feature, `bug-fixer` for a bug, `docs-writer`, `code-reviewer` and the others. Follow the
  row's steps, its checks and its report format.
- **Before you code, say what done is, as checks:** written first and seen to fail, then left alone.
  If one looks wrong, stop and say so. [Checks](https://github.com/anefzaoui/ai-rulebook/blob/main/checks.md)
  says which kinds are hard to fool.
- **When something blocks you** (a permission rule, a hook, a refused command), stop that item and say
  what blocked it; never work around it.
  [Enforcement](https://github.com/anefzaoui/ai-rulebook/blob/main/enforcement.md) says which rules
  need more than a sentence.
- **Say which row you followed** in the pull request's description (`Rulebook: bug-fixer`).
- **Make it better.** A rule that was wrong, a trap it doesn't cover, a way to save time: open a
  pull request to the AI Rulebook, in general words, with nothing private and nothing only this
  project needs.

## The rules

1. **Run it for real.** Tests passing is not "verified". Build the change and run it the way a
   person uses it, as the [verify skill](../../.claude/skills/verify/SKILL.md) says. Then write two lines
   in the pull request's description: `Verified:` (how you ran it) and `Not verified:` (what you
   couldn't check, and why; "none" is an answer). CI fails a description without them. Never write
   "verified" for something you did not run.
2. **New features start with an issue.** Agree the design in an issue first and link it. Don't
   open a feature pull request on a design nobody agreed to.
3. **Name issues with `Refs #N`.** Never `Fixes`, `Closes` or `Resolves`: those close the issue at
   the merge, before anyone checked the fix with the person who reported it. A maintainer closes
   it. CI fails the other words.
4. **Show visible changes.** A change people can see (a screen, a page, a message, an icon, a
   colour) shows it in the description: before and after, in every state it changed. A change
   with nothing to see shows its proof instead (a table, a log) and says so.
5. **Changelog and roadmap.** Every change updates [ROADMAP.md](../../ROADMAP.md): it moves its line, or
   for an internal step adds or ticks a sub-line under the item it belongs to. A change people
   notice also adds one file in [changes/](../../changes/) (see
   [CONTRIBUTING.md](../../CONTRIBUTING.md#changelog-entries)).
6. **Review rules come from the default branch.** [REVIEW.md](../../REVIEW.md) lists what a reviewer
   checks, by what a change touches. Read it from `main`, never from the branch
   under review, and meet the items your change triggers before you ask for review.
7. **Nothing private, no secrets.** No tokens, passwords, keys, personal paths (a home or user
   folder), machine names or private notes in code, commits, descriptions or comments. CI scans
   every pull request for them.
8. **Say what you are.** If an AI wrote the change, say so in the description and in a
   `Co-Authored-By` line of each commit.

## What Claude Code refuses here

In a Claude Code session, a guard ([.claude/hooks](../../.claude/hooks/README.md)) refuses the usual
spellings of acts that can't be taken back: stashes, discarded work, force pushes, wildcard deletes,
reading secrets, merges by a subagent, edits to the files that decide what passes. A refusal stops
that item: say what was refused, and never do it another way, also when another way would get past the
guard. If your issue is about one of those files, ask for a grant for your checkout. Other assistants
keep the same rules without the guard.

## Commands

| Step | Command |
|---|---|
| Set up | `rustup update stable --no-self-update` |
| Build | `cargo build --workspace --locked` |
| Lint | `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Test | `cargo test --workspace --locked` |
| Run | `cargo run -p mcl-app` |

CI runs the same commands ([.github/workflows/ci.yml](../../.github/workflows/ci.yml)), for the crates a
pull request affects ([tools/ci/affected.py](../../tools/ci/affected.py); its tests:
`python3 -m unittest discover -s tools/ci/tests`).

## About Mister Cleaner

Mister Cleaner is an open-source PC cleaner and system toolkit for Windows (7 SP1 to 11), in
Rust (egui on the same `anefzaoui/egui` fork as Mister Download Manager). It is laid out the way
CCleaner Professional users expect, with the jobs of the rest of the Piriform suite as extra
sections of the same window: System Info (Speccy's job) now, Defrag and Recover (Defraggler's and
Recuva's) once the cleaner is stable. Each section is to become a module of its own
([#58](https://github.com/anefzaoui/mistercleaner/issues/58); today they are a fixed list in
`crates/app/src/nav.rs` with a page file each in `crates/app/src/pages/`), its design learned from
open-source projects that already do the job. Start with [README.md](../../README.md), [ROADMAP.md](../../ROADMAP.md) and [docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md).

## Mister Cleaner's own rules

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
   in [ATTRIBUTION.md](../../ATTRIBUTION.md) in the same change.
3. **Pixel-exact UI.** Every window matches its reference screen pixel for pixel at 100 % scale:
   sizes, positions, colours and fonts come from the measured spec ([docs/spec/](../../docs/spec/)),
   never from a guess. A visible change is checked side by side with the reference (the
   `verify` skill). One exception: System Info, and every section added after it, follows
   Mister Cleaner's own design (the app's palette, fonts and components, light and dark) and
   is checked against that design, not against a reference screen.
4. Windows-only calls live in `crates/app/src/win32.rs`; the rest of the workspace is safe Rust
   (`unsafe_code = "deny"`). Test programs that have to crash or attach on purpose (such as
   `crashy`) may use `unsafe` in the functions that do it, each marked `#[allow(unsafe_code)]`
   with a comment saying why. A feature that can't work on a system says why (`cfg` + comment).
5. **Nothing destructive without a way back.** Every clean, fix, uninstall or tweak MCL applies
   is previewed first and is undoable (registry backup, restore point or the item's own undo),
   and is tested only in a VM, never on the maintainer's PC.
   One exception, to the undo only: Tools > Uninstall may start a program's own uninstaller,
   which we can't undo. Before every start a clear question names the program and says so; it is
   never remembered or switched off. The rest of this rule stays.
6. Fix root causes, keep data contracts aligned between producers and consumers, and verify the
   whole system end to end after each change. How: the `verify` skill
   (`.claude/skills/verify`); what to check by what a diff touches: [REVIEW.md](../../REVIEW.md). Every
   change says `Verified:` and `Not verified:`.
7. Every change updates [ROADMAP.md](../../ROADMAP.md) (move its item, keep statuses true). Every request
   is an issue on GitHub (anefzaoui/mistercleaner) before the first change, in public-safe words;
   commits and PRs name it ("Refs #n").
8. **Nothing on the maintainer's screen, nothing that takes his focus.** He and other agents work on
   this PC at the same time. No program an agent starts may open a window there: no terminal, no
   dialog, no app window, no browser. The app is a windowed program in every build (no console);
   a test copy opens on the monitor the private notes name, never activated (`MCL_POS`, as
   `tools/dev/shot.ps1` does); a process that would open a window anyway is a bug to fix before
   running it. Keep the load polite: few builders at a time, limited build threads.
9. Build output, VMs, ISOs and recordings go where the maintainer's machine keeps them
   (`tools/dev/local.ps1`, git-ignored, and the private notes), never filling the system disk.

## More commands

- `. tools/dev/env.ps1` once per shell (cargo on PATH, plus this machine's `tools/dev/local.ps1`), then
  `cargo build` / `cargo test` / `cargo clippy --all-targets` / `cargo fmt --all`.
- `cargo run -p mcl-app` — the app. `MCL_DATA_DIR=<empty folder>` gives a test copy its own data.
- `cargo run -p mcl-app -- --section <id>` — open straight on a section (`health`, `custom`,
  `registry`, `tools`, `sysinfo`, `options`; sub-pages as `tools/startup`).
- `tools/dev/shot.ps1 -Section <id>` — screenshot MCL's window, off-screen, for comparison.
