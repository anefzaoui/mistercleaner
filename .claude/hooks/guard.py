#!/usr/bin/env python3
"""guard: refuse, every time, the agent actions a prompt can only ask an agent not to take.

From the AI Rulebook's kit (kit/hooks/guard.py by Ahmed Nefzaoui, CC BY 4.0, see ATTRIBUTION.md),
adapted to Mister Cleaner. README.md beside this file is the maintainer's page: what is refused,
how to allow an act, how to turn it off.

What it does
  Reads one tool call and refuses it when it breaks a rule that must hold every time: a rule whose
  mistake can't be taken back (lost work, a secret in a transcript, a merge) or one that agents broke
  even though their brief said not to. Each refusal says which rule, why, and what to do instead.

  Rules (ids in brackets):
  [stash]           git stash: the stash list is shared by every checkout of a repository.
  [discard-work]    git reset --hard, clean -f, checkout -- / checkout ., checkout -f, switch -f,
                    restore without --staged: they throw away uncommitted work.
  [force-push]      git push --force / -f / --force-with-lease / +ref.
  [skip-hooks]      --no-verify, git commit -n, commit.gpgsign=false, core.hooksPath=...
  [merge]           gh pr merge, gh api .../merge, a merge through GraphQL or a tool server. The main
                    session (not a subagent) may run
                    `gh pr merge <number> --match-head-commit <full SHA>`, and nothing else.
  [closing-word]    "Fixes / Closes / Resolves #N" in a commit or a pull request: write "Refs #N".
  [env-dump]        env, printenv, set, export -p, Get-ChildItem env: ...
  [process-args]    process listings with command lines.
  [secret-read]     reading a configured secret path.
  [wildcard-delete] a delete with a wildcard, or of a computed list (find -delete, xargs, a pipe).
  [relative-delete] a delete by a relative path.
  [root-delete]     a delete of a whole drive, the home folder, or the project's folder or one above.
  [outside-workspace] a write or delete outside the configured workspace (none is set here).
  [protected-path]  a change to a file that decides what passes.
  [kill-by-name]    pkill, killall, taskkill /IM, Stop-Process -Name, Get-Process x | Stop-Process.
  [alias-name]      a PowerShell helper named after a built-in alias.
  [public-bind]     a server started on every interface.

  It reads what the command says, not what a program does once it runs: a script that writes a
  protected file gets past it. CI, the branch rules and the review catch those.

Who is asking
  Claude Code gives a hook `agent_id` when the call comes from a subagent
  (https://code.claude.com/docs/en/hooks#common-input-fields). A call without it is the main
  session's. [merge], [discard-work] and [force-push] can't be lifted by any setting below.

Config: <project>/.claude/guard.json (or $GUARD_CONFIG)
  {"workspace": null, "protected": [...], "secrets": [...], "allow": []}
  $GUARD_WORKSPACE and $GUARD_ALLOW (comma-separated ids) apply to the whole session, its subagents
  included: they share its environment.
  A checkout's own grant, <checkout>/.claude/guard.local.json (git-ignored):
  {"allow": ["protected-path"], "why": "Refs #138"} lets the files of that one checkout be edited.
  Only the main session can write it, and the person at the keyboard is asked first.

Usage
  guard.py --hook                     the hook's JSON on stdin (guard.sh starts it)
  guard.py --session                  at a session's start: say what is wrong with the setup, if anything
  guard.py --command "git stash pop"  judge one command, as a subagent's
  guard.py --write path/to/file       judge one write, as a subagent's

Exit codes: 0 allowed, 2 refused (the reason is on stderr), 1 the guard itself failed.
  --refusal-code N replaces the 2: Python also exits with 2 for a missing script, and guard.sh must
  tell the two apart. Changes nothing. No network. Python 3.8 or later, standard library only.
"""
import argparse
import fnmatch
import json
import os
import posixpath
import re
import sys

HOME = os.path.expanduser("~")

DEFAULT_PROTECTED = [
    "tests/acceptance/**", "scripts/check.sh", ".claude/hooks/**", ".claude/settings*.json",
    ".claude/guard.json", ".github/workflows/**", ".github/CODEOWNERS", "REVIEW.md",
]
DEFAULT_SECRETS = [".env", ".env.*", "**/.env", "**/.env.*", "~/.ssh/**", "~/.aws/**",
                   "~/.config/gh/hosts.yml", "~/.netrc", "~/.git-credentials"]

# No setting lifts these: a merge has its one allowed form, the other two can't be taken back.
NEVER_LIFTED = {"merge", "discard-work", "force-push"}
# What a checkout's own grant file may allow.
GRANTABLE = {"protected-path"}
GRANT = ".claude/guard.local.json"

# PowerShell's built-in aliases that have shadowed helpers in real runs, plus the common rest.
PS_ALIASES = {
    "cli", "clc", "clear", "cls", "cp", "cpi", "del", "dir", "echo", "erase", "gc", "gci", "gl", "gm",
    "gp", "gps", "gsv", "h", "history", "kill", "ls", "md", "mi", "mount", "move", "mv", "ni", "nv",
    "popd", "ps", "pushd", "pwd", "r", "rd", "ren", "ri", "rm", "rmdir", "rni", "rnp", "rp", "rv", "sc",
    "set", "si", "sl", "sleep", "sort", "sp", "spps", "start", "sv", "tee", "type", "where", "write",
}

PS_DELETERS = {"rm", "rmdir", "del", "erase", "rd", "ri", "remove-item"}
DELETERS = PS_DELETERS | {"unlink", "shred"}
SEARCHERS = {"grep", "egrep", "fgrep", "rg", "sed", "awk", "gawk", "select-string", "sls"}
READERS = SEARCHERS | {
    "cat", "type", "get-content", "gc", "head", "tail", "less", "more", "bat", "strings", "xxd", "od",
    "base64", "source", ".", "cp", "copy", "copy-item", "scp", "curl", "nl", "sort", "uniq", "diff"}
