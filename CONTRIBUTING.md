# Contributing to Mister Cleaner

Thanks for helping. This page says how to set up, what a pull request needs, and what CI checks.
Everyone who takes part follows the [Code of conduct](CODE_OF_CONDUCT.md). Who decides what is in
[GOVERNANCE.md](GOVERNANCE.md).

- **A bug:** open an issue with the bug form.
- **An idea:** start a discussion first; an agreed idea becomes an issue.
- **A security problem:** never in public. See [SECURITY.md](SECURITY.md).

## Getting set up

| Step | Command |
|---|---|
| Set up | `rustup update stable --no-self-update` |
| Build | `cargo build --workspace --locked` |
| Lint | `cargo fmt --all -- --check && cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Test | `cargo test --workspace --locked` |
| Run | `cargo run -p mcl-app` |

Mister Cleaner builds on Windows, with Rust's stable toolchain (`rust-toolchain.toml` picks it, at
least the workspace's `rust-version`) and Microsoft's C++ build tools. The build that also runs on
Windows 7 SP1 takes a pinned nightly as well, installed by its own script, and NASM for its 32-bit
version: [docs/windows-7.md](docs/windows-7.md).

## Working with an AI assistant

AI assistants are welcome. Whatever wrote a change, the person who opens the pull request answers
for it. The assistant's rules are in [AGENTS.md](AGENTS.md), and each tool's own rules file is
made from it. They follow the [AI Rulebook](https://github.com/anefzaoui/ai-rulebook): say which
of its rows the assistant followed in the description (`Rulebook: feature-builder`), or
`Rulebook: none`.

Claude Code sessions in this repository run a guard that refuses the usual commands that can't be
taken back, such as discarding uncommitted work or a force push. It is a script of ours. Claude Code
asks whether you trust the folder before it runs it; `claude -p` runs it without asking. What it
refuses, how to allow an act and how to turn it off:
[.claude/hooks/README.md](.claude/hooks/README.md). It needs Python 3; without it you can work as
usual, and the session says the guard is off.

## New features: an issue first

A new feature starts as an issue where its design is agreed. A pull request for a feature nobody
agreed to may be closed, however good the code.

## Before you open a pull request

1. **Run it for real**, the way a user does, as the [verify skill](.claude/skills/verify/SKILL.md)
   says. Tests passing is not the same as working.
2. **Write the description** from the template. It needs two lines, which CI checks:
   - `Verified:` how you ran it (which system, which commands, what you saw);
   - `Not verified:` what you couldn't check, and why, or `none`.
3. **Name issues with `Refs #N`.** `Fixes`, `Closes` and `Resolves` close the issue at the merge,
   before the fix is confirmed; CI refuses them. A maintainer closes the issue.
4. **Show visible changes**: before and after, each changed state. A change with nothing to see
   shows its proof instead (a table, a log) and says so.
5. **Update [ROADMAP.md](ROADMAP.md) in every change:** move its line, or for an internal step add
   or tick a sub-line under the item it belongs to. A change people notice also adds a changelog
   entry (below).

What CI checks on every pull request:

| Check | What it looks at |
|---|---|
| `description` | `Verified:` and `Not verified:` lines; allowed issue words only ([config](.github/pr-description.json)) |
| `files` | merge-conflict markers, secret-shaped strings and paths into a user folder (in each commit too), invisible characters, changelog fragments' form, AI rules files in step with AGENTS.md |
| `ci-ok` | the project's own setup, build, lint and test, for the areas the change touches; the tests of the CI scripts and of the guard |
| `docs` | spelling and links between the repository's files, when Markdown changes |
| `codeql` | static analysis for security mistakes |

A failing check says what to fix. A false alarm is worth an issue: the check gets better, and
nobody works around it.

Secrets and paths into user folders are looked for in each commit, its message and its author's
name, as a merge keeps them all: a line that a later commit of the same pull request took out is
still found. (Text in UTF-16 isn't read: git takes it for binary.) Rewrite the branch without it
(`git rebase -i`) and push again; a real secret is revoked first. In tests and comments, write such
a path with a name that stands for anyone (`user`, `name`, `someone`). Once a week the `Supply
chain` run reads the files of the whole history the same way. A made-up path that can't be taken out
any more can be accepted by a maintainer, line by line, with its reason; a secret never:
[tools/ci/history_scan.py](tools/ci/history_scan.py) says how.

### Changelog entries

Each change people notice is one file in [changes/](changes/), never an edit of CHANGELOG.md:
two pull requests never conflict over it. Name it after your branch (`changes/fix-login-timeout.md`).
It holds one section heading and the entry:

```markdown
### Fixed

- Signing in no longer times out on slow connections ([#123](https://github.com/OWNER/REPO/issues/123)).
```

The heading is one of `Added`, `Changed`, `Deprecated`, `Removed`, `Fixed`, `Security`. A second
change goes in a second file. A security fix says only what users need to know, never how the
attack works. At a release the files become the version's section of
[CHANGELOG.md](CHANGELOG.md) ([RELEASING.md](RELEASING.md)).

## Reviews

A maintainer reviews against [REVIEW.md](REVIEW.md), read from the default branch, never from the
pull request. A pull request that changes the CI workflows, the tests, REVIEW.md or the verify
skill gets the stricter review. A pull request is merged as one commit, at the commit that was
reviewed.
