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
  [discard-work]    git reset --hard or --merge, clean -f, checkout -- / checkout ., checkout -f, switch -f,
                    restore without --staged: they throw away uncommitted work.
  [force-push]      git push --force / -f / --force-with-lease / +ref.
                    git push --mirror counts.
  [skip-hooks]      --no-verify, git commit -n, commit.gpgsign=false, core.hooksPath=...
  [merge]           gh pr merge, gh api .../merge, a merge through GraphQL or a tool server. The main
                    session (not a subagent) may run
                    `gh pr merge <number> --merge --match-head-commit <full SHA>` in this repository.
  [closing-word]    "Fixes / Closes / Resolves #N" in a commit or a pull request: write "Refs #N".
  [env-dump]        env, printenv, set, export -p, Get-ChildItem env: ...
  [process-args]    process listings with command lines.
  [secret-read]     reading a configured secret path.
  [wildcard-delete] a delete with a wildcard, or of a computed list (find -delete, xargs, a pipe).
  [relative-delete] a delete by a relative path.
  [root-delete]     a delete of a whole drive, the home folder, the project's folder or one above, or
                    a checkout's .git.
  [outside-workspace] a write or delete outside the configured workspace (none is set here).
  [protected-path]  a change to a file that decides what passes, or a delete or move of its folder.
  [kill-by-name]    pkill, killall, taskkill /IM, Stop-Process -Name, Get-Process x | Stop-Process.
  [alias-name]      a PowerShell helper named after a built-in alias.
  [public-bind]     a server started on every interface.
  [too-long]        a command that can't be judged in time.

  It knows the ordinary spellings of these acts, not every one: a script, curl to the API or an
  unusual command that writes gets past it. CI, the branch rules and the review are for those.