SHELLS = {"bash", "sh", "zsh", "dash", "powershell", "pwsh", "cmd"}
# Commands whose arguments are text or patterns, never a server's address.
TEXT_COMMANDS = SEARCHERS | {"git", "gh", "echo", "printf", "write-output", "write-host"}
# PowerShell commands that run a script block on another machine: its files are not this one's.
REMOTE_BLOCKS = {"invoke-hvguest"}
REMOTE_PARAMS = {"-vmname", "-vmid", "-computername", "-session", "-hostname", "-containerid"}
KEYWORDS = {"if", "then", "elif", "else", "while", "until", "do", "!", "time", "try", "finally"}


class Refusal(Exception):
    def __init__(self, rule, why, instead):
        super().__init__(rule)
        self.rule, self.why, self.instead = rule, why, instead

    def text(self):
        return f"guard [{self.rule}]: {self.why} Instead: {self.instead}"


# ---------------------------------------------------------------------------------------------
# Config


def load_config(project_dir):
    cfg = {"workspace": None, "protected": list(DEFAULT_PROTECTED), "secrets": list(DEFAULT_SECRETS),
           "allow": []}
    path = os.environ.get("GUARD_CONFIG") or (
        os.path.join(project_dir, ".claude", "guard.json") if project_dir else None)
    if path and os.path.isfile(path):
        with open(path, encoding="utf-8-sig") as fh:
            data = json.load(fh)
        for key in ("protected", "secrets"):
            if key in data:
                cfg[key] = list(data[key])
        cfg["workspace"] = data.get("workspace") or cfg["workspace"]
        cfg["allow"] = list(data.get("allow", []))
    if os.environ.get("GUARD_WORKSPACE"):
        cfg["workspace"] = os.environ["GUARD_WORKSPACE"]
    if os.environ.get("GUARD_ALLOW"):
        cfg["allow"] += [x.strip() for x in os.environ["GUARD_ALLOW"].split(",") if x.strip()]
    cfg["allow"] = [x for x in cfg["allow"] if x not in NEVER_LIFTED]
    cfg["project"] = project_dir
    return cfg


def read_grant(root):
    """A checkout's own grant: (allowed ids, why), or (empty, None) when it has none that counts."""
    try:
        with open(os.path.join(root, *GRANT.split("/")), encoding="utf-8-sig") as fh:
            data = json.load(fh)
        why = str(data.get("why") or "").strip()
        return (set(data.get("allow", [])) & GRANTABLE, why) if why else (set(), None)
    except (OSError, ValueError, AttributeError, TypeError):
        return set(), None


# ---------------------------------------------------------------------------------------------
# Paths. One place has many spellings on Windows: C:\x, C:/x, Git Bash's /c/x, \\?\C:\x, another
# letter case, a trailing dot or space, an 8.3 short name, a junction. norm() folds what text can
# tell; spellings() adds the resolved path for what only the disk can.

HOME_VARS = re.compile(r"^(\$HOME\b|\$\{HOME\}|\$env:USERPROFILE\b|\$env:HOME\b|\$\{env:USERPROFILE\}|"
                       r"\$USERPROFILE\b|%USERPROFILE%)(?=[\\/]|$)", re.I)


def expand_home(path):
    p = HOME_VARS.sub(lambda _: HOME, path.strip().strip("'\""))
    return HOME + p[1:] if p == "~" or p.startswith(("~/", "~\\")) else p


def norm(path, cwd):
    """An absolute, slash-separated path for comparisons; a Windows one in lower case."""
    p = expand_home(path)
    if not is_absolute(p):
        base = norm(cwd, None) if cwd else os.getcwd()
        p = base + "/" + p
    windows = os.name == "nt" or bool(re.match(r"^([A-Za-z]:|\\\\)", p))
    if windows:
        p = p.replace("\\", "/")
        p = re.sub(r"^//[?.]/(UNC/)?", lambda m: "//" if m.group(1) else "", p, flags=re.I)
    m = re.match(r"^/([A-Za-z])(/.*)?$", p)  # Git Bash's /c/... form
    if m:
        windows, p = True, f"{m.group(1)}:{m.group(2) or '/'}"
    unc = windows and p.startswith("//")
    p = posixpath.normpath(p)
    if windows:
        p = "/".join(s if s in (".", "..") else s.rstrip(". ") for s in p.split("/"))
        p = p + "/" if re.match(r"^[A-Za-z]:$", p) else p
        p = "/" + p if unc and not p.startswith("//") else p
    return p.casefold() if windows or sys.platform == "darwin" else p


def spellings(path_abs):
    """The path as written and as the disk resolves it (short names, junctions, links)."""
    out = [path_abs]
    on_this_disk = (os.name == "nt") == bool(re.match(r"^[a-z]:/", path_abs))
    if on_this_disk and not path_abs.startswith("//"):
        try:
            real = norm(os.path.realpath(path_abs), None)
        except (OSError, ValueError):
            real = path_abs
        if real != path_abs:
            out.append(real)
    return out


def unknown(path):
    """A path the guard can't know before the shell expands it ($var, $(...), %VAR%, `...`)."""
    return bool(re.search(r"[$%`]", HOME_VARS.sub("", path)))


def is_absolute(path):
    p = path.strip().strip("'\"")
    return bool(p.startswith(("/", "~", "\\\\")) or re.match(r"^[A-Za-z]\w*:[\\/]", p) or HOME_VARS.match(p))


