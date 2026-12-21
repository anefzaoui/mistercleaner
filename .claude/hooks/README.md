# The guard on Claude Code sessions

[guard.py](guard.py) reads each command and file edit before Claude Code runs it, and refuses what
can't be taken back. Claude Code starts it from [settings.json](../settings.json) in every session
opened in this repository, subagents included. Other assistants and your own terminal are not
affected. It is the [AI Rulebook's kit](https://github.com/anefzaoui/ai-rulebook/blob/main/kit/README.md),
adapted ([ATTRIBUTION.md](../../ATTRIBUTION.md)).

## What is refused

| Refused | Can it be allowed? |
|---|---|
| Merging a pull request | Only the main session, and only as `gh pr merge <number> --merge --match-head-commit <full SHA>`. Never a subagent. |
| Throwing away uncommitted work (`reset --hard`, `clean -f`, `checkout -- file`, `restore`), force pushes | No setting allows them. Run it yourself, in your own terminal. |
| Editing the files that decide what passes (`protected` in [guard.json](../guard.json): CI, the guard, REVIEW.md, the verify skill) | Yes, for one checkout (below) |
| `git stash`, skipping hooks, `Fixes #N`, printing the environment or process command lines, reading secrets, deleting by wildcard or relative path or a whole drive, stopping programs by name, servers open to the network | Yes, for a whole session (below) |

Each refusal says why and what to do instead.

## Allowing an act

- **One checkout, for work about CI, the review list or the verify skill.** Put this in the
  checkout's `.claude/guard.local.json` (git ignores it), and delete it when the work is done:

  ```json
  {"allow": ["protected-path"], "why": "Refs #138"}
  ```

  You can write it, or the main session can: Claude Code then asks you first. A subagent can't.
  Every edit it allows is shown in the session.
- **One session.** Start it with `GUARD_ALLOW` set to the ids (they stand in brackets in a
  refusal), separated by commas: `GUARD_ALLOW=stash claude`. Its subagents share its environment,
  so they get the same.

## Turning it off

- One run: `claude --settings '{"disableAllHooks": true}'`.
- For good, in one checkout: `"disableAllHooks": true` in its `.claude/settings.local.json`.

Both turn off every hook. The deny rules in settings.json stay: no setting of yours lifts them.

## What it doesn't do

- It reads what a command says, not what a program does: a script that merges or writes a protected
  file gets past it. So does a second session started by an agent, which counts as a main session.
  The branch rules, CI and the review are what hold then.
- It needs Python 3.8 or later and, on Windows, Git Bash. Without Python the calls go ahead, and each
  session says at its start that the guard is off. Without Git Bash each call shows a hook error and
  goes ahead. The deny rules hold in both cases.

Its tests: `python -m unittest discover -s .claude/hooks/tests` (CI runs them). A new rule comes with
the act it refuses and the ordinary commands that look like it.
