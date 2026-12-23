# The guard on Claude Code sessions

[guard.py](guard.py) reads each command and file edit before Claude Code runs it, and refuses the
ordinary spellings of acts that can't be taken back. Claude Code starts it from
[settings.json](../settings.json) in every session opened in this repository, subagents included. Other
assistants and your own terminal are not affected. It is the
[AI Rulebook's kit](https://github.com/anefzaoui/ai-rulebook/blob/main/kit/README.md), adapted
([ATTRIBUTION.md](../../ATTRIBUTION.md)).

## What is refused

| Refused | Can it be allowed? |
|---|---|
| Merging a pull request | Only the main session, only in this repository, and only as `gh pr merge <number> --merge --match-head-commit <full SHA>` (add `-R owner/repo` outside a checkout). Never a subagent. |
| Throwing away uncommitted work (`reset --hard` or `--merge`, `clean -f`, `checkout <file>`, `restore`), force pushes, commands too long to judge | No setting allows them. Run it yourself, in your own terminal. `git checkout --ours <file>` and `--theirs <file>` are fine while a merge or rebase is in progress. |
| Changing the files that decide what passes, or deleting or moving their folders (`protected` in [guard.json](../guard.json): CI, the guard, REVIEW.md, the verify skill). The same names are protected in any other repository edited from the session. | Yes, for one checkout (below) |
| `git stash`, skipping hooks, `Fixes #N`, printing the environment or process command lines, reading secrets, deleting by wildcard or relative path, or a whole drive or `.git`, stopping programs by name, servers open to the network | Yes, for a whole session (below), except what a deny rule in settings.json also names, such as `git stash` |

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
  refusal), separated by commas: `GUARD_ALLOW=wildcard-delete claude`. Its subagents share its
  environment, so they get the same.

## Turning it off

- One run: `claude --settings '{"disableAllHooks": true}'`.
- For good, in one checkout: `"disableAllHooks": true` in its `.claude/settings.local.json`.

Both turn off every hook. The deny rules in settings.json stay: no setting of yours lifts them.

## When it runs

- After an update of the folder a session was started in, Claude Code normally picks the new settings
  up by itself, also in a session that is already running.
- Claude Code asks whether you trust the folder before it runs any hook. `claude -p` doesn't ask: it
  runs them.
- It needs Python 3.8 or later and, on Windows, Git Bash. Without Python the calls go ahead, and each
  session says at its start that the guard is off. Without Git Bash, or if the guard fails, is
  missing or can't start, the call shows an error and goes ahead. The deny rules hold in each case.

## What it doesn't do

- The file reading tools are left to the deny rules. Those cover `.env` and nearly every `.env.*` name;
  names that start with `.env.ex`, `.env.sa` or `.env.tem` can be read, so that the examples can.
- It catches mistakes, not intent. A script, a request to GitHub's API with `curl`, or an unusual
  command that writes or reads a file gets past it: `git apply` and `patch` change a protected file
  unseen. `git worktree remove --force` is allowed, though
  it can drop uncommitted work. The branch rules, CI and the review are for the rest.
- A call counts as the main session's when Claude Code sends no `agent_id` with it. A second session
  that an agent starts is a main session, and Claude Code before 2.1.69 never sends the field, so
  there a subagent counts as one too.

Its tests: `python -m unittest discover -s .claude/hooks/tests` (CI runs them). A new rule comes with
the act it refuses and the ordinary commands that look like it.