def repo_root(path_abs):
    """The nearest folder above a path that holds .git (a checkout or a worktree), or None."""
    d = posixpath.dirname(path_abs)
    while d and d != posixpath.dirname(d):
        if os.path.exists(d + "/.git"):
            return d
        d = posixpath.dirname(d)
    return None


def matches(path_abs, patterns, project):
    """Does an absolute path match a pattern? A relative pattern is read from the root of the
    repository the file is in (any checkout or worktree), or from the project folder."""
    for path in spellings(path_abs):
        roots = [r for r in (repo_root(path), norm(project, None) if project else None) if r]
        for pat in patterns:
            if is_absolute(pat):
                candidates = [norm(pat, project)]
            else:
                candidates = [norm(pat, r) for r in roots]
                if pat.startswith("**/"):
                    candidates.append("*/" + pat[3:])
            for c in candidates:
                if fnmatch.fnmatchcase(path, c) or path == c.rstrip("*").rstrip("/"):
                    return True
                if c.endswith("/**") and (path + "/").startswith(c[:-2]):
                    return True
    return False


def inside(path_abs, root, cwd):
    r = norm(root, cwd).rstrip("/") + "/"
    return (path_abs.rstrip("/") + "/").startswith(r)


# ---------------------------------------------------------------------------------------------
# Reading a command line: one pass over the text gives every simple command, with its words, its
# redirections and what is piped into it. Quoted text, comments, heredocs and here-strings are data.


class Command:
    def __init__(self):
        self.argv, self.writes, self.reads, self.bodies = [], [], [], []
        self.piped = None  # the command whose output this one reads


def closing(text, i, opener, closer):
    """The index after the bracket that closes the one before `i`, skipping quoted text."""
    depth = 1
    while i < len(text):
        ch = text[i]
        if ch in "'\"":
            j = i + 1
            while j < len(text) and text[j] != ch:
                j += 2 if ch == '"' and text[j] in "\\`" else 1
            i = j
        elif ch == opener:
            depth += 1
        elif ch == closer:
            depth -= 1
            if not depth:
                return i + 1
        i += 1
    return len(text)


def parse(text, ps=None):
    """Every simple command in a shell text, those inside $(...) included. `ps` is True for
    PowerShell, False for a POSIX shell, None when it isn't known (read as either)."""
    out, cur, word = [], Command(), None
    want = None  # the next word is a redirection's target: "write", "read" or "skip"
    heredocs, i, n = [], 0, len(text)

    def end_word():
        nonlocal word, want
        if word is None:
            return
        if want == "write":
            cur.writes.append(word)
        elif want == "read":
            cur.reads.append(word)
        elif want is None:
            cur.argv.append(word)
        word, want = None, None

    def end_command(pipe=False):
        nonlocal cur, want
        end_word()
        want = None
        done = cur
        if cur.argv or cur.writes or cur.reads:
            out.append(cur)
        elif pipe and out:
            done = out[-1]  # (...) | cmd and { ... } | cmd
        cur = Command()
        if pipe:
            cur.piped = done

    def sub(inner, body):
        for c in parse(inner, ps):
            out.append(c)
            if body:
                cur.bodies.extend(c.bodies)

    while i < n:
        ch, nxt = text[i], text[i + 1] if i + 1 < n else ""
        if ps is not False and ch == "@" and nxt in ("'", '"') and re.match(r"[ \t]*\r?\n", text[i + 2:]):
            end = text.find("\n" + nxt + "@", i + 2)  # a PowerShell here-string
            end = n if end < 0 else end
            cur.bodies.append(text[i + 2:end])
            word, i = (word or "") + text[i + 2:end].strip("\r\n"), end + 3
        elif ch == "'":
            j = text.find("'", i + 1)
            while ps and 0 <= j < n - 1 and text[j + 1] == "'":
                j = text.find("'", j + 2)
            j = n if j < 0 else j
            word, i = (word or "") + text[i + 1:j], j + 1
        elif ch == '"':
            word, i = word or "", i + 1
            while i < n and text[i] != '"':
                if text[i] == "`" and ps is not True:
                    j = text.find("`", i + 1)
                    j = n if j < 0 else j
                    sub(text[i + 1:j], True)
                    word, i = word + "$()", j + 1
                elif (text[i] == "\\" and ps is not True and text[i + 1:i + 2] in tuple('"\\$`')) or \
                        (text[i] == "`" and ps):
                    word, i = word + text[i + 1:i + 2], i + 2
                elif text.startswith("$(", i):
                    j = closing(text, i + 2, "(", ")")
                    sub(text[i + 2:j - 1], True)
                    word, i = word + "$()", j
                else:
                    word, i = word + text[i], i + 1
            i += 1
        elif text.startswith(("$(", "<(", ">("), i) and not (ps and ch != "$"):
            j = closing(text, i + 2, "(", ")")
            sub(text[i + 2:j - 1], True)
            word, i = (word or "") + "$()", j
        elif text.startswith("${", i):
            j = closing(text, i + 2, "{", "}")
            word, i = (word or "") + text[i:j], j
        elif ch == "`" and ps:
            if nxt not in "\r\n":
                word = (word or "") + nxt
            i += 2
        elif ch == "`":
            j = text.find("`", i + 1)
            j = n if j < 0 else j
            sub(text[i + 1:j], True)
            word, i = (word or "") + "$()", j + 1
        elif ch == "\\" and ps is not True and nxt in ("\n", "\r"):
            i += 3 if text.startswith("\r\n", i + 1) else 2
        elif ch == "\\" and ps is not True and nxt and not (nxt.isalnum() or nxt in "._-\\*"):
            word, i = (word or "") + nxt, i + 2
        elif ch == "\n":
            end_command()
            i += 1
            for end, tabs, owner in heredocs:
                body = []
                while i < n:
                    j = text.find("\n", i)
                    j = n if j < 0 else j
                    line, i = text[i:j].rstrip("\r"), j + 1
                    if (line.lstrip("\t") if tabs else line).strip(" ") == end:
                        break
                    body.append(line)
                owner.bodies.append("\n".join(body))
            heredocs = []
        elif ch in " \t\r":
            end_word()
            i += 1
        elif ch == "#" and word is None:
            i = text.find("\n", i)
            i = n if i < 0 else i
        elif ps and text.startswith("<#", i):
            i = text.find("#>", i)
            i = n if i < 0 else i + 2
        elif text.startswith("<<<", i) and ps is not True:
            end_word()
            want, i = "skip", i + 3
        elif text.startswith("<<", i) and ps is not True:
            m = re.match(r"<<(-?)[ \t]*(['\"]?)([A-Za-z_][\w.-]*)\2", text[i:])
            end_word()
            if m:
                heredocs.append((m.group(3), bool(m.group(1)), cur))
            i += m.end() if m else 2
        elif ch == ">" or (ch == "&" and nxt == ">"):
            if word is not None and re.match(r"^(\d+|\*)$", word):
                word = None  # 2> : a stream's number, not a word
            end_word()
            i += len(re.match(r"&?>[>|]?", text[i:]).group(0))
            m = re.match(r"&(\d+|-)", text[i:])
            if m:
                i += m.end()
            else:
                want = "write"
        elif ch == "<":
            end_word()
            want, i = "read", i + 1
        elif ch in ";&|":
            end_command(pipe=ch == "|" and nxt != "|")
            i += 2 if nxt == ch or (ch == "|" and nxt == "&") else 1
        elif ch in "()":
            end_command(pipe=False)
            i += 1
        elif ch == "{" and (ps or (word is None and (nxt.isspace() or not nxt))):
            words = {a.lower() for a in cur.argv}
            if cur.argv and (cur.argv[0].lower() in REMOTE_BLOCKS or
                             (cur.argv[0].lower() in ("invoke-command", "icm") and words & REMOTE_PARAMS)):
                i = closing(text, i + 1, "{", "}")
            else:
                before = cur.piped
                end_command()
                cur.piped = before
                i += 1
        elif ch == "}" and (ps or word is None):
            end_command()
            i += 1
        else:
            word, i = (word or "") + ch, i + 1
    end_command()
    return out


