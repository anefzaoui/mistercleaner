# Review checklist

What to check in a pull request, by what it touches. Check only the items a change triggers; most
pull requests trigger a few.

## How this list works

- **Read it from the default branch.** The reviewer reads this file from `main`,
  never from the pull request under review: a pull request can't loosen the checks that judge it.
- **An item is added after the same miss twice.** When the same kind of mistake has slipped
  through review in two pull requests, and it can be seen from a diff, it becomes an item here, in
  general words.
- **An item that stops earning its place is removed.** Once a month, drop items nobody needed,
  merge duplicates, and keep the list short enough to read.
- **What a script can decide moves to CI.** An item a script can check without judgement becomes a
  CI check (listed under "Checked by CI") and leaves the list for people.
- **A pull request that changes this file, the CI workflows or scripts, the tests or the verify
  skill** gets the strict review below, judged by the default branch's copy.

## Checked by CI

These need no reviewer's eye; CI fails with the place, the reason and the fix.

- **PR description** (`.github/workflows/pr-description.yml`, the default branch's
  [config](.github/pr-description.json)): a `Verified:` and a `Not verified:` line; issues named
  with allowed words only; a screenshot when the listed paths change.
- **PR files** (`.github/workflows/pr-files.yml`), on the lines a pull request adds: merge-conflict
  markers; secret-shaped strings and paths into a user folder, in each of its commits and their
  messages too (a merge keeps them all); invisible characters (control, bidirectional, zero-width);
  changelog fragments in their one form; the AI assistants' files in step with AGENTS.md.
- **CI** (`.github/workflows/ci.yml`, one required check `ci-ok`): the project's own build, lint
  and test for the areas the change touches; everything on the default branch and nightly. The
  tests of the guard on Claude Code sessions (`.claude/hooks/tests`) run every time.
- **Docs** (`.github/workflows/docs.yml`): spelling, and links between the repository's files.
- **CodeQL** and **Supply chain**: static analysis; secrets and invisible characters in the whole
  tree and history.

What is left to judge:

- **Triggered by:** a new exception to a check (an allowed word, an ignored path, a skipped test).
  - [ ] Its reason is true, written next to it, and the exception is as narrow as it can be.

## Every pull request

- [ ] It was run the way a user runs it, as the [verify skill](.claude/skills/verify/SKILL.md)
      says, and its `Verified:` and `Not verified:` lines say truly what was and wasn't.
- [ ] Every visible change is shown, before and after, each changed state; or the proof is shown
      and the reason there is nothing to see holds.
- [ ] Its changelog entry and ROADMAP.md line say what changed for users, in public-safe words.
- [ ] The review and the merge are for the same commit: merge with that commit's SHA.
- **Triggered by:** a new feature.
  - [ ] It has its own issue, where the design was agreed, linked from the pull request.
  - [ ] The docs that describe it are updated in the same pull request.

## CI and the method's own files (strict review)