Who is asking
  Claude Code gives a hook `agent_id` when the call comes from a subagent
  (https://code.claude.com/docs/en/hooks#common-input-fields), since Claude Code 2.1.69; an older one
  makes every call look like the main session's. A call without the field is the main session's, one
  with an empty field is not. [merge], [discard-work] and [force-push] can't be lifted by any setting below.

Config: <project>/.claude/guard.json (or $GUARD_CONFIG)
  {"repository": "owner/repo", "workspace": null, "protected": [...], "secrets": [...], "allow": []}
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
  --refusal-code and --failure-code replace the 2 and the 1: Python has its own meanings for both,
  and guard.sh must tell them apart. Changes nothing. No network. Python 3.8 or later, standard library only.
"""
import argparse
import base64
import contextlib
import faulthandler
import fnmatch
import functools
import json
import os
import posixpath
import re
import sys
import threading
import time

HOME = os.path.expanduser("~")
WINDOWS = os.name == "nt"  # the tests judge as the other system by changing this
# Seconds one command may take to judge. Past the hook's own time limit (settings.json, 15 s) Claude
# Code lets the call go ahead, so the guard refuses before that.
BUDGET = 8
HARD_STOP = 12  # seconds until the guard ends itself: a system call may hang where no clock is looked at

# How much one command may ask of the guard: far above what work needs (README.md, "Its limits"), and
# low enough that no command takes the machine's memory, however it is nested.
LENGTH = 500_000  # characters
NESTING = 40  # commands inside commands: $( ... $( ... ) ... )
STARTED = 5  # shells that start shells: bash -c "bash -c ..."
STEPS = 1_000_000  # turns of the guard's own loops
COMMANDS = 100_000  # counted again at each level they stand in, as the next two are
TEXTS = 100_000  # here-documents and here-strings
READ = 20_000_000  # characters of nested commands and of those texts

DEFAULT_PROTECTED = [
    "tests/acceptance/**", "scripts/check.sh", ".claude/hooks/**", ".claude/settings*.json",
    ".claude/guard.json", ".github/workflows/**", ".github/CODEOWNERS", "REVIEW.md",
]
DEFAULT_SECRETS = [".env", ".env.*", "**/.env", "**/.env.*", "~/.ssh/**", "~/.aws/**",
                   "~/.config/gh/hosts.yml", "~/.netrc", "~/.git-credentials",
                   "!**/.env.example", "!**/.env.sample", "!**/.env.template"]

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
# Their options whose next word is a pattern or a number, never a file they read.
SEARCH_VALUED = re.compile(r"^(-[a-zA-Z]*e|-[ABCgm]|--(regexp|exclude|exclude-dir|include|glob|iglob))$")
READERS = SEARCHERS | {
    "cat", "type", "get-content", "gc", "head", "tail", "less", "more", "bat", "strings", "xxd", "od",
    "base64", "source", ".", "cp", "copy", "copy-item", "scp", "curl", "nl", "sort", "uniq", "diff"}
SHELLS = {"bash", "sh", "zsh", "dash", "powershell", "pwsh", "cmd"}
# Commands whose arguments are text or patterns, never a server's address.
TEXT_COMMANDS = SEARCHERS | {"git", "gh", "echo", "printf", "write-output", "write-host"}
# Invoke-Command with one of these runs its script block on another machine: its files are not this one's.
REMOTE_PARAMS = {"-vmname", "-vmid", "-computername", "-session", "-hostname", "-containerid"}
REMOTE_KEY = re.compile(r"(?:^|[;\s])['\"]?(?:%s)['\"]?\s*=" % "|".join(p[1:] for p in sorted(REMOTE_PARAMS)), re.I)
# The machine or the block is in a variable: a refusal then says which form can be judged.
MAYBE_REMOTE = re.compile(r"\b(invoke-command|icm)\b[^\n;|]{0,300}?\s[@$]\w", re.I)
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
           "allow": [], "repository": None}
    path = os.environ.get("GUARD_CONFIG") or (
        os.path.join(project_dir, ".claude", "guard.json") if project_dir else None)
    if path and os.path.isfile(path):
        with open(path, encoding="utf-8-sig") as fh:
            data = json.load(fh)
        for key in ("protected", "secrets"):
            if key in data:
                cfg[key] = list(data[key])
        cfg["workspace"] = data.get("workspace") or cfg["workspace"]
        cfg["repository"] = data.get("repository")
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
    """An absolute, slash-separated path for comparisons; a Windows one in lower case. A backslash
    is a separator on every system: PowerShell reads it so on Linux and macOS too."""
    p = expand_home(path)
    if not is_absolute(p):
        base = norm(cwd, None) if cwd else os.getcwd()
        p = base + "/" + p
    Clock.check()
    windows = WINDOWS or bool(re.match(r"^([A-Za-z]:|\\\\|//[?.]/)", p))
    p = re.sub(r"^//[?.]/(UNC/)?", lambda m: "//" if m.group(1) else "", p.replace("\\", "/"), flags=re.I)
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


def on_this_disk(path_abs):
    return WINDOWS == (os.name == "nt") and WINDOWS == bool(re.match(r"^[a-z]:/", path_abs)) \
        and not path_abs.startswith("//")


@functools.lru_cache(maxsize=None)
def resolved(path_abs):
    return norm(os.path.realpath(path_abs), None)


def spellings(path_abs):
    """The path as written and as the disk resolves it (short names, junctions, links)."""
    if not on_this_disk(path_abs):
        return [path_abs]
    folder, name = posixpath.split(path_abs)
    try:
        real = resolved(path_abs) if os.path.lexists(path_abs) else posixpath.join(resolved(folder), name)
    except (OSError, ValueError):
        return [path_abs]
    return [path_abs] if real == path_abs else [path_abs, real]


def unknown(path):
    """A path the guard can't know before the shell expands it ($var, $(...), %VAR%, `...`)."""
    return bool(re.search(r"[$%`]", HOME_VARS.sub("", path)))


def is_absolute(path):
    p = path.strip().strip("'\"")
    return bool(p.startswith(("/", "~", "\\")) or re.match(r"^[A-Za-z]\w*:[\\/]", p) or HOME_VARS.match(p))


@functools.lru_cache(maxsize=None)
def checkout_above(folder):
    while folder and folder != posixpath.dirname(folder):
        if os.path.exists(folder + "/.git"):
            return folder
        folder = posixpath.dirname(folder)
    return None


def repo_root(path_abs):
    """The nearest folder above a path that holds .git (a checkout or a worktree), or None."""
    return checkout_above(posixpath.dirname(path_abs))


def roots_of(path_abs, project):
    """Where relative patterns start for a path: its own checkout's root, and the project folder."""
    return tuple(dict.fromkeys(r for r in (repo_root(path_abs), norm(project, None) if project else None) if r))


@functools.lru_cache(maxsize=None)
def candidates(patterns, roots, project):
    """The patterns as absolute ones: (pattern, the path without its closing wildcards)."""
    out = []
    for pat in patterns:
        if is_absolute(pat):
            full = [norm(pat, project)]
        else:
            full = [norm(pat, r) for r in roots] + (["*/" + pat[3:]] if pat.startswith("**/") else [])
        out += [(c, c.rstrip("*").rstrip("/")) for c in full]
    return out


def matches(path_abs, patterns, project):
    """Does an absolute path match a pattern? A relative pattern is read from the root of the
    repository the file is in (any checkout or worktree), or from the project folder. A pattern
    that starts with "!" is an exception to the others."""
    wanted = tuple(p for p in patterns if not p.startswith("!"))
    spared = tuple(p[1:] for p in patterns if p.startswith("!"))

    def hit(path, pats):
        for c, plain in candidates(pats, roots_of(path, project), project):
            if path == plain or fnmatch.fnmatchcase(path, c) or \
                    (c.endswith("/**") and path.startswith(c[:-2])):
                return True
        return False

    return any(hit(p, wanted) and not (spared and hit(p, spared)) for p in spellings(path_abs))


def holds_protected(path_abs, cfg):
    """Is this a folder inside a checkout with protected files somewhere below it (.github)?"""
    for path in spellings(path_abs):
        roots = roots_of(path, cfg["project"])
        if any(path.startswith(r.rstrip("/") + "/") for r in roots):
            for c, _ in candidates(tuple(cfg["protected"]), roots, cfg["project"]):
                if c.startswith(path + "/"):
                    return True
    return False


def is_git_folder(path_abs, project):
    return any(p == r + "/.git" for p in spellings(path_abs) for r in roots_of(p, project))


def git_folder(folder):
    """The folder with a checkout's own git state (a worktree's .git is a file that names it), or None."""
    root = checkout_above(norm(folder, None)) if folder else None
    if not root or not on_this_disk(root):
        return None
    git = root + "/.git"
    try:
        if os.path.isfile(git):
            with open(git, encoding="utf-8") as fh:
                git = norm(fh.read().split(":", 1)[1], root)
    except (OSError, IndexError, UnicodeError):
        return None
    return git


def merging(folder):
    """Is a merge, rebase, cherry-pick or revert under way in this checkout?"""
    git = git_folder(folder)
    return bool(git) and any(os.path.exists(f"{git}/{state}") for state in (
        "MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply"))


def github_repos(folder):
    """The GitHub repositories a checkout's remotes name, in lower case; empty when it isn't known."""
    git = git_folder(folder)
    if not git:
        return set()
    try:
        if os.path.isfile(git + "/commondir"):  # a worktree's names the main checkout's
            with open(git + "/commondir", encoding="utf-8") as fh:
                git = norm(fh.read(), git)
        with open(git + "/config", encoding="utf-8") as fh:
            urls = re.findall(r"(?m)^\s*url\s*=\s*(\S+)", fh.read())
    except (OSError, IndexError, UnicodeError):
        return set()
    return {repo_name(u) for u in urls}


def repo_name(text):
    """owner/repo in lower case, from that form, a host in front or a web, git or ssh address."""
    t = re.sub(r"^(\w+://)?([^@/]+@)?(www\.)?github\.com[/:]", "", text.strip(), flags=re.I)
    return re.sub(r"(\.git)?/*$", "", t).lower()


def inside(path_abs, root, cwd):
    r = norm(root, cwd).rstrip("/") + "/"
    return (path_abs.rstrip("/") + "/").startswith(r)


# ---------------------------------------------------------------------------------------------
# Reading a command line: one pass over the text gives every simple command, with its words, its
# redirections and what is piped into it. Quoted text, comments, heredocs and here-strings are data.


class Command:
    def __init__(self, argv=None):
        self.argv, self.writes, self.reads, self.bodies = argv or [], [], [], []
        self.raw_argv = self.argv  # before wrappers and assignments are taken off
        self.piped = None  # the command whose output this one reads
        self.computed = False  # xargs or find -exec: its files are a computed list
        self.level = Clock.depth  # how many commands it stands in
        self.held = set()

    def hold(self, body):
        """Adds a text it is given, or that a command inside it is given, once: those commands hold
        the texts of all the commands inside them, so adding each again would double them per level."""
        Clock.step()
        if body not in self.held:
            Clock.add_text(body)
            self.held.add(body)
            self.bodies.append(body)


class Clock:
    """What judging one command has cost so far. Past a limit the command is refused."""
    end = None
    steps = commands = texts = read = depth = 0

    @classmethod
    def start(cls, end):
        cls.end = end
        cls.steps = cls.commands = cls.texts = cls.read = cls.depth = 0

    @classmethod
    def check(cls):
        if cls.end is not None and time.monotonic() > cls.end:
            raise Refusal("too-long", "this command is too long or too nested to judge in time.",
                          "write the data or the script to a file, or split the command.")

    @classmethod
    def step(cls):
        """One turn of a loop. Every loop over a command's text or its commands counts its turns."""
        cls.steps += 1
        if not cls.steps % 256:
            cls.check()
            cls.limit(cls.steps, STEPS, "it takes too many steps to read", "split the command, or write a script file.")

    @classmethod
    def limit(cls, value, most, what, instead):
        if cls.end is not None and value > most:
            raise Refusal("too-long", f"{what} (the guard's limit is {most:,}).", instead)

    @classmethod
    def enter(cls, text):
        """A text, or one inside it, is about to be read."""
        cls.check()
        cls.depth += 1
        cls.limit(cls.depth, NESTING, "commands stand inside commands too many levels deep",
                  "keep an inner command's answer in a variable, or write a script file.")
        cls.add_read(len(text))

    @classmethod
    def add_read(cls, size):
        cls.read += size
        cls.limit(cls.read, READ, "its nested commands and texts hold too many characters",
                  "write the text to a file, and name the file in the command.")

    @classmethod
    def add_commands(cls, count):
        cls.commands += count
        cls.limit(cls.commands, COMMANDS, "it holds too many commands or files",
                  "split the command, or write a script file.")

    @classmethod
    def add_text(cls, text):
        cls.texts += 1
        cls.limit(cls.texts, TEXTS, "it holds too many here-documents or here-strings",
                  "write the texts to files, or split the command.")
        cls.add_read(len(text))


PLAIN = re.compile(r"[\w./:,=+%^~!*?\[\]-]*")  # characters with no meaning of their own in a word
QUOTED = re.compile(r'[^"\\$`]+')
PLAIN_TEXT = re.compile(r"[^\\$`]+")
HERE_STRING = re.compile(r"@['\"][ \t]*\r?\n")
HEREDOC = re.compile(r"<<(-?)[ \t]*(\\|(['\"]))?((?(3)[^\r\n'\"]+|[^\s\d;&|()<>'\"\\`$][^\s;&|()<>'\"\\`$]*))(?(3)\3)")
REDIRECT = re.compile(r"&?>[>|]?")
STREAM = re.compile(r"&(\d+|-)")
CALLED = re.compile(r"(?:[ \t]|`\r?\n|<#(?:(?!#>).)*#>)*\??\.", re.S)  # after a script block: { ... }.Invoke()
GLUED = re.compile(r"[^\s;&|(){}<]<?#")  # a # right after a word
ENDS = re.compile(r"[ \t]*($|[\r\n;)}#])")


# PowerShell takes typographic quotes for plain ones.
TYPOGRAPHIC = str.maketrans({**dict.fromkeys("\u2018\u2019\u201a\u201b", "'"),
                             **dict.fromkeys("\u201c\u201d\u201e", '"')})


# Where a piece of a shell text ends. parse() and the functions below read quotes, comments,
# here-strings and here-documents by these same rules: a quote or a bracket inside one opens and
# closes nothing. Each gives the index after the piece, or -1 when nothing ends it.
def quote_end(text, i, ps, glued=False):
    """The text quoted by '...', "...", `...` (not in PowerShell) or, in Bash, $'...' at `i`."""
    Clock.check()
    n, ch = len(text), text[i]
    if ch == "'":
        j = text.find("'", i + 1)
        while ps and j >= 0 and text.startswith("''", j):
            Clock.step()
            j = text.find("'", j + 2)
        return j + 1 or -1
    if ch == "$":
        i, ch = i + 1, "'"
    i += 1
    while i < n:
        Clock.step()
        if ch == '"':
            m = QUOTED.match(text, i)
            i = m.end() if m else i
        if i >= n:
            break
        here = text[i]
        if here == ch:
            return i + 1
        if here == "\\" and ps is not True or here == "`" and ps:
            i += 2 if ch != '"' or ps or text[i + 1:i + 2] in tuple('"\\$`') else 1
        elif ch == '"' and here == "`":
            i = quote_end(text, i, ps, glued)
        elif ch == '"' and text.startswith("$(", i):
            i = closing(text, i + 2, "(", ")", ps, glued)
        elif ch == '"' and text.startswith("${", i):
            i = variable_end(text, i, ps, glued)
        else:
            i += 1
        if i < 0:
            return -1
    return -1


def variable_end(text, i, ps, glued=False):
    """The ${...} at `i`. A # in it is no comment."""
    i += 2
    if ps:
        return text.find("}", i) + 1 or -1
    while i < len(text):
        Clock.step()
        ch = text[i]
        if ch == "}":
            return i + 1
        if ch == "\\":
            i += 2
        elif ch in "'\"`":  # Bash reads the ' in "${x:-it's}" as a quote too
            i = quote_end(text, i, ps, glued)
        elif text.startswith("$(", i):
            i = closing(text, i + 2, "(", ")", ps, glued)
        elif text.startswith("${", i):
            i = variable_end(text, i, ps, glued)
        else:
            i += 1
        if i < 0:
            return -1
    return -1


def here_string_end(text, i):
    """The PowerShell here-string at `i`."""
    j = text.find("\n" + text[i + 1] + "@", i + 2)
    return j + 3 if j >= 0 else -1


def comment_end(text, i, ps):
    """The comment at `i`: <# ... #>, or # to the end of its line."""
    block = ps and text.startswith("<#", i)
    j = text.find("#>", i + 2) if block else text.find("\n", i)
    if j < 0:
        return -1 if block else len(text)
    return j + 2 if block else j


def begins_comment(text, i, ps, start, glued):
    """Does the # or, in PowerShell, <# at `i` begin a comment? `start`: where the word it stands in
    begins; `glued`: how to read it right after a PowerShell word, which only the language knows. A
    word that begins with a letter or a dash goes on through it."""
    if text[i] != "#" and not (ps and text.startswith("<#", i)):
        return False
    return i == start or bool(ps and glued and not (text[start].isalpha() or text[start] == "-"))


def heredoc_body(text, i, end, tabs, nested=False):
    """The here-document whose text begins at `i`, the index after it, and whether its last line is
    there; without one, what looked like a here-document may be (( x << y )). That line is the marker
    and nothing else, no space either. `nested`: it stands in $(...), where Bash also takes a line
    that begins with the marker and holds a ) after it, and runs what follows the marker."""
    body, crlf = [], text[i - 2:i] == "\r\n"
    while i < len(text):
        Clock.step()
        j = text.find("\n", i)
        j = len(text) if j < 0 else j
        begin, line, i = i, text[i:j], j + 1
        if crlf and line.endswith("\r"):
            line = line[:-1]
        bare_line = line.lstrip("\t") if tabs else line
        if bare_line == end:
            return "\n".join(body), min(i, len(text)), True
        if nested and bare_line.startswith(end) and (")" in bare_line[len(end):] or j == len(text)):
            return "\n".join(body), begin + len(line) - len(bare_line) + len(end), True
        body.append(line)
    return "\n".join(body), len(text), False


def escapes(text, i, ps, drive):
    """Does the backslash at `i` take the meaning of the next character away? Not in a Windows path.
    `drive`: the word it stands in begins with one."""
    nxt = text[i + 1:i + 2]
    return ps is not True and bool(nxt) and not (nxt.isalnum() or nxt in "._-\\*") and not (ps is None and drive)


def closing(text, i, opener, closer, ps, glued=False):
    """The bracket that closes the one before `i`."""
    depth, heredocs, start = 1, [], i  # start: where the word being read begins
    while i < len(text):
        Clock.step()
        j = PLAIN.match(text, i).end()
        if j > i:
            i = j
            continue
        ch, nxt = text[i], text[i + 1:i + 2]
        if ch in " \t\r":
            i = start = i + 1
        elif ch == "\n":
            i += 1
            for end, tabs in heredocs:
                _, i, ended = heredoc_body(text, i, end, tabs, opener == "(")
                if not ended:
                    return -1
            heredocs, start = [], i
        elif begins_comment(text, i, ps, start, glued):
            i = start = comment_end(text, i, ps)
        elif ps and ch == "<" and nxt == "#":
            i += 2
        elif ps is not False and ch == "@" and HERE_STRING.match(text, i):
            i = here_string_end(text, i)
        elif ps and ch == "`" or ch == "\\" and (nxt in ("\r", "\n") and ps is not True):
            i, blank = i + 2, i == start and nxt in ("\r", "\n")
            i += text[i - 1:i + 1] == "\r\n"
            start = i if blank else start
        elif ch in "'\"`" or (ch == "$" and nxt == "'" and ps is False):
            i = quote_end(text, i, ps, glued)
        elif ch == "\\" and escapes(text, i, ps, text[start + 1:start + 2] == ":"):
            i += 2
        elif ch == "$" and nxt == "{":
            i = variable_end(text, i, ps, glued)
        elif ch == "<" and nxt == "<" and ps is not True:
            m = None if text.startswith("<<<", i) else HEREDOC.match(text, i)
            if m:
                heredocs.append((m.group(4), bool(m.group(1))))
            i = start = m.end() if m else i + 2 + text.startswith("<<<", i)
        else:
            depth += (ch == opener) - (ch == closer)
            i += 1
            if not depth:
                return i
            if ch in ";&|()<>" or (ps and ch in "{}"):
                start = i
        if i < 0:
            return -1
    return -1


@functools.lru_cache(maxsize=8)
def bare(text):
    """A PowerShell text without its comments, and without what stands in its strings (a word stays)."""
    out, i = [], 0
    while i < len(text):
        Clock.step()
        j = PLAIN.match(text, i).end()
        if j > i:
            out.append(text[i:j])
            i = j
            continue
        if text[i] == "#" or text.startswith("<#", i):
            j = comment_end(text, i, True)
        elif HERE_STRING.match(text, i):
            j = here_string_end(text, i)
        elif text[i] in "'\"":
            j = quote_end(text, i, True)
            out.append(text[i:j] if re.match(r"^\w+$", text[i + 1:j - 1]) else "''")
        else:
            j = i + (2 if text[i] == "`" else 1)
            out.append(text[i:j])
        if j < 0:
            break
        i = j
    return "".join(out)


def is_invoke_command(argv):
    """Is it Invoke-Command, its answer kept in a variable or not?"""
    argv = unwrap(argv)  # $r = Invoke-Command ... { ... }
    return bool(argv) and re.sub(r"^\$[\w:]+\+?=", "", argv[0].lower()) in ("invoke-command", "icm")  # $r=icm


def runs_elsewhere(argv, text):
    """Does this command run its script block on another machine? `Invoke-Command @p` does when the
    text gives $p once, before its first use, as a table that names one, and doesn't use it otherwise."""
    if not is_invoke_command(argv):
        return False
    argv = [a.lower() for a in argv]
    if set(argv) & REMOTE_PARAMS:
        return True
    for name in (a[1:] for a in argv if re.match(r"^@\w+$", a)):
        Clock.check()
        tables = re.findall(rf"\${name}\s*=\s*@\{{([^{{}}]*)\}}", bare(text), re.I)
        if len(tables) == 1 and mentions(text, name) == 1 and REMOTE_KEY.search(tables[0]) and \
                re.search(rf"[$@]{name}\b", text, re.I).group()[0] == "$":
            return True
    return False


def mentions(text, name):
    """How often a PowerShell text writes $name."""
    return len(re.findall(rf"\$\{{?(?:\w+:)?{name}\b", text, re.I))


def only_runs_elsewhere(name, rest, glued=False):
    """Is $name, a script block, used at least once in the rest of the text, and only by commands
    that run it on another machine? (Its assignment is the one other place it stands.)"""
    if not re.search(r"\b(invoke-command|icm)\b", rest, re.I):
        return False
    used = sum([a.lower() for a in c.argv].count("$" + name.lower())
               for c in parse(rest, True, False, glued) if runs_elsewhere(c.argv, rest))
    return used > 0 and mentions(rest, name) == used + 1


def parse(text, ps=None, whole=True, glued=False, nested=False):
    """Every simple command in a shell text, those inside $(...) included. `ps` is True for
    PowerShell, False for a POSIX shell, None when it isn't known (read as either). `whole`: this is
    all the text, so every use of a variable is in sight. `glued`: in PowerShell a # right after a
    word begins a comment ($x = 1#...) or doesn't (echo a#...); this says which way to read it.
    `nested`: the text stands in $(...)."""
    Clock.enter(text)
    out, cur, word = [], Command(), None  # word: the parts of the word being read
    want = None  # the next word is a redirection's: "write", "read" or, after <<<, "text"
    heredocs, i, n = [], 0, len(text)
    brace = -1  # the index after a Bash }, where a # begins no comment

    def end_word():
        nonlocal word, want
        if word is None:
            return
        {"write": cur.writes.append, "read": cur.reads.append, "text": cur.hold,
         None: cur.argv.append}[want]("".join(word))
        word, want = None, None

    def end_command(pipe=False):
        nonlocal cur, want
        end_word()
        want = None
        done = cur
        cur.raw_argv = cur.argv
        if cur.argv or cur.writes or cur.reads:
            Clock.add_commands(1)
            out.append(cur)
        elif pipe and out:
            done = out[-1]  # (...) | cmd and { ... } | cmd
        cur = Command()
        if pipe:
            cur.piped = done

    def add(part):
        nonlocal word
        if word is None:
            word = []
        word.append(part)

    def sub(inner, nested=nested):
        found = parse(inner, ps, False, glued, nested)
        Clock.add_commands(len(found))
        out.extend(found)
        for body in (b for c in found for b in c.bodies):
            cur.hold(body)
        return found

    def started_in(body):
        """The commands that $(...) and `...` start in a here-document or here-string; the rest is text."""
        k = 0
        while k < len(body):
            Clock.step()
            m = PLAIN_TEXT.match(body, k)
            if m:
                k = m.end()
            elif body[k] == ("`" if ps else "\\"):
                k += 2
            elif body.startswith("$(", k):
                end = closing(body, k + 2, "(", ")", ps, glued)
                sub(body[k + 2:end - 1 if end >= 0 else None], True)
                k = end if end >= 0 else len(body)
            elif body[k] == "`":
                end = quote_end(body, k, ps)
                sub(body[k + 1:end - 1 if end >= 0 else None])
                k = end if end >= 0 else len(body)
            else:
                k += 1

    def inside(start, end):
        """What stands in brackets that open before `start`, and the index to go on from. With no end
        in sight, that is all the rest."""
        return text[start:end - 1 if end >= 0 else n], end if end >= 0 else n

    start = 0  # start: where the word being read begins
    while i < n:
        Clock.step()
        start = i if word is None else start
        j = PLAIN.match(text, i).end()
        if j > i:
            add(text[i:j])
            i = j
            continue
        ch, nxt = text[i], text[i + 1] if i + 1 < n else ""
        if ps is not False and ch == "@" and nxt in ("'", '"') and HERE_STRING.match(text, i):
            end = here_string_end(text, i)  # a PowerShell here-string
            body = text[i + 2:end - 3 if end >= 0 else n]
            cur.hold(body)
            if nxt == '"' and end >= 0:
                started_in(body)
            add(body.strip("\r\n"))
            if end < 0:
                sub(body)
            i = end if end >= 0 else n
        elif ps and ch == "@" and nxt == "(":  # @('a', 'b'): one argument, a list
            inner, i = inside(i + 2, closing(text, i + 2, "(", ")", ps, glued))
            # Only its own words: a list in it is one of them already.
            add(",".join(a.strip(",") for c in sub(inner) if c.level == Clock.depth + 1 for a in c.argv))
        elif ch in "'\"" and quote_end(text, i, ps, glued) < 0:  # nothing ends it: it may hide commands
            add(text[i + 1:])
            sub(text[i + 1:])
            i = n
        elif ch == "'":
            j = quote_end(text, i, ps)
            add(text[i + 1:j - 1])
            i = j
        elif ch == "$" and nxt == "'" and ps is False and quote_end(text, i, ps) > 0:  # $'don\'t'
            j = quote_end(text, i, ps)
            quoted = text[i + 2:j - 1]
            add("$" + quoted if "\\" in quoted else quoted)
            i = j
        elif ch == '"':
            add("")
            end = quote_end(text, i, ps, glued) - 1
            i += 1
            while i < end:
                Clock.step()
                m = QUOTED.match(text, i, end)
                if m:
                    add(m.group(0))
                    i = m.end()
                elif text[i] == "`" and ps is not True:
                    inner, i = inside(i + 1, quote_end(text, i, ps))
                    sub(inner)
                    add("$()")
                elif (text[i] == "\\" and ps is not True and text[i + 1:i + 2] in tuple('"\\$`')) or \
                        (text[i] == "`" and ps):
                    add(text[i + 1:i + 2])
                    i += 2
                elif text.startswith("$(", i):
                    inner, i = inside(i + 2, closing(text, i + 2, "(", ")", ps, glued))
                    sub(inner, True)
                    add("$()")
                elif text.startswith("${", i):
                    j = variable_end(text, i, ps, glued)
                    add(text[i:j])
                    i = j
                else:
                    add(text[i])
                    i += 1
            i = end + 1
        elif text.startswith(("$(", "<(", ">("), i) and not (ps and ch != "$"):
            inner, i = inside(i + 2, closing(text, i + 2, "(", ")", ps, glued))
            sub(inner, True)
            add("$()")
        elif text.startswith("${", i):
            j = variable_end(text, i, ps, glued)
            if j < 0:
                sub(text[i + 2:])
                j = n
            add(text[i:j])
            i = j
        elif ch == "`" and ps:
            if nxt not in "\r\n":
                add(nxt)
            i += 2
        elif ch == "`":
            inner, i = inside(i + 1, quote_end(text, i, ps))
            sub(inner)
            add("$()")
        elif ch == "\\" and ps is not True and nxt in ("\n", "\r"):
            i += 3 if text.startswith("\r\n", i + 1) else 2
        elif ch == "\\" and escapes(text, i, ps, word and re.match(r"[A-Za-z]:", word[0])):  # not C:\out\;
            add(nxt)
            i += 2
        elif ch == "\n":
            end_command()
            i += 1
            for end, tabs, quoted, owner in heredocs:
                body, i, ended = heredoc_body(text, i, end, tabs, nested)
                owner.hold(body)
                if not ended:
                    sub(body)
                if not quoted:
                    started_in(body)
            heredocs = []
        elif ch in " \t\r":
            end_word()
            i += 1
        elif i != brace and begins_comment(text, i, ps, start, glued):
            end_word()
            i = comment_end(text, i, ps)
            i = n if i < 0 else i
        elif ps and ch == "<" and nxt == "#":  # echo a<#b
            add("<#")
            i += 2
        elif text.startswith("<<<", i) and ps is not True:
            end_word()
            want, i = "text", i + 3
        elif text.startswith("<<", i) and ps is not True:
            m = HEREDOC.match(text, i)
            end_word()
            if m:
                heredocs.append((m.group(4), bool(m.group(1)), bool(m.group(2)), cur))
            i = m.end() if m else i + 2
        elif ch == ">" or (ch == "&" and nxt == ">"):
            if word is not None and len(word) == 1 and re.match(r"^(\d+|\*)$", word[0]):
                word = None  # 2> : a stream's number, not a word
            end_word()
            i = REDIRECT.match(text, i).end()
            m = STREAM.match(text, i)
            if m:
                i = m.end()
            else:
                want = "write"
        elif ch == "<":
            end_word()
            want, i = "read", i + 1
        elif ch in ";&|":
            end_command(pipe=ch == "|" and nxt != "|")
            i += 2 if nxt == ch or (ch == "|" and nxt == "&") else 1
        elif ps and ch == "(" and is_invoke_command(cur.argv):
            # An argument: -Credential (Get-It vm). It runs here.
            inner, i = inside(i + 1, closing(text, i + 1, "(", ")", ps, glued))
            sub(inner)
            add("$()")
        elif ch in "()":
            end_command(pipe=False)
            i += 1
        elif ch == "{" and (ps or (word is None and (nxt.isspace() or not nxt))):
            block = re.match(r"^\$(\w+) ?=$", " ".join(cur.argv + ["".join(word)] if word else cur.argv))
            after = closing(text, i + 1, "{", "}", ps, glued) if ps else -1
            # { ... }.Invoke() runs it here, at once; so may anything else that follows on its line.
            # A block that nothing closes is judged as if it ran here.
            if after >= 0 and runs_elsewhere(cur.argv, text) and not CALLED.match(text, after):
                i = after
            elif after >= 0 and whole and block and ENDS.match(text, after) and \
                    only_runs_elsewhere(block.group(1), text[:i] + text[after:], glued):  # $sb = { ... }
                i = after
            else:
                before = cur.piped
                end_command()
                cur.piped = before
                i += 1
        elif ch == "}" and (ps or word is None):
            end_command()
            i += 1
            brace = -1 if ps else i
        else:
            add(ch)
            i += 1
    end_command()
    Clock.depth -= 1
    return out


def base(word):
    """A command's own name: no folder, no .exe, no alias-skipping backslash, lower case."""
    name = re.split(r"[\\/]", word)[-1].lower()
    return name[:-4] if name.endswith(".exe") else name


# Commands that run the command after them, with the options of theirs that take a value.
WRAPPERS = {
    "sudo": {"-u", "-g", "-h", "-p", "-C", "-D", "-R", "-T", "-U", "-r", "-t", "--user", "--group"},
    "doas": {"-u", "-C"}, "env": {"-u", "-C", "--unset", "--chdir"}, "nohup": set(), "setsid": set(),
    "time": {"-f", "-o"}, "timeout": {"-k", "-s", "--kill-after", "--signal"}, "nice": {"-n"},
    "ionice": {"-c", "-n"}, "stdbuf": {"-i", "-o", "-e"}, "exec": {"-a"}, "command": set(),
    "builtin": set(), "coproc": set(), "winpty": set(), "eval": set(),
    "xargs": {"-a", "-d", "-E", "-I", "-L", "-n", "-P", "-s", "--max-args", "--max-procs", "--delimiter"},
}


def after_options(args, valued):
    """The arguments from the first that is no option; `valued` options take the next word."""
    j = 0
    while j < len(args) and args[j].startswith("-") and len(args[j]) > 1:
        if args[j] == "--":
            return args[j + 1:]
        j += 2 if args[j] in valued else 1
    return args[j:]


def unwrap(argv):
    """The command itself, without keywords, assignments and wrappers in front (sudo, timeout 300)."""
    while argv:
        Clock.step()
        name = base(argv[0])
        if argv[0].lower() in KEYWORDS and name != "time" and len(argv) > 1:
            argv = argv[1:]
        elif re.match(r"^[A-Za-z_]\w*\+?=", argv[0]):  # VAR=value cmd
            argv = argv[1:]
        elif argv[0].startswith("$") and len(argv) > 1 and argv[1] in ("=", "+="):  # $x = cmd
            argv = argv[2:]
        elif name in WRAPPERS and name != "xargs" and len(argv) > 1 and \
                not (name == "command" and argv[1] in ("-v", "-V")):
            rest = after_options(argv[1:], WRAPPERS[name])
            if name == "timeout":
                rest = rest[1:]  # its duration
            if not rest:
                break
            argv = rest
        else:
            break
    return argv


SHELL_COMMAND = {"powershell": re.compile(r"^-c(o(m(m(a(nd?)?)?)?)?)?$"), "cmd": re.compile(r"^//?[ck]$")}
SHELL_COMMAND["pwsh"] = SHELL_COMMAND["powershell"]
PS_HOST_VALUED = {"-executionpolicy", "-ep", "-ex", "-version", "-windowstyle", "-w", "-outputformat",
                  "-inputformat", "-configurationname", "-workingdirectory", "-wd", "-settingsfile"}


def piped_text(c):
    """What echo, printf, cat <<EOF or a PowerShell string hands to the command after the pipe."""
    if c.piped is None:
        return []
    p = c.piped
    name = base(p.argv[0]) if p.argv else ""
    if name in ("echo", "printf", "write-output", "write-host"):
        return [("\n" if name == "printf" else " ").join(after_options(p.argv[1:], set())).replace("\\n", "\n")]
    return p.bodies or [" ".join(p.argv)]


def shell_texts(c, name):
    """The command lines a shell is given: -c, a heredoc, a pipe, or PowerShell's bare argument."""
    args = c.argv[1:]
    if name in SHELL_COMMAND:
        j = 0
        while j < len(args):
            al = args[j].lower()
            if SHELL_COMMAND[name].match(al):
                return [" ".join(args[j + 1:])]
            if name != "cmd":
                if re.match(r"^-e(c|nc\w*)?$", al) and j + 1 < len(args):
                    try:
                        return [base64.b64decode(args[j + 1]).decode("utf-16-le")]
                    except ValueError:
                        return []
                if al == "-" or not al.startswith("-"):
                    return piped_text(c) if al == "-" else [" ".join(args[j:])]
                if al in ("-file", "-f"):
                    return []
                j += al in PS_HOST_VALUED
            j += 1
    else:
        for j, a in enumerate(args):
            if re.match(r"^-[a-z]*c$", a):
                return args[j + 1:j + 2]
            if not a.startswith(("-", "+")):
                return []  # a script: its input is data
    return c.bodies or piped_text(c)


def expand(c, ps, depth=0):
    """A command, and every command it is seen to start."""
    Clock.check()
    raw, c.argv = c.argv, unwrap(c.argv)
    yield c
    if not c.argv:
        return
    name, args = base(c.argv[0]), c.argv[1:]
    texts, inner_ps, starts = [], ps, []
    if name in SHELLS:
        inner_ps = {"powershell": True, "pwsh": True, "cmd": None}.get(name, False)
        texts = shell_texts(c, name)
    elif name in ("invoke-expression", "iex"):
        texts = [" ".join(a for a in args if a.lower() != "-command")] if args else piped_text(c)
    elif raw and base(raw[0]) == "eval":
        texts = [" ".join(raw[1:])]
    elif name == "xargs":
        inner = Command(after_options(args, WRAPPERS["xargs"]) + ["$(xargs)"])
        inner.computed = True
        starts = [inner]
    elif name == "find":
        for j, a in enumerate(args):
            if a in ("-exec", "-execdir", "-ok", "-okdir"):
                end = next((k for k in range(j + 1, len(args)) if args[k] in (";", "+")), len(args))
                inner = Command(args[j + 1:end])
                inner.computed = True
                starts.append(inner)
    elif name in ("start-process", "saps", "start"):
        starts = started(args)
    if texts or starts:
        Clock.limit(depth + 1, STARTED, "commands start commands too many levels deep",
                    "write the inner command to a script file.")
    for t in texts:
        yield from simple_commands(t, inner_ps, depth + 1)
    for inner in starts:
        yield from expand(inner, ps, depth + 1)


def started(args):
    """What Start-Process, or cmd's start, runs."""
    program, given, free, j = None, [], [], 0
    while j < len(args):
        al = args[j].lower()
        if al.startswith("-") and re.match(r"^-(filepath|argumentlist|args|a\w*)$", al):
            values = []
            while j + 1 < len(args) and (not values or values[-1].endswith(",")):
                j += 1
                values.append(args[j])
            if al == "-filepath":
                program = values[0] if values else None
            else:
                given = re.split(r"[\s,]+", " ".join(values).strip(", "))
        elif al in ("-workingdirectory", "-verb", "-windowstyle", "-credential") or al.startswith("-redirect"):
            j += 1
        elif al and not al.startswith("-") and not re.match(r"^//?[a-z]+$", al):
            free.append(args[j])
        j += 1
    if program is None and free:
        program, free = free[0], free[1:]
    whole = ([program] if program else []) + [x for a in free for x in a.split(",") if x] + given
    # cmd's start may have a window title first: judge it without the first word too.
    return [Command(w) for w in (whole, whole[1:]) if w]


def simple_commands(text, ps=None, depth=0):
    """Every command in a text, those inside it included (bash -c, a pipe or heredoc into a shell,
    powershell -Command, eval, xargs, find -exec, Start-Process)."""
    text = text.translate(TYPOGRAPHIC) if ps else text
    for glued in (False, True) if ps and GLUED.search(text) else (False,):
        for c in parse(text, ps, glued=glued):
            yield from expand(c, ps, depth)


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


def refuse_merge(args, cfg, cwd, elsewhere):
    """The one merge that is allowed: the main session's, in this repository, as a merge commit,
    pinned to a full commit SHA. `elsewhere`: the text moves gh to a place the guard can't tell."""
    if not cfg.get("main"):
        raise Refusal("merge", "merging is the coordinator's act, and this call comes from a subagent "
                      "(or its caller isn't known).",
                      "report the pull request and its full head SHA to the session that started you.")
    ours = cfg.get("repository") or ""
    form = f"gh pr merge <number> --merge --match-head-commit <full SHA> -R {ours or '<owner/repo>'}."
    plain = {"--merge", "-m", "--delete-branch", "-d", "--delete-branch=true", "--delete-branch=false"}
    valued = {"--match-head-commit", "--subject", "-t", "--body", "-b", "--body-file", "-F", "--repo", "-R"}
    pinned, target, repo, merge, j = None, None, None, False, 0
    while j < len(args):
        flag, eq, value = args[j].partition("=")
        if flag in valued:
            if not eq:
                j += 1
                value = args[j] if j < len(args) else ""
            pinned = value if flag == "--match-head-commit" else pinned
            repo = value if flag in ("--repo", "-R") else repo
        elif not args[j].startswith("-") and target is None:
            target = args[j]
        elif args[j] not in plain:
            raise Refusal("merge", f"'{args[j]}' is not part of a pinned merge.", form)
        merge = merge or args[j] in ("--merge", "-m")
        j += 1
    if not (target and re.match(r"^#?\d+$", target) and merge and pinned and FULL_SHA.match(pinned)):
        raise Refusal("merge", "a merge names the pull request's number, --merge, and the full SHA of the "
                      "commit that was reviewed, all written out, so nothing pushed since gets in.", form)
    here = {repo_name(repo)} if repo is not None else set() if elsewhere else github_repos(cwd)
    if not ours or here != {ours.lower()}:
        raise Refusal("merge", "it isn't clear that this merges in this project's repository.", form)


def without_values(args, valued):
    """The arguments up to "--", without the words that are an option's value: `-t --help` is a
    title that reads --help, not a call for help."""
    out, j = [], 0
    while j < len(args) and args[j] != "--":
        out.append(args[j])
        j += 2 if args[j] in valued else 1
    return out


def gh_words(args):
    """The two words that name a gh command, and the other arguments. gh skips options in front of
    them, and takes the word after an option without "=" as its value."""
    words, rest, j = [], [], 0
    while j < len(args) and len(words) < 2:
        a = args[j]
        if not a.startswith("-"):
            words.append(a.lower())
        else:
            rest.append(a)
            if "=" not in a and (a.startswith("--") or len(a) == 2) and j + 1 < len(args):
                j += 1
                rest.append(args[j])
        j += 1
    return words, rest + args[j:]


def api_writes(args):
    """Does a gh api call change something? Its last method, or POST when it sends fields."""
    method, fields, j = None, False, 0
    valued = {"-H", "--header", "-q", "--jq", "-t", "--template", "--cache", "-p", "--preview", "--hostname",
              "-f", "-F", "--field", "--raw-field", "--input"}
    while j < len(args):
        m = re.match(r"^(?:-i?X=?|--method=)(\w+)$", args[j])
        if m:
            method = m.group(1)
        elif args[j] in ("-X", "-iX", "--method"):
            j += 1
            method = args[j] if j < len(args) else ""
        else:
            fields = fields or bool(re.match(r"^(-[fF].*|--(raw-)?field(=.*)?|--input(=.*)?)$", args[j]))
            j += args[j] in valued
        j += 1
    return method.upper() not in ("GET", "HEAD") if method is not None else fields


def is_env_listing(name, args):
    if name in ("printenv", "set") and not args:
        return True
    if name == "env":  # unwrap() left it: there is no command after its options
        return args[:1] not in (["--help"], ["--version"])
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


def check_command(text, cfg, cwd=None, ps=None, end=None):
    """Raise Refusal for the first broken rule in a shell command line."""
    allow = set(cfg["allow"])
    Clock.start(end or time.monotonic() + BUDGET)
    try:
        Clock.limit(len(text), LENGTH, f"this command is {len(text):,} characters long",
                    "write the data or the script to a file, and name the file in the command.")
        judge_commands(text, cfg, cwd, ps, allow)
    except Refusal as r:
        if ps is not False and MAYBE_REMOTE.search(text):
            r.instead += (" If it is in a block for another machine, write the machine and the block in the "
                          "call: Invoke-Command -VMName <vm> -ScriptBlock { ... }")
        raise
    except (RecursionError, MemoryError):
        raise Refusal("too-long", "this command is too nested or too big to judge.",
                      "write it to a script file.") from None
    finally:
        Clock.end = None


def judge_commands(text, cfg, cwd, ps, allow):
    def refuse(rule, why, instead):
        if rule not in allow:
            raise Refusal(rule, why, instead)

    commands = list(simple_commands(text, ps))
    whole = " ".join(a for c in commands for a in c.argv).lower()
    bodies = "\n".join(dict.fromkeys(b for c in commands for b in c.bodies))
    helpers = {c.raw_argv[0][1:].lower() for c in commands
               if len(c.raw_argv) > 2 and c.raw_argv[0].startswith("$") and c.raw_argv[1] == "="
               and any(re.search(r"\.(exe|cmd|bat|ps1)$", a, re.I) for a in c.raw_argv[2:])} & PS_ALIASES

    # gh takes its repository from these too, and from a folder the guard can't always follow.
    elsewhere = any(re.match(r"^(\$env:)?GH_(REPO|HOST)\b", a, re.I) for c in commands for a in c.raw_argv)
    seen = set()  # each place is checked once, however often it is written

    for c in commands:
        Clock.check()
        for r in c.reads:
            if not unknown(r) and matches(norm(r, cwd), cfg["secrets"], cfg["project"]):
                refuse("secret-read", "that file holds secrets.", "use the helper or variable your brief names.")
        for d in c.writes:
            if (d, cwd) not in seen:
                seen.add((d, cwd))
                Clock.check()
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
            elif where:
                elsewhere = True

        if name == "git":
            check_git(args, bodies, cfg, cwd, allow, refuse)

        if name == "gh":
            words, rest = gh_words(args)
            plain = [a for a in rest if not re.match(r"^#?\d+$", a)]  # at most a number, and --help
            help_only = plain in (["--help"], ["-h"]) and len(rest) < 3
            if words == ["pr", "merge"] and "merge" not in allow and not help_only:
                refuse_merge(rest, cfg, cwd, elsewhere or c.computed)
            if words[:1] == ["api"] and (
                    (re.search(r"/merges?(\s|$|\?)", joined) and api_writes(args)) or
                    re.search(r"mergepullrequest|enablepullrequestautomerge", joined + "\n" + bodies.lower())):
                refuse("merge", "a merge through the API skips the pinned commit.",
                       "report the pull request and its full head SHA to the coordinator.")
            if words in (["pr", "create"], ["pr", "edit"]):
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
        if (name in ("pkill", "killall") and "-P" not in args) or \
                (name == "taskkill" and any(a.lstrip("/-") == "im" for a in low)) or \
                (stop and any(re.match(r"^-(n|na|nam|name|processname)$", a) for a in low)) or by_pipe:
            refuse("kill-by-name", "a name or pattern can match processes you did not start, "
                   "your own shell included.", "stop the process id you started.")

        if name not in TEXT_COMMANDS and (
                re.search(r"(--host[= ]|--bind[= ]|--listen[= ]|-b |-h )(0\.0\.0\.0|::|\[::\])(\s|:|$)",
                          joined + " ") or re.search(r"(^|\s)(0\.0\.0\.0|\[::\]):\d+(\s|$)", joined + " ")):
            refuse("public-bind", "a server on every interface is reachable from the network "
                   "and can raise firewall prompts.", "listen on 127.0.0.1.")

        if (name == "find" and "-delete" in low) or (name in DELETERS and c.computed):
            refuse("wildcard-delete", "deleting a computed list can hit files you did not create.",
                   "list first, then delete each by absolute path.")

        if name in DELETERS:
            check_delete(c, cfg, cwd, allow, refuse, ps)

        if name in READERS or name in DELETERS:
            files = [a for j, a in enumerate(args) if not a.startswith("-") and not (
                name in SEARCHERS and j and SEARCH_VALUED.match(args[j - 1]))]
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

        for d, folder in destinations(c, name, args, low, ps, cwd):
            check_dest(d, cfg, cwd, allow, folder)


def check_git(args, bodies, cfg, cwd, allow, refuse):
    k = 0  # git's own options, before the subcommand
    while k < len(args) and args[k].startswith("-"):
        k += 2 if args[k] in ("-C", "-c", "--git-dir", "--work-tree", "--namespace") else 1
    folder = cwd
    for j in range(k):
        if args[j] == "-C" and not unknown(args[j + 1] if j + 1 < len(args) else "$"):
            folder = norm(args[j + 1], folder)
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
    if sub == "reset" and {"--hard", "--merge"} & set(low):
        refuse("discard-work", "git reset --hard or --merge throws away uncommitted work for good.",
               "commit or copy the work aside first, or ask the owner.")
    options_only = without_values(rest, {"-e", "--exclude", "-s", "--source"})
    if sub == "clean" and any(re.match(r"^-[a-z]*f|^--force$", a) for a in low) and \
            not any(re.match(r"^-[a-df-z]*n|^--dry-run$", a) for a in options_only):
        refuse("discard-work", "git clean -f deletes untracked files for good.",
               "delete only what you created, by absolute path.")
    if sub == "checkout" and {"--ours", "--theirs"} & set(flags):
        files = [a for a in rest if a not in ("--ours", "--theirs", "--", "-q", "--quiet")]
        if not files or not merging(folder) or any(
                a.startswith("-") or unknown(a) or re.match(r"^:|.*[*?\[]", a) or
                os.path.isdir(norm(a, folder)) for a in files):
            refuse("discard-work", "choosing a side throws away the other changes in those files.",
                   "do it while a merge is in progress, in a call of its own, with each file named.")
        for a in files:
            check_dest(a, cfg, folder, allow)
    elif (sub == "checkout" and checks_out_files(rest, flags, folder)) or \
            (sub == "switch" and any(a in ("-f", "--force", "--discard-changes") for a in flags)):
        refuse("discard-work", "checking out over files throws away their uncommitted changes.",
               "commit or copy the work aside first.")
    if sub == "restore" and (not ({"--staged", "-S"} & set(options_only)) or
                             {"--worktree", "-W"} & set(options_only)):
        refuse("discard-work", "git restore throws away uncommitted changes.",
               "commit or copy the work aside first.")
    if sub == "push" and any(re.match(r"^-[a-z]*f[a-z]*$|^--force(-with-lease|-if-includes)?(=|$)|^--mirror$|^\+", a)
                             for a in rest):
        refuse("force-push", "a force push rewrites history others may have built on.",
               "push a new commit, or ask the owner.")
    if sub == "commit" and CLOSING.search(" ".join(rest) + "\n" + bodies):
        refuse("closing-word", "a closing word closes the issue on merge, which is the "
               "maintainer's act.", "write 'Refs #N'.")
    if sub in ("rm", "mv"):
        for a in rest:
            if not a.startswith("-"):
                check_dest(a, cfg, folder, allow, whole=True)


def checks_out_files(rest, flags, folder):
    """Does this git checkout write over files, instead of only moving to a branch?"""
    if "--" in rest or {"-f", "--force"} & set(flags) or any(a.startswith("--pathspec-from-file") for a in flags):
        return True
    words = [a for a in rest if not a.startswith("-") or a == "-"]
    if {"-b", "-B", "--orphan"} & set(flags):
        return False
    if len(words) > 1 or "$(xargs)" in words:
        return True
    return any(re.match(r"^(:|\.{1,2}([\\/]|$))|.*[*?]", w) or
               (not unknown(w) and w != "-" and os.path.lexists(norm(w, folder))) for w in words)


def check_delete(c, cfg, cwd, allow, refuse, ps):
    targets = file_args(c, ps)
    if any(t.lower().startswith(("$_", "$psitem")) for _, t in targets) or \
            (not targets and c.piped is not None and base(c.argv[0]) in PS_DELETERS):
        refuse("wildcard-delete", "deleting a computed list can hit files you did not create.",
               "list first, then delete each by absolute path.")
    for param, t in targets:
        if ps is False and re.match(r"^\\\w", t):
            t = t[1:]  # Bash drops the backslash: \x is the relative x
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
        if is_git_folder(path, cfg["project"]):
            refuse("root-delete", "it deletes a repository's history, or a worktree's link to it.",
                   "remove a worktree with git worktree remove.")
        if cfg["workspace"] and not inside(path, cfg["workspace"], cwd):
            refuse("outside-workspace", "it deletes outside your workspace.",
                   "delete only what you created inside your workspace.")
        if not is_grant(path):  # ending a grant is always fine
            check_protected(path, cfg, allow, whole=True)


def destinations(c, name, args, low, ps, cwd):
    """The files a command writes, redirections apart, as (path, does it act on a whole folder)."""
    plain = [a for a in args if not a.startswith("-")]
    if name == "tee":
        return [(p, False) for p in plain]
    if name == "sed" and any(re.match(r"^-[a-z]*i|^--in-place", a) for a in low):
        return [(p, False) for p in (plain if "-e" in low or "--expression" in low else plain[1:])]
    files = file_args(c, ps)
    named = [p for param, p in files if param]
    free = [p for param, p in files if not param]
    if name in ("cp", "mv", "copy", "move", "copy-item", "move-item", "cpi", "mi", "install", "ln"):
        dest = [p for param, p in files if param == "-destination"] or (free[-1:] if len(files) > 1 else [])
        there = set(dest)
        sources = [p for _, p in files if p not in there]
        moves = name in ("mv", "move", "move-item", "mi")
        folders = any(re.match(r"^(-[a-z]*r[a-z]*|-a|--recursive|--archive)$", a) for a in low)
        Clock.add_commands(len(dest) * len(sources))
        into = [(d.rstrip("\\/") + "/" + re.split(r"[\\/]", s.rstrip("\\/"))[-1], moves or folders)
                for d in dest for s in sources if s.rstrip("\\/")]
        return [(d, (folders or moves) and spills(d, sources, args, cwd)) for d in dest] + into + ([(s, True) for s in sources] if moves else [])
    if name in ("rename-item", "ren", "rni"):
        return [(p, True) for p in named or free[:1]]
    if name in ("set-content", "add-content", "out-file", "new-item", "clear-content", "tee-object",
                "ni", "ac", "clc"):
        return [(p, False) for p in named or free[:1]]
    if name in ("invoke-webrequest", "iwr"):
        return [(p, False) for param, p in files if param == "-outfile"]
    return []


def spills(dest, sources, args, cwd):
    """Does a folder's content land in `dest` itself, not in a folder of its own inside it?"""
    if any(re.match(r"^(-[a-z]*T[a-z]*|--no-target-directory)$", a) for a in args) or \
            any(re.match(r"^(.*[\\/])?(\.{1,2}|[^\\/]*[*?\[][^\\/]*)[\\/]?$", s) for s in sources):
        return True
    if unknown(dest):
        return False
    path = norm(dest, cwd)  # a name that isn't there yet becomes the copy
    return on_this_disk(path) and not os.path.lexists(path) and os.path.isdir(posixpath.dirname(path))


def check_dest(d, cfg, cwd, allow, whole=False):
    if unknown(d) or d.lower() in ("/dev/null", "nul", "$null", ""):
        return
    path = norm(d, cwd)
    if whole and is_git_folder(path, cfg["project"]) and "root-delete" not in allow:
        raise Refusal("root-delete", "it moves or replaces a repository's history.", "leave .git where it is.")
    check_write(path, cfg, cwd, allow, whole)


def is_grant(path_abs):
    return any(p.endswith("/" + GRANT) for p in spellings(path_abs))


def check_protected(path_abs, cfg, allow, whole=False):
    """`whole`: the act takes in everything below the path (a delete, a move, a recursive copy)."""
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
    if not matches(path_abs, cfg["protected"], cfg["project"]) and \
            not (whole and holds_protected(path_abs, cfg)):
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


def check_write(path_abs, cfg, cwd, allow=None, whole=False):
    allow = set(cfg["allow"]) if allow is None else allow
    check_protected(path_abs, cfg, allow, whole)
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
    elif re.match(r"^mcp__.*run_in_terminal$", tool):  # PowerShell on Windows, the login shell elsewhere
        end = time.monotonic() + BUDGET  # one limit for both readings
        for ps in (True, False):
            check_command(data.get("command") or "", cfg, data.get("cwd") or cwd, ps, end)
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


def judge_call(call, cfg):
    """check_tool_call(). When the guard fails on this call but not on a plain one, the call's own
    shape is the reason, and it is refused. When it fails on both, the guard is broken: that must not
    lock a session out of its tools, so the error is shown and the call goes ahead."""
    try:
        return check_tool_call(call, cfg)
    except Refusal:
        raise
    except Exception as e:  # noqa: BLE001 - whatever it is, the call was not judged
        error = type(e).__name__
    with contextlib.suppress(Refusal):
        check_tool_call({**call, "tool_input": {"command": "echo a", "file_path": "a.txt"}}, cfg)
    raise Refusal("unjudged", f"the guard could not read this call ({error}).",
                  "write it in a plainer form, or put it in a script file.")


@contextlib.contextmanager
def hard_stop(code):
    """Ends the process in HARD_STOP seconds, as a refusal, also while a system call hangs. Past the
    hook's own time limit the call would go ahead. Should Python itself be stuck in one step, no thread
    runs: faulthandler then ends it, as a failure."""
    said = Refusal("too-long", "this call took too long to judge.",
                   "write the data or the script to a file, or split the command.").text().encode() + b"\n"

    def stop():
        os.write(2, said)
        os._exit(code)
    timer = threading.Timer(HARD_STOP, stop)
    timer.daemon = True
    timer.start()
    with contextlib.suppress(Exception):  # an error stream that is no file
        faulthandler.dump_traceback_later(HARD_STOP + 1, exit=True)
    try:
        yield
    finally:
        timer.cancel()
        faulthandler.cancel_dump_traceback_later()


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
    ap.add_argument("--failure-code", type=int, default=1, help="the exit code of a failure (default 1)")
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
            with hard_stop(a.refusal_code):
                judge_call(call, cfg)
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
        return a.failure_code
    return 0


if __name__ == "__main__":
    sys.exit(main())