def base(word):
    """A command's own name: no folder, no .exe, no alias-skipping backslash, lower case."""
    name = re.split(r"[\\/]", word)[-1].lower()
    return name[:-4] if name.endswith(".exe") else name


def unwrap(argv):
    """The command itself, without keywords, assignments and wrappers in front (sudo, timeout 300)."""
    while argv:
        if argv[0].lower() in KEYWORDS and len(argv) > 1:
            argv = argv[1:]
        elif re.match(r"^[A-Za-z_]\w*\+?=", argv[0]):  # VAR=value cmd
            argv = argv[1:]
        elif argv[0].startswith("$") and len(argv) > 1 and argv[1] in ("=", "+="):  # $x = cmd
            argv = argv[2:]
        elif base(argv[0]) in ("sudo", "env", "nohup", "time", "timeout", "nice", "exec", "command",
                               "builtin", "eval") and len(argv) > 1:
            argv = argv[1:]
            while argv and argv[0].startswith("-") and argv[0] not in ("-p",):
                argv = argv[1:]
            if argv and re.match(r"^\d+[smh]?$", argv[0]):  # timeout 300 cmd
                argv = argv[1:]
        else:
            break
    return argv


def simple_commands(text, ps=None, depth=0):
    """Every command in a text, following bash -c, a heredoc given to a shell, powershell -Command,
    eval and Invoke-Expression."""
    for c in parse(text, ps):
        raw, c.argv = c.argv, unwrap(c.argv)
        c.raw_argv = raw
        yield c
        if depth >= 3:
            continue
        name = base(c.argv[0]) if c.argv else ""
        inner, inner_ps = [], ps
        if name in SHELLS:
            inner_ps = {"powershell": True, "pwsh": True, "cmd": None}.get(name, False)
            for j, a in enumerate(c.argv[1:-1], 1):
                al = a.lower()
                if inner_ps is False and re.match(r"^-[a-z]*c$", al):
                    inner.append(c.argv[j + 1])
                    break
                if inner_ps is not False and al in ("-c", "-command", "/c", "//c", "/k", "//k"):
                    inner.append(" ".join(c.argv[j + 1:]))
                    break
            else:
                inner += c.bodies  # bash <<'EOF' ... EOF
        elif name in ("invoke-expression", "iex"):
            inner.append(" ".join(c.argv[1:]))
        elif raw and base(raw[0]) == "eval":
            inner.append(" ".join(raw[1:]))
        for t in inner:
            yield from simple_commands(t, inner_ps, depth + 1)


# PowerShell parameters that take no value; every other -Parameter takes the next word.
PS_SWITCHES = {"-recurse", "-force", "-whatif", "-confirm", "-confirm:$false", "-passthru",
               "-verbose", "-append", "-nonewline", "-noclobber", "-raw", "-container",
               "-r", "-rf", "-fr", "-f", "-q", "-s", "-v"}
PS_PATH_PARAMS = {"-path", "-literalpath", "-lp", "-filepath", "-destination", "-outfile"}