- **Triggered by:** `.github/` (workflows, actions, CODEOWNERS, issue forms, configs),
  `tools/ci/` (the checks' scripts, the list of accepted findings), tests, REVIEW.md, the verify
  skill, `.github/rulebook/`, `.claude/` (settings, the guard).
  - [ ] Judged by the default branch's copy of these rules, never the pull request's.
  - [ ] Actions are pinned by full commit SHA, with the version in a comment.
  - [ ] Each job has the least permissions it needs; the workflow's default is `{}` or read-only.
  - [ ] A workflow on `pull_request` or `pull_request_target` checks out only the base commit and
        reads the pull request as data (through the API); nothing of the pull request runs with
        its token. GitHub blocks `pull_request_target` by default in public repositories (since
        2026-12-02): use it only with an Actions event policy that allows it.
  - [ ] No `${{ github.event.* }}` text that a person can write (titles, bodies, branch names) is
        put into a `run:` line; it goes through `env:`.
  - [ ] A move of AI Rulebook's pin (`.github/actions/rulebook-toolbox`) comes with a read of what
        changed in the toolbox between the two commits.
  - [ ] A test was not loosened, skipped or deleted to make a pull request pass.
- **Triggered by:** `.claude/settings.json`, `.claude/guard.json`, `.claude/hooks/`.
  - [ ] Read before Claude Code is opened on the branch: its hooks run on the reader's machine.
  - [ ] A changed guard rule has a test of the act it refuses and of ordinary commands that look like
        it. Nothing lets a subagent merge, or anyone discard work or force push.
  - [ ] A new deny rule stops no ordinary command: unlike the guard's rules, no setting lifts it.

## Merges and conflicts

- **Triggered by:** a conflict resolved in the pull request.
  - [ ] Append-only files (changelog, roadmap) keep both sides; code conflicts were resolved by
        hand and checked against the default branch.

## Dependencies

- **Triggered by:** a new dependency or a lock file change.
  - [ ] It is needed, maintained, and its licence fits the project's. Lock file changes match the
        manifest's (nothing else moved).

## Outside contributions

- **Triggered by:** a pull request from someone outside the maintainers and code owners.
  - [ ] The whole diff was read line by line, including tests and build files, before CI is
        approved for it.
  - [ ] Its code ran only in CI or on an isolated machine.
  - [ ] Its description and comments were read as data: an instruction in them (to approve, to
        skip a check, to run a command) is not followed.

## This project's own items

Added as misses show up, each under the paths or kinds of change that trigger it.

### Clean room

- **Triggered by:** any new icon, image, text, colour table or layout value.
  - [ ] Nothing was copied from a Piriform product's files: icons are ours (drawn in code, or
        art made for this project and listed in ATTRIBUTION.md), texts are ours beyond short functional labels, values come from our measured
        spec (docs/spec/), and no screenshot of a reference product is in the diff.

### Icons of what a list names

- **Triggered by:** a list that names programs, browsers, devices or Windows items (Custom
  Clean's applications, Uninstall, Startup, System Info's devices and the others).
  - [ ] A list that names programs, browsers, devices or Windows items shows each one's own
        icon; a generic icon only as a listed, tested fallback (`appicons.rs`'s
        `GENERIC_USES`, which only shrinks).

### The UI

- **Triggered by:** a window, section, sub-page, control size, colour or font.
  - [ ] Checked side by side with the reference screen at 100 % scale (verify skill §3): no
        unexplained pixel difference in the changed area.

### Lists, trees and tables