def file_args(c, ps):
    """A command's file arguments as (parameter or None, path): options, their values, cmd's
    switches and PowerShell's non-file drives are left out."""
    name, args, out, j = base(c.argv[0]), c.argv[1:], [], 0
    powershell = ps is True or "-" in name or (ps is None and name in PS_DELETERS)
    while j < len(args):
        a, al = args[j], args[j].lower().rstrip(",")
        names = [a]
        if powershell:
            while a.endswith(",") and j + 1 < len(args):  # -Path a, b
                j += 1
                a = args[j]
                names.append(a)
            names = [x for part in names for x in part.split(",") if x]
        if re.match(r"^(env|variable|function|alias):", al) or al in ("{", "}", ""):
            pass
        elif powershell and al in PS_PATH_PARAMS and j + 1 < len(args):
            j += 1
            value = [args[j]]
            while value[-1].endswith(",") and j + 1 < len(args):
                j += 1
                value.append(args[j])
            out += [(al, x) for part in value for x in part.split(",") if x]
        elif a.startswith("-") and len(a) > 1:
            if powershell and al not in PS_SWITCHES and ":" not in al and j + 1 < len(args) \
                    and not args[j + 1].startswith("-"):
                j += 1  # -ErrorAction SilentlyContinue: the value is not a file
        elif re.match(r"^//?[a-z]$", al) and name in ("del", "erase", "rd", "rmdir"):
            pass  # cmd's /s /q switches
        else:
            out += [(None, x) for x in names]
        j += 1
    return out


# ---------------------------------------------------------------------------------------------
# The rules

CLOSING = re.compile(r"\b(fix(es|ed)?|close[sd]?|resolve[sd]?):?\s+"
                     r"([\w.-]+/[\w.-]+)?(#\d+|https?://github\.com/\S+/(issues|pull)/\d+)", re.I)
FULL_SHA = re.compile(r"^[0-9a-f]{40}$", re.I)


def refuse_merge(args, main):
    """The one merge that is allowed: the main session's, pinned to a full commit SHA."""
    if not main:
        raise Refusal("merge", "merging is the coordinator's act, and this call comes from a subagent "
                      "(or its caller isn't known).",
                      "report the pull request and its full head SHA to the session that started you.")
    form = "gh pr merge <number> --merge --match-head-commit <the 40-character SHA that was reviewed>"
    plain = {"--merge", "-m", "--squash", "-s", "--rebase", "-r", "--delete-branch", "-d"}
    valued = {"--match-head-commit", "--subject", "-t", "--body", "-b", "--body-file", "-F",
              "--repo", "-R", "--author-email", "-A"}
    pinned, target, j = None, None, 0
    while j < len(args):
        flag, eq, value = args[j].partition("=")
        if flag in valued:
            if not eq:
                j += 1
                value = args[j] if j < len(args) else ""
            pinned = value if flag == "--match-head-commit" else pinned
        elif not args[j].startswith("-") and target is None:
            target = args[j]
        elif args[j] not in plain:
            raise Refusal("merge", f"'{args[j]}' is not part of a pinned merge (--auto merges later, "
                          "--admin skips the required checks).", form + ".")
        j += 1
    if not (target and re.match(r"^#?\d+$|^https://github\.com/[\w./-]+/pull/\d+$", target)
            and pinned and FULL_SHA.match(pinned)):
        raise Refusal("merge", "a merge names its pull request and the full SHA of the commit that was "
                      "reviewed, both written out, so nothing pushed since gets in.", form + ".")


def is_env_listing(name, args):
    if name in ("env", "printenv", "set") and not args:
        return True
    if name == "export":
        return not args or args == ["-p"]
    if name in ("declare", "typeset"):
        return any(a in ("-x", "-p", "-px", "-xp") for a in args) and all(a.startswith("-") for a in args)
    if name in ("get-childitem", "gci", "dir", "ls", "get-item", "gi"):
        return any(re.match(r"^env:[\\/]?\*?$", a, re.I) for a in args)
    return False


def lists_process_args(name, low, whole, ps):
    if name in ("get-ciminstance", "gcim", "get-wmiobject", "gwmi") and "win32_process" in " ".join(low):
        return "commandline" in whole
    if name in ("get-process", "gps"):
        return "commandline" in whole
    if name == "wmic":
        return "process" in low and "commandline" in " ".join(low)
    if name == "ps" and not ps:
        columns = any(re.match(r"^-[a-z]*o", a) for a in low) and \
            re.search(r"(^|[\s,=])-?o?(args|command|cmd)([\s,=]|$)", " ".join(low))
        return bool(columns) or any(re.match(r"^(-?a?ux[a-z]*|-?axu[a-z]*|-[a-z]*f[a-z]*)$", a) for a in low)
    return False


def check_command(text, cfg, cwd=None, ps=None):
    """Raise Refusal for the first broken rule in a shell command line."""
    allow = set(cfg["allow"])

    def refuse(rule, why, instead):
        if rule not in allow:
            raise Refusal(rule, why, instead)

    commands = list(simple_commands(text, ps))
    whole = " ".join(a for c in commands for a in c.argv).lower()
    bodies = "\n".join(b for c in commands for b in c.bodies)
    helpers = {c.raw_argv[0][1:].lower() for c in commands
               if len(c.raw_argv) > 2 and c.raw_argv[0].startswith("$") and c.raw_argv[1] == "="
               and any(re.search(r"\.(exe|cmd|bat|ps1)$", a, re.I) for a in c.raw_argv[2:])} & PS_ALIASES

    for c in commands:
        for r in c.reads:
            if not unknown(r) and matches(norm(r, cwd), cfg["secrets"], cfg["project"]):
                refuse("secret-read", "that file holds secrets.", "use the helper or variable your brief names.")
        for d in c.writes:
            check_dest(d, cfg, cwd, allow)
        argv = c.argv
        if not argv:
            continue
        name, args = base(argv[0]), argv[1:]
        low = [a.lower() for a in args]
        joined = " ".join(low)

        if ps is not False:
            if name == "function" and args:
                fn = args[0].lower().split(":")[-1]
                if fn in PS_ALIASES:
                    refuse("alias-name", f"'{fn}' is a built-in PowerShell alias, which runs instead "
                           "of your function.", "use a Verb-Noun name (Invoke-Cli, Remove-RunFolder).")
            if argv[0].lower() in helpers:
                refuse("alias-name", f"'{argv[0]}' is called by name, and in PowerShell that runs the "
                       f"built-in alias, not your ${argv[0]}.",
                       f"call it as & ${argv[0]}, or use a Verb-Noun name.")

        if name in ("cd", "set-location", "sl", "pushd", "push-location", "chdir"):
            where = [p for _, p in file_args(c, ps)]
            if where and not unknown(where[0]):
                cwd = norm(where[0], cwd)

        if name == "git":
            check_git(args, bodies, cfg, cwd, allow, refuse)

        if name == "gh":
            words, j = [], 0
            while j < len(args):  # -R owner/repo can stand anywhere
                if args[j] in ("-R", "--repo"):
                    j += 1
                elif not args[j].startswith("--repo="):
                    words.append(low[j])
                j += 1
            if words[:2] == ["pr", "merge"] and "merge" not in allow:
                rest = list(args)
                rest.pop(low.index("merge"))
                rest.pop(low.index("pr"))
                refuse_merge(rest, cfg.get("main", False))
            if words[:1] == ["api"] and re.search(
                    r"/merges?(\s|$|\?)|mergepullrequest|enablepullrequestautomerge", joined + "\n" + bodies.lower()):
                refuse("merge", "a merge through the API skips the pinned commit.",
                       "report the pull request and its full head SHA to the coordinator.")
            if words[:2] in (["pr", "create"], ["pr", "edit"]):
                body = [args[j + 1] for j, a in enumerate(low[:-1])
                        if a in ("--body", "-b", "--title", "-t")]
                body += [a.split("=", 1)[1] for a in args if a.startswith(("--body=", "--title="))]
                if body and CLOSING.search("\n".join(body) + "\n" + bodies):
                    refuse("closing-word", "a closing word closes the issue on merge, which is the "
                           "maintainer's act.", "write 'Refs #N'.")

        if is_env_listing(name, args):
            refuse("env-dump", "it prints every variable, secrets included.",
                   "read the one variable you need, without printing a secret.")
        if re.search(r"^\[(system\.)?environment\]::getenvironmentvariables$", argv[0], re.I):
            refuse("env-dump", "it prints every variable, secrets included.", "read the one you need.")

        if lists_process_args(name, low, whole, ps):
            refuse("process-args", "process command lines can hold secrets passed as arguments.",
                   "list by id and name only (ps -eo pid,comm; Get-Process).")

        stop = name in ("stop-process", "spps") or (name == "kill" and ps)
        by_pipe = stop and c.piped is not None and c.piped.argv and \
            base(c.piped.argv[0]) in ("get-process", "gps", "ps") and \
            "-id" not in [a.lower() for a in c.piped.argv]
        if (name in ("pkill", "killall") and "-p" not in low) or \
                (name == "taskkill" and any(a.lstrip("/-") == "im" for a in low)) or \
                (stop and any(re.match(r"^-(n|na|nam|name|processname)$", a) for a in low)) or by_pipe:
            refuse("kill-by-name", "a name or pattern can match processes you did not start, "
                   "your own shell included.", "stop the process id you started.")

        if name not in TEXT_COMMANDS and (
                re.search(r"(--host[= ]|--bind[= ]|--listen[= ]|-b |-h )(0\.0\.0\.0|::|\[::\])(\s|:|$)",
                          joined + " ") or re.search(r"(^|\s)(0\.0\.0\.0|\[::\]):\d+(\s|$)", joined + " ")):
            refuse("public-bind", "a server on every interface is reachable from the network "
                   "and can raise firewall prompts.", "listen on 127.0.0.1.")

        if name == "find" and ("-delete" in low or
                               ("-exec" in low or "-execdir" in low) and any(base(a) in DELETERS for a in low)):
            refuse("wildcard-delete", "find deletes whatever matches, including files you did not create.",
                   "list first, then delete each by absolute path.")
        if name == "xargs" and any(base(a) in DELETERS for a in low):
            refuse("wildcard-delete", "deleting a computed list can hit files you did not create.",
                   "list first, then delete each by absolute path.")

        if name in DELETERS:
            check_delete(c, cfg, cwd, allow, refuse, ps)

        if name in READERS or name in DELETERS:
            files = [a for a in args if not a.startswith("-")]
            if name in ("select-string", "sls"):
                files = [p for param, p in file_args(c, True) if param] + \
                    [p for param, p in file_args(c, True) if not param][1:]
            elif name in SEARCHERS and not any(re.match(r"^(-[a-z]*[ef]|--regexp|--file)$", a)
                                               for a in low):
                files = files[1:]  # the pattern, not a file
            for a in files:
                if not unknown(a) and matches(norm(a, cwd), cfg["secrets"], cfg["project"]):
                    refuse("secret-read", "that file holds secrets, and its content would land in "
                           "the transcript.", "use the helper or variable your brief names.")

        for d in destinations(c, name, args, low, ps):
            check_dest(d, cfg, cwd, allow)