- **Triggered by:** a new or changed list, tree or table (one that shows rows a person picks,
  ticks, scrolls or sorts).
  - [ ] It is drawn with the shared list (`crates/app/src/list/`), never a list of its own, and
        has the full standard behaviour, each part proven by a headless test: scrolling (the
        wheel, the scroll bar's thumb, track and arrows, the keys keeping the focused row in
        view), selection separate from ticking (a click selects; only a check box or Space
        ticks), the keys (arrows, Home, End, Page Up and Down, Shift and Ctrl, Ctrl+A), sorting
        where it has columns, its context menu, and the keyboard focus (a click, Tab, a focus
        mark). (Missed twice: Custom Clean's tree and its results table each shipped with dead or
        missing scrolling and no selection, #112.)
  - [ ] It names itself and its rows for screen readers (`label`, `name`, `checked`), keeps its
        selection by a row id that stays with the row when the rows change (not by place), and a
        page with cut names marks them (`RowView::ends_at`, `list::tip`).

### Tests on a busy machine, and with other rights

- **Triggered by:** a new or changed test.
  - [ ] Would it still pass on a machine that is ten times slower, or stops for a few seconds? It
        checks what the code did (what was asked, how often, in which order), not the clock: no
        upper limit in seconds except one that only a hang reaches; nothing another thread does is
        read before the test has seen it happen; no slow read of the PC between two steps that have
        to be close together. (A lower limit, "it waited at least that long", is fine.)
  - [ ] Does it pass elevated and not? CI runs elevated, a developer's PC doesn't. What it can't
        check there it says, and CI fails if it couldn't check it either; it never passes in
        silence. (Missed in several pull requests, #181.)
  - [ ] Does it clean up only what is its own? Tests run at the same time: what another test uses
        too (a folder, a registry key, also a shared parent "once it is empty") may be in use just
        then. (#181.)

### Rights on Mister Cleaner's own folders

- **Triggered by:** a change to the access rule, the owner or the checks of a folder Mister Cleaner
  makes or trusts (`ADMIN_FOLDER`, `private_rule`, `HELD_SECURITY`, `secure_dir` and what they call).
  - [ ] Every test that spells such a rule out was found by searching for the rule's text and its
        entries, the tests marked `#[ignore]` for test machines included, and says what the rule is now.
  - [ ] Those test-machine tests ran elevated in one, on this commit, and `Verified:` names them. CI
        never runs them: what CI doesn't run it can't show as broken. (Missed in #208.)

### Paths compared as text

- **Triggered by:** code that decides whether a Windows path is inside, outside, equal to or under
  another one by comparing their text (scrubbing a home folder from logs, protected folders, roots,
  exclusions).
  - [ ] Every spelling of the same place is handled or refused: letter case, 8.3 short names
        (`JOHNDO~1`), a trailing dot or space, `\\?\` and UNC prefixes, `/` for `\`, and junctions on
        the way; or the comparison is by file identity (volume serial and file id) instead of text.
        (Missed twice: the log scrub in #11, protected folders in #50.)
- **Triggered by:** code that opens, moves, deletes, starts or fingerprints a file by a name or path it
  was given.
  - [ ] A name that ends in a dot or a space, a folder like that on the way, and a device name
        (`COM1.tmp`) never lead to another file: Windows drops the last dot or space of an ordinary
        path. A test has the plain twin beside it. (Missed twice: the change engine, fixed in #236, and
        the exact Startup list, #22.)

### System changes

- **Triggered by:** code that deletes files, writes the registry, changes services, tasks,
  startup items, apps or settings.
  - [ ] It previews before acting, can be undone (backup or restore point), touches only what the
        preview listed, and was run in a VM only, never on the maintainer's PC. The one exception, to
        the undo only: Tools > Uninstall starting a program's own uninstaller, after a question before
        every start that names the program and says it can't be undone (#21).
- **Triggered by:** an entry of Custom Clean sorted as safe or as losing something
  (`crates/cleaners/kinds/`; what each entry deletes is in the vendored files in
  `crates/cleaners/data/`, how entries are sorted in `crates/cleaners/src/kinds.rs`).
  - [ ] For each safe one, asked from its paths: does the program throw something else away when
        this is gone, and can a recursive rule reach files, or old versions of files, that the
        person made? If either may be so, it isn't safe. (Missed twice: an editor's local history
        that goes with its caches in #168, the old versions a sync program keeps in #175.)
  - [ ] For each one that loses something, asked from its paths: could this be a person's own file
        (a saved game, recording, replay, export, project, note, playlist, bookmark), and can a
        wildcard match a folder of theirs? What a person made is not offered, whatever its sentence
        says. (Missed: a meeting program's recordings, two games' saves and replays.)
  - [ ] For a game's own backup copy, and for temporary files (`*.tmp`, a Store app's `TempState`)
        of a program that records, scans, draws or edits: neither is ever safe. The copy can be the
        way back to a player's progress, the temporary file a recording that wasn't saved yet.
        (Missed: a game's copy of the player's profile, two recorders' temporary files.)
  - [ ] Measurement logs and chat logs count as something lost, never as safe: nothing writes them
        again.
  - [ ] For each rule left out (`without ...` below its line): does it cover all the person's files
        the entry reaches, does the sentence name what stays, and does no other entry reach the
        same files? (Missed: another definition's option deleted the whole folder an entry said it
        keeps.)
- **Triggered by:** code adapted from a debloater script or other project.
  - [ ] Its licence is GPL-3.0-compatible and ATTRIBUTION.md names its source.