def check_git(args, bodies, cfg, cwd, allow, refuse):
    k = 0  # git's own options, before the subcommand
    while k < len(args) and args[k].startswith("-"):
        k += 2 if args[k] in ("-C", "-c", "--git-dir", "--work-tree", "--namespace") else 1
    options, sub = " ".join(args[:k]).lower(), args[k].lower() if k < len(args) else ""
    rest = args[k + 1:]
    low = [a.lower() for a in rest]
    flags = rest[:rest.index("--")] if "--" in rest else rest

    if "--no-verify" in low or "commit.gpgsign=false" in options or "core.hookspath=" in options or \
            "--no-gpg-sign" in low or (sub == "commit" and any(re.match(r"^-[aeiopqsvz]*n", a) for a in flags)):
        refuse("skip-hooks", "it skips the project's own checks.", "fix what the hook reports.")
    if sub == "stash" and (not rest or low[0] not in ("list", "show")):
        refuse("stash", "the stash list is shared by every checkout of the repository, and a "
               "pop can apply someone else's changes.", "commit to a scratch branch.")
    if sub == "reset" and "--hard" in low:
        refuse("discard-work", "a hard reset throws away uncommitted work for good.",
               "commit or copy the work aside first, or ask the owner.")
    if sub == "clean" and any(re.match(r"^-[a-z]*f|^--force$", a) for a in low) and \
            not any(re.match(r"^-[a-z]*n|^--dry-run$", a) for a in low):
        refuse("discard-work", "git clean -f deletes untracked files for good.",
               "delete only what you created, by absolute path.")
    if (sub == "checkout" and ("--" in rest or "." in rest or "-f" in flags or "--force" in flags)) or \
            (sub == "switch" and any(a in ("-f", "--force", "--discard-changes") for a in flags)):
        refuse("discard-work", "checking out over files throws away their uncommitted changes.",
               "commit or copy the work aside first.")
    if sub == "restore" and (not ({"--staged", "-S"} & set(rest)) or {"--worktree", "-W"} & set(rest)):
        refuse("discard-work", "git restore throws away uncommitted changes.",
               "commit or copy the work aside first.")
    if sub == "push" and any(re.match(r"^-[a-z]*f[a-z]*$|^--force(-with-lease|-if-includes)?(=|$)|^\+", a)
                             for a in rest):
        refuse("force-push", "a force push rewrites history others may have built on.",
               "push a new commit, or ask the owner.")
    if sub == "commit" and CLOSING.search(" ".join(rest) + "\n" + bodies):
        refuse("closing-word", "a closing word closes the issue on merge, which is the "
               "maintainer's act.", "write 'Refs #N'.")
    if sub in ("rm", "mv"):
        where = cwd
        if "-C" in args[:k]:
            where = norm(args[args.index("-C") + 1], cwd)
        for a in rest:
            if not a.startswith("-"):
                check_dest(a, cfg, where, allow)


def check_delete(c, cfg, cwd, allow, refuse, ps):
    targets = file_args(c, ps)
    if any(t.lower().startswith(("$_", "$psitem")) for _, t in targets) or \
            (not targets and c.piped is not None and base(c.argv[0]) in PS_DELETERS):
        refuse("wildcard-delete", "deleting a computed list can hit files you did not create.",
               "list first, then delete each by absolute path.")
    for param, t in targets:
        literal = param in ("-literalpath", "-lp")
        if re.search(r"[*?]" if unknown(t) else r"[*?\[]", re.sub(r"\$\{[^}]*\}", "", t)) and not literal:
            refuse("wildcard-delete", "a wildcard can match files you did not create.",
                   "delete each path you created, by absolute path.")
        if unknown(t):
            continue
        if not is_absolute(t):
            refuse("relative-delete", "a relative path resolves against whatever folder the "
                   "shell is in, which has been the owner's checkout.",
                   "give the absolute path of what you created.")
        path = norm(t, cwd)
        keep = [norm(HOME, None)] + ([norm(cfg["project"], None)] if cfg["project"] else [])
        if re.match(r"^([a-z]:)?/$", path) or any((k + "/").startswith(path.rstrip("/") + "/") for k in keep):
            refuse("root-delete", "it deletes a whole drive, the home folder or the project's own folder.",
                   "delete only what you created.")
        if cfg["workspace"] and not inside(path, cfg["workspace"], cwd):
            refuse("outside-workspace", "it deletes outside your workspace.",
                   "delete only what you created inside your workspace.")
        if not is_grant(path):  # ending a grant is always fine
            check_protected(path, cfg, allow)


def destinations(c, name, args, low, ps):
    """The files a command writes: its own arguments, redirections apart."""
    plain = [a for a in args if not a.startswith("-")]
    if name == "tee":
        return plain
    if name == "sed" and any(re.match(r"^-[a-z]*i|^--in-place", a) for a in low):
        return plain if "-e" in low or "--expression" in low else plain[1:]
    files = file_args(c, ps)
    named = [p for param, p in files if param]
    free = [p for param, p in files if not param]
    if name in ("cp", "mv", "copy", "move", "copy-item", "move-item", "cpi", "mi", "install", "ln"):
        dest = [p for param, p in files if param == "-destination"] or free[-1:] if len(files) > 1 else []
        moved = [p for _, p in files] if name in ("mv", "move", "move-item", "mi") else []
        return dest + moved
    if name in ("set-content", "add-content", "out-file", "new-item", "clear-content", "tee-object",
                "rename-item", "ni", "ac", "clc", "ren", "rni"):
        return named or free[:1]
    if name in ("invoke-webrequest", "iwr"):
        return [p for param, p in files if param == "-outfile"]
    return []


def check_dest(d, cfg, cwd, allow):
    if unknown(d) or d.lower() in ("/dev/null", "nul", "$null", ""):
        return
    check_write(norm(d, cwd), cfg, cwd, allow)


def is_grant(path_abs):
    return any(p.endswith("/" + GRANT) for p in spellings(path_abs))


def check_protected(path_abs, cfg, allow):
    if "protected-path" in allow:
        return
    if is_grant(path_abs):
        if not cfg.get("main"):
            raise Refusal("protected-path", "a grant is written by the main session, not by the agent it is for.",
                          "ask the session that started you.")
        cfg.setdefault("ask", []).append(
            "This file lets agents edit the files that decide what passes (CI, hooks, settings, the "
            "review list, the verify skill) in this one checkout. Delete it when the work is done.")
        return
    if not matches(path_abs, cfg["protected"], cfg["project"]):
        return
    root = repo_root(path_abs)
    granted, why = read_grant(root) if root else (set(), None)
    if "protected-path" in granted:
        cfg.setdefault("notes", []).append(
            f"guard: a protected file is being changed, {posixpath.relpath(path_abs, root)} "
            f"(granted in this checkout: {why[:200]})")
        return
    raise Refusal("protected-path", "this file decides what passes (CI, hooks, settings, the review list, "
                  "the verify skill).", "make the check pass by fixing the work. If your issue is about "
                  "this file, stop and ask for a grant (.claude/hooks/README.md).")


def check_write(path_abs, cfg, cwd, allow=None):
    allow = set(cfg["allow"]) if allow is None else allow
    check_protected(path_abs, cfg, allow)
    if cfg["workspace"] and not inside(path_abs, cfg["workspace"], cwd) and "outside-workspace" not in allow:
        raise Refusal("outside-workspace", f"{path_abs} is outside your workspace "
                      f"({norm(cfg['workspace'], cwd)}).", "write only inside your workspace, by absolute path.")


def check_read(path_abs, cfg):
    if matches(path_abs, cfg["secrets"], cfg["project"]) and "secret-read" not in cfg["allow"]:
        raise Refusal("secret-read", "that file holds secrets, and its content would land in the transcript.",
                      "use the helper or variable your brief names.")


def check_tool_call(call, cfg):
    tool = call.get("tool_name", "")
    data = call.get("tool_input", {}) or {}
    cwd = call.get("cwd") or cfg.get("project") or os.getcwd()
    # Only a session's own call without agent_id is the main session's. An agent_id that is there
    # but empty, or a call that names no session, counts as a subagent's.
    cfg["main"] = bool(call.get("session_id")) and "agent_id" not in call
    if tool in ("Bash", "PowerShell", "Monitor"):
        check_command(data.get("command") or "", cfg, cwd, tool == "PowerShell")
    elif tool in ("Edit", "Write", "MultiEdit", "NotebookEdit"):
        path = data.get("file_path") or data.get("notebook_path") or ""
        if path:
            check_write(norm(path, cwd), cfg, cwd)
    elif tool in ("Read", "Grep"):
        path = data.get("file_path") or data.get("path") or ""
        if path:
            check_read(norm(path, cwd), cfg)
    elif re.match(r"^mcp__.*(merge_pull_request|auto_?merge)", tool, re.I):
        raise Refusal("merge", "a merge through a tool server skips the pinned commit.",
                      "report the pull request and its full head SHA to the coordinator.")


def hook_answer(cfg):
    """What the hook prints for a call it lets through: a question, a note, or nothing."""
    out = {}
    if cfg.get("notes"):
        out["systemMessage"] = "\n".join(dict.fromkeys(cfg["notes"]))
    if cfg.get("ask"):
        out["hookSpecificOutput"] = {"hookEventName": "PreToolUse", "permissionDecision": "ask",
                                     "permissionDecisionReason": cfg["ask"][0]}
    return json.dumps(out) if out else ""


def main(argv=None):
    ap = argparse.ArgumentParser(description="Refuse agent actions that must never happen.")
    g = ap.add_mutually_exclusive_group(required=True)
    g.add_argument("--hook", action="store_true", help="read a Claude Code hook JSON on stdin")
    g.add_argument("--session", action="store_true", help="check the setup at a session's start")
    g.add_argument("--command", help="judge one shell command line")
    g.add_argument("--write", help="judge a write to this path")
    ap.add_argument("--powershell", action="store_true", help="--command is PowerShell")
    ap.add_argument("--cwd", help="the folder the command runs in")
    ap.add_argument("--refusal-code", type=int, default=2, help="the exit code of a refusal (default 2)")
    a = ap.parse_args(argv)
    project = os.environ.get("CLAUDE_PROJECT_DIR") or a.cwd or os.getcwd()
    try:
        cfg = load_config(project)
        if a.session:
            granted, why = read_grant(project)
            if granted:
                print(json.dumps({"systemMessage": "guard: this checkout lets agents edit its protected "
                                  f"files ({why[:200]}). Delete {GRANT} when that work is done."}))
        elif a.hook:
            call = json.loads(sys.stdin.buffer.read().decode("utf-8") if hasattr(sys.stdin, "buffer")
                              else sys.stdin.read())
            check_tool_call(call, cfg)
            answer = hook_answer(cfg)
            if answer:
                print(answer)
        elif a.command is not None:
            check_command(a.command, cfg, a.cwd or os.getcwd(), True if a.powershell else None)
        else:
            check_write(norm(a.write, a.cwd or os.getcwd()), cfg, a.cwd or os.getcwd())
    except Refusal as r:
        print(r.text(), file=sys.stderr)
        return a.refusal_code
    except Exception as e:  # noqa: BLE001 - whatever it is, say so; a guard that dies quietly guards nothing
        print(f"guard: could not judge this call ({type(e).__name__}: {e}); the guard did not block it.",
              file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
