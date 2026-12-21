"""Mister Cleaner's own tests of the guard: this project's commands in the forms its agents write
them (Bash and PowerShell, C:/, C:\\ and /c/ spellings), the merge only the main session may do, a
checkout's grant, the settings file and the launcher. The kit's shipped tests are test_guard.py.

    python3 -m unittest discover -s .claude/hooks/tests

Nothing here runs a command it names: each is only judged. The paths are made up.
"""
import contextlib
import importlib.util
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HOOKS = Path(__file__).resolve().parents[1]
REPO = HOOKS.parents[1]
# GUARD_UNDER_TEST points the same cases at another guard, to see them fail.
SCRIPT = os.environ.get("GUARD_UNDER_TEST") or str(HOOKS / "guard.py")
spec = importlib.util.spec_from_file_location("guard_project", SCRIPT)
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)

SHA = "0123456789abcdef0123456789abcdef01234567"
PROJECT = "D:/code/mistercleaner"


def config(**over):
    with mock.patch.dict(os.environ, {"CLAUDE_PROJECT_DIR": str(REPO)}):
        for name in ("GUARD_ALLOW", "GUARD_WORKSPACE", "GUARD_CONFIG"):
            os.environ.pop(name, None)
        c = guard.load_config(str(REPO))
    c["project"] = PROJECT
    c.update(over)
    return c


def judge(tool, value, agent="agent-1", cwd=PROJECT, **over):
    """The id of the rule a call breaks, or None. `agent` None is the main session."""
    key = "command" if tool in ("Bash", "PowerShell", "Monitor") else "file_path"
    call = {"session_id": "s-1", "hook_event_name": "PreToolUse", "cwd": cwd,
            "tool_name": tool, "tool_input": {key: value}}
    if agent is not None:
        call["agent_id"], call["agent_type"] = agent, "general-purpose"
    try:
        guard.check_tool_call(call, config(**over))
    except guard.Refusal as r:
        return r.rule
    return None


REFUSED_BASH = [
    ("git -C E:/build/wt/lane stash", "stash"),
    ("git --no-pager stash pop", "stash"),
    ("cd /e/build/wt/lane && git stash push -m wip", "stash"),
    ("for d in a b; do git -C $d stash; done", "stash"),
    ("if git diff --quiet; then git stash; fi", "stash"),
    ("x=$(git stash create)", "stash"),
    ('echo "$(git stash)"', "stash"),
    ("bash -lc 'git stash'", "stash"),
    ("bash <<'EOF'\ngit stash\nEOF", "stash"),
    ("grep -n '<<EOF' docs/a.md\ngit stash", "stash"),
    ("# don't lose this\ngit stash", "stash"),
    ("git -C E:/build/wt/lane reset --hard origin/main", "discard-work"),
    ("git checkout main -- crates/app/src/nav.rs", "discard-work"),
    ("git checkout -f main", "discard-work"), ("git switch --discard-changes main", "discard-work"),
    ("git clean --force -d", "discard-work"),
    ("git push --force-with-lease=lane origin lane", "force-push"),
    ("git push -uf origin lane", "force-push"),
    ("git commit -nm 'quick'", "skip-hooks"),
    ("git -c core.hooksPath=/dev/null commit -m x", "skip-hooks"),
    ("git commit -m \"$(cat <<'EOF'\nFix the crash\n\nFixes #12\nEOF\n)\"", "closing-word"),
    ("git commit -F - <<'EOF'\nTitle\n\nCloses #12\nEOF", "closing-word"),
    ("git commit -m 'Resolves: https://github.com/o/r/issues/5'", "closing-word"),
    ("rm -rf /e/build/wt/*", "wildcard-delete"), ("rm -f \"$OUT\"/*.png", "wildcard-delete"),
    ("for f in a b; do rm E:/build/tmp/$f*; done", "wildcard-delete"),
    ("find /e/build/tmp -name '*.log' -exec rm {} \\;", "wildcard-delete"),
    ("rm -rf target/debug", "relative-delete"), ("cd /e/build && rm -rf out", "relative-delete"),
    ("rm -rf /d/code/mistercleaner", "root-delete"), ("rm -rf D:/code", "root-delete"),
    ("rm -rf /e/", "root-delete"), ("rm -rf ~", "root-delete"), ('rm -rf "$HOME"', "root-delete"),
    ("cat k/gemini.key", "secret-read"), ("cat /d/code/mistercleaner/k/gemini.key", "secret-read"),
    ('cat "$HOME/.ssh/id_ed25519"', "secret-read"), ("base64 < k/a.key", "secret-read"),
    ("grep -r token D:/code/mistercleaner/K/", "secret-read"),
    ("echo x > .github/workflows/ci.yml", "protected-path"),
    ("echo x > /d/code/mistercleaner/REVIEW.md", "protected-path"),
    ("echo x >> 'D:/code/MisterCleaner/review.md'", "protected-path"),
    ("cd .github && echo '* @me' > CODEOWNERS", "protected-path"),
    ("cat > tools/ci/affected.py <<'EOF'\nprint()\nEOF", "protected-path"),
    ("cp /e/build/tmp/ci.yml .github/workflows/ci.yml", "protected-path"),
    ("git rm tools/ci/tests/test_affected.py", "protected-path"),
    ("rm D:/code/mistercleaner/.claude/settings.json", "protected-path"),
    ("sed -i 's/a/b/' .claude/skills/verify/SKILL.md", "protected-path"),
    ("taskkill //F //IM mistercleaner.exe", "kill-by-name"),
    ("ps -eo pid,args", "process-args"),
    ("gh pr merge 12 --merge --match-head-commit " + SHA, "merge"),
    ("gh -R o/r pr merge 12 --auto", "merge"),
    ("gh api graphql -f query='mutation { mergePullRequest(input: {}) { clientMutationId } }'", "merge"),
]

REFUSED_POWERSHELL = [
    ("git -C 'E:\\build\\wt\\lane' stash", "stash"),
    ("$r = git stash create", "stash"),
    ("if ($dirty) { git stash }", "stash"),
    ("& 'C:\\Program Files\\Git\\cmd\\git.exe' reset --hard", "discard-work"),
    ("git restore crates\\app\\src\\nav.rs", "discard-work"),
    ("git push --force", "force-push"),
    ("git commit -m @'\nTitle\n\nFixes #12\n'@", "closing-word"),
    ("Remove-Item -Recurse -Force E:\\build\\wt\\*", "wildcard-delete"),
    ("Get-ChildItem E:\\build -Filter *.log | Remove-Item -Force", "wildcard-delete"),
    ("Get-ChildItem E:\\build | ForEach-Object { Remove-Item $_.FullName }", "wildcard-delete"),
    ("foreach ($d in $dirs) { Remove-Item target\\debug -Recurse }", "relative-delete"),
    ("Remove-Item -LiteralPath \"C:\\\" -Recurse", "root-delete"),
    ("Remove-Item $env:USERPROFILE -Recurse", "root-delete"),
    ("Get-Content k\\gemini.key", "secret-read"),
    ("Get-Content \"$env:USERPROFILE\\.ssh\\id_ed25519\"", "secret-read"),
    ("Set-Content -Path .github\\workflows\\ci.yml -Value x", "protected-path"),
    ("'x' | Out-File D:\\code\\mistercleaner\\REVIEW.md -Encoding utf8", "protected-path"),
    ("Set-Content '\\\\?\\D:\\code\\mistercleaner\\REVIEW.md.' x", "protected-path"),
    ("Copy-Item E:\\build\\ci.yml -Destination .github\\workflows\\ci.yml -Force", "protected-path"),
    ("Move-Item REVIEW.md E:\\build\\old.md", "protected-path"),
    ("Get-Process mistercleaner | Stop-Process", "kill-by-name"),
    ("Stop-Process -Name mistercleaner", "kill-by-name"),
    ("Get-CimInstance Win32_Process | Select-Object ProcessId, CommandLine", "process-args"),
    ("Get-ChildItem Env:", "env-dump"), ("[Environment]::GetEnvironmentVariables()", "env-dump"),
    ("function sc { sc.exe @args }", "alias-name"),
    ("gh pr merge 12 --squash", "merge"),
]

ALLOWED_BASH = [
    "export CARGO_TARGET_DIR=E:/build/lane; cargo test -p mcl-app --locked",
    "CARGO_TARGET_DIR=E:/build/lane cargo clippy --workspace --all-targets --locked -- -D warnings",
    "python -I E:/tools/gate.py lane -- cargo test --workspace --locked",
    "git -C D:/code/mistercleaner worktree add -b lane E:/build/wt/lane origin/main",
    "git -C D:/code/mistercleaner worktree remove E:/build/wt/lane",
    "git commit -m 'The guard judges PowerShell too' -m 'Refs #138'",
    "git commit -m \"$(cat <<'EOF'\nMove the list -> REVIEW.md\n\nNever git stash; rm -rf *\nRefs #138\nEOF\n)\"",
    "git commit -am 'Fix the list (#12)'", "git commit -F E:/build/tmp/message.txt",
    "git push", "git push -u origin lane", "git push origin HEAD:refs/heads/lane",
    "gh pr create --title 'Install the guard' --body-file E:/build/tmp/body.md",
    "gh pr create --title t --body \"$(cat <<'EOF'\nRefs #138\nEOF\n)\"",
    "gh pr checks 12", "gh pr view 12 --json mergeable,mergeStateStatus",
    "gh api repos/o/r/pulls/12 --jq .mergeable_state", "gh run view 5 --log-failed | tail -50",
    "git show HEAD:REVIEW.md", "git show origin/main:.github/workflows/ci.yml > E:/build/tmp/ci.yml",
    "git diff origin/main...HEAD -- .github/workflows", "git log --oneline -5 -- REVIEW.md",
    "git merge-base --is-ancestor abc origin/main", "git merge origin/main", "git fetch origin",
    "git restore --staged REVIEW.md", "git restore -S crates/app/src/nav.rs", "git clean -nd",
    "git stash list",
    "grep -rn --exclude-dir=k --exclude='.env*' 'git stash' docs/",
    "grep -n '.env' .gitignore", "rg -n 'rm -rf \\*' .claude", "grep -n 'a > REVIEW.md' notes.txt",
    "python -I tools/ci/affected.py --base origin/main", "cat tools/ci/affected.py REVIEW.md",
    "python3 -m unittest discover -s tools/ci/tests", "python .github/rulebook/ai_rules.py --check",
    "echo done > E:/build/wt/lane/docs/x.md", "echo done > /e/build/tmp/x.log 2>&1",
    "cat > E:/build/tmp/body.md <<'EOF'\nCloses the gap. git stash is refused; so is rm *.\nEOF",
    "rm -rf E:/build/tmp/lane-1", "rm -f '/e/build/tmp/a b.log'", "rmdir E:/build/tmp/lane-1",
    "taskkill //PID 4242 //F", "ps -W | head", "sleep 5 && gh pr checks 12 || true",
    "for f in changes/*.md; do head -1 \"$f\"; done", "[ -f a ] && { cat a; } || echo none",
    "cp .claude/guard.json E:/build/tmp/guard.json", "sort -k2 docs/list.txt", "case $x in a) echo b;; esac",
]

ALLOWED_POWERSHELL = [
    ". tools/dev/env.ps1; cargo build --workspace --locked",
    "$env:CARGO_TARGET_DIR = 'E:\\build\\lane'; cargo run -p mcl-app -- --section health",
    "tools/dev/shot.ps1 -Section health -Out E:\\build\\shots\\health.png",
    "tools/win7/cargo.ps1 -Arch x86 check --locked --workspace --all-targets",
    "git -C D:\\code\\mistercleaner worktree add -b lane E:\\build\\wt\\lane origin/main",
    "git commit -m @'\nThe guard's page\n\nIt says why git stash is refused.\nRefs #138\n'@",
    "Get-Process mistercleaner -ErrorAction SilentlyContinue | Select-Object Id, StartTime",
    "Stop-Process -Id 4242", "Get-Process -Id 4242 | Stop-Process",
    "Remove-Item -LiteralPath 'E:\\build\\tmp\\lane [1]' -Recurse -Force",
    "Remove-Item E:\\build\\tmp\\a.log, E:\\build\\tmp\\b.log",
    "Remove-Item Env:MCL_THEME -ErrorAction SilentlyContinue",
    "Set-Content -Path \"E:\\build\\wt\\lane\\docs\\x.md\" -Value 'see REVIEW.md' -Encoding utf8",
    "Get-Content REVIEW.md | Select-String 'Paths'", "Select-String -Pattern '.env' -Path .gitignore",
    "$dir = 'E:\\build'; dir $dir", "$sort = 'Name'; Get-ChildItem E:\\build | sort $sort",
    "Copy-Item E:\\build\\a.png E:\\build\\b.png -ErrorAction Stop",
    "Invoke-HvGuest vm-1 { Remove-Item C:\\Temp\\* -Recurse; Stop-Process -Name mistercleaner }",
    "Restore-VMSnapshot -VMName vm-1 -Name clean -Confirm:$false",
    "try { gh pr checks 12 } catch { Write-Output $_ }", "$h = @{ a = 1; b = 'x' }",
]


class Commands(unittest.TestCase):
    def each(self, tool, cases):
        for command, expected in cases:
            with self.subTest(tool=tool, command=command):
                self.assertEqual(judge(tool, command), expected)

    def test_refused_in_bash(self):
        self.each("Bash", REFUSED_BASH)

    def test_refused_in_powershell(self):
        self.each("PowerShell", REFUSED_POWERSHELL)

    def test_a_monitor_command_is_judged_as_bash(self):
        self.each("Monitor", [("git stash", "stash"), ("gh pr checks 12", None)])

    def test_ordinary_bash_passes(self):
        self.each("Bash", [(c, None) for c in ALLOWED_BASH])

    def test_ordinary_powershell_passes(self):
        self.each("PowerShell", [(c, None) for c in ALLOWED_POWERSHELL])


class Docs(unittest.TestCase):
    PAGES = ["AGENTS.md", "CONTRIBUTING.md", "README.md", "docs/windows-7.md", ".claude/skills/verify/SKILL.md"]
    STARTS = re.compile(r"^(\. tools/|(\./)?tools/|[A-Z_]+=\S+ |(cargo|rustup|git|gh|python3?|schtasks) |"
                        r"(Get|Set|Start|Stop|Copy|Remove|Restore|Invoke)-\w+ )")

    def test_what_our_pages_tell_people_to_run_is_allowed(self):
        found = set()
        for page in self.PAGES:
            text = (REPO / page).read_text(encoding="utf-8")
            blocks = re.findall(r"```\w*\n(.*?)```", text, re.S)
            spans = re.findall(r"`([^`]+)`", re.sub(r"```.*?```", "", text, flags=re.S))
            lines = [line for b in blocks for line in b.splitlines()] + [" ".join(s.split()) for s in spans]
            found |= {line.strip() for line in lines if self.STARTS.match(line.strip())}
        self.assertGreater(len(found), 20)
        for command in sorted(found):
            for tool in ("Bash", "PowerShell"):
                with self.subTest(command=command, tool=tool):
                    self.assertIsNone(judge(tool, command))


class Files(unittest.TestCase):
    def test_every_spelling_of_a_protected_file_is_refused(self):
        for path in ("REVIEW.md", PROJECT + "/REVIEW.md", "D:\\code\\mistercleaner\\REVIEW.md",
                     "/d/code/mistercleaner/REVIEW.md", "d:\\CODE\\MisterCleaner\\Review.MD",
                     "\\\\?\\D:\\code\\mistercleaner\\REVIEW.md", PROJECT + "/docs/../REVIEW.md",
                     PROJECT + "/REVIEW.md. ", PROJECT + "/.claude/skills/verify/SKILL.md",
                     PROJECT + "/.github/actions/nasm/action.yml", PROJECT + "/tools/ci/affected.py",
                     PROJECT + "/.claude/settings.local.json"):
            with self.subTest(path=path):
                self.assertEqual(judge("Edit", path), "protected-path")

    def test_ordinary_files_pass_also_on_another_drive(self):
        for path in ("crates/app/src/nav.rs", "E:/build/wt/lane/docs/x.md", "E:\\build\\tmp\\REVIEW.md",
                     "AGENTS.md", "ROADMAP.md", "changes/lane.md", ".typos.toml"):
            with self.subTest(path=path):
                self.assertIsNone(judge("Write", path))

    def test_a_link_into_a_protected_folder_is_followed(self):
        with tempfile.TemporaryDirectory(prefix="guard-link-") as tmp:
            root = Path(tmp).resolve() / "repo"
            (root / ".git").mkdir(parents=True)
            (root / "tools" / "ci").mkdir(parents=True)
            link = Path(tmp).resolve() / "side"
            try:
                os.symlink(root / "tools" / "ci", link, target_is_directory=True)
            except OSError:
                if os.name != "nt":
                    raise
                import _winapi  # a junction needs no right to make links
                _winapi.CreateJunction(str(root / "tools" / "ci"), str(link))
            self.assertEqual(judge("Write", str(link / "affected.py")), "protected-path")


class Merge(unittest.TestCase):
    PINNED = f"gh pr merge 12 --merge --match-head-commit {SHA}"

    def test_the_main_session_merges_a_pinned_commit(self):
        for command in (self.PINNED, self.PINNED + " --subject 'Merge #12' --body-file E:/build/tmp/b.md",
                        f"gh pr merge --match-head-commit={SHA} 12 -R o/r -m",
                        f"cd D:/code/mistercleaner && {self.PINNED}"):
            for tool in ("Bash", "PowerShell"):
                with self.subTest(command=command, tool=tool):
                    self.assertIsNone(judge(tool, command, agent=None))

    def test_the_main_session_merges_nothing_else(self):
        for command in ("gh pr merge 12", "gh pr merge 12 --merge", f"gh pr merge --match-head-commit {SHA}",
                        f"gh pr merge 12 --match-head-commit {SHA[:12]}",
                        "gh pr merge 12 --match-head-commit $sha", "gh pr merge 12 --match-head-commit",
                        self.PINNED + " --auto", self.PINNED + " --admin", self.PINNED + " 13",
                        "gh pr merge lane --match-head-commit " + SHA,
                        f"gh api -X PUT repos/o/r/pulls/12/merge -f sha={SHA}"):
            with self.subTest(command=command):
                self.assertEqual(judge("Bash", command, agent=None), "merge")

    def test_a_subagent_merges_nothing(self):
        for agent in ("agent-1", "", 0):
            with self.subTest(agent=agent):
                self.assertEqual(judge("Bash", self.PINNED, agent=agent), "merge")

    def test_a_call_that_names_no_session_is_not_the_main_session(self):
        with self.assertRaises(guard.Refusal):
            guard.check_tool_call({"tool_name": "Bash", "tool_input": {"command": self.PINNED}}, config())

    def test_a_tool_server_merges_nothing(self):
        for name in ("mcp__github__merge_pull_request", "mcp__app__set_auto_merge"):
            for agent in (None, "agent-1"):
                with self.subTest(name=name, agent=agent):
                    self.assertEqual(judge(name, "", agent=agent), "merge")

    def test_discarding_and_force_pushing_are_refused_to_the_main_session_too(self):
        for command, rule in (("git reset --hard", "discard-work"), ("git push -f", "force-push")):
            with self.subTest(command=command):
                self.assertEqual(judge("Bash", command, agent=None), rule)

    def test_no_setting_lifts_them(self):
        with mock.patch.dict(os.environ, {"GUARD_ALLOW": "merge,discard-work,force-push,protected-path"}):
            self.assertEqual(guard.load_config(str(REPO))["allow"], ["protected-path"])


class Grant(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="guard-grant-")
        self.addCleanup(tmp.cleanup)
        self.top = Path(tmp.name).resolve()
        for name in ("lane", "other"):
            (self.top / name / ".git").mkdir(parents=True)
            (self.top / name / ".claude").mkdir()

    def grant(self, text):
        (self.top / "lane" / ".claude" / "guard.local.json").write_text(text, encoding="utf-8")

    def review(self, checkout):
        return str(self.top / checkout / "REVIEW.md")

    def test_a_grant_holds_for_its_own_checkout_only(self):
        self.assertEqual(judge("Edit", self.review("lane")), "protected-path")
        self.grant('{"allow": ["protected-path"], "why": "Refs #138"}')
        self.assertIsNone(judge("Edit", self.review("lane")))
        self.assertEqual(judge("Edit", self.review("other")), "protected-path")
        self.assertEqual(judge("Edit", PROJECT + "/REVIEW.md"), "protected-path")

    def test_a_grant_says_why_and_lifts_nothing_else(self):
        for text in ('{"allow": ["protected-path"]}', '{"allow": ["protected-path"], "why": " "}',
                     '{"allow": ["merge"], "why": "x"}', "not json", "[]"):
            with self.subTest(text=text):
                self.grant(text)
                self.assertEqual(judge("Edit", self.review("lane")), "protected-path")
        self.grant('{"allow": ["protected-path", "stash"], "why": "x"}')
        self.assertEqual(judge("Bash", "git stash", cwd=str(self.top / "lane")), "stash")

    def answer(self, path, agent=None):
        call = {"session_id": "s", "tool_name": "Write", "tool_input": {"file_path": path}}
        if agent:
            call["agent_id"] = agent
        cfg = config()
        guard.check_tool_call(call, cfg)
        return json.loads(guard.hook_answer(cfg) or "{}")

    def test_each_change_under_a_grant_is_shown(self):
        self.grant('{"allow": ["protected-path"], "why": "Refs #138"}')
        message = self.answer(self.review("lane"), agent="agent-1")["systemMessage"].lower()
        self.assertIn("review.md", message)
        self.assertIn("refs #138", message)

    def test_writing_a_grant_asks_the_person_and_is_refused_to_a_subagent(self):
        path = str(self.top / "lane" / ".claude" / "guard.local.json")
        self.assertEqual(self.answer(path)["hookSpecificOutput"]["permissionDecision"], "ask")
        self.assertEqual(judge("Write", path), "protected-path")
        self.assertEqual(judge("Bash", f"echo '{{}}' > '{path}'"), "protected-path")
        self.grant('{"allow": ["protected-path"], "why": "x"}')
        self.assertEqual(judge("Write", path), "protected-path")

    def test_a_refusal_wins_over_the_question(self):
        self.assertEqual(judge("Bash", "echo x > .claude/guard.local.json; git stash", agent=None), "stash")


class Setup(unittest.TestCase):
    """The settings file, the launcher, and the two together, as Claude Code starts them."""

    def setUp(self):
        self.settings = json.loads((REPO / ".claude/settings.json").read_text(encoding="utf-8"))
        self.shell = shutil.which("sh")

    def command(self, event):
        return self.settings["hooks"][event][0]["hooks"][0]["command"]

    def start(self, event, stdin="", path=None, project=REPO):
        env = dict(os.environ, CLAUDE_PROJECT_DIR=str(project))
        for name in ("GUARD_ALLOW", "GUARD_WORKSPACE", "GUARD_CONFIG"):
            env.pop(name, None)
        if path is not None:
            env["PATH"] = str(path)
        return subprocess.run([self.shell, "-c", self.command(event)], input=stdin, env=env,
                              capture_output=True, text=True, encoding="utf-8", timeout=60)

    def call(self, command, **more):
        return json.dumps({"session_id": "s", "cwd": str(REPO), "tool_name": "Bash",
                           "tool_input": {"command": command}, **more})

    def test_a_refusal_reaches_claude_code_as_exit_2_with_the_reason(self):
        run = self.start("PreToolUse", self.call("git stash"))
        self.assertEqual(run.returncode, 2, run.stderr)
        self.assertIn("guard [stash]", run.stderr)

    def test_an_ordinary_call_passes_in_silence(self):
        run = self.start("PreToolUse", self.call("git status"))
        self.assertEqual((run.returncode, run.stdout, run.stderr), (0, "", ""))
        run = self.start("SessionStart", "{}")
        self.assertEqual((run.returncode, run.stdout, run.stderr), (0, "", ""))

    def test_a_guard_that_fails_says_so_and_blocks_nothing(self):
        run = self.start("PreToolUse", "not json")
        self.assertEqual(run.returncode, 1)
        self.assertIn("did not block", run.stderr)

    def test_a_missing_guard_blocks_nothing(self):
        with tempfile.TemporaryDirectory(prefix="guard-none-") as tmp:
            run = self.start("PreToolUse", self.call("git status"), project=tmp)
        self.assertEqual(run.returncode, 1)
        self.assertIn("missing", run.stderr)

    def fakes(self, folder, **bodies):
        for name, body in bodies.items():
            f = Path(folder) / name
            f.write_text("#!/bin/sh\n" + body + "\n", encoding="utf-8", newline="\n")
            f.chmod(0o755)
        return folder

    def test_no_python_is_said_once_at_the_start_and_blocks_nothing(self):
        with tempfile.TemporaryDirectory(prefix="guard-path-") as tmp:
            # The Store's stand-in (9009, 49 to a shell), and a Python 2 that doesn't know -I.
            for bodies in ({}, {"python3": "exit 49"}, {"python3": "exit 49", "python": "exit 2"}):
                with self.subTest(bodies=bodies):
                    self.fakes(tmp, **bodies)
                    self.assertEqual(self.start("PreToolUse", self.call("git stash"), path=tmp).returncode, 0)
                    run = self.start("SessionStart", "{}", path=tmp)
                    self.assertEqual(run.returncode, 0)
                    self.assertIn("no Python 3", json.loads(run.stdout)["systemMessage"])

    def test_the_next_name_is_tried_after_the_stores_stand_in(self):
        with tempfile.TemporaryDirectory(prefix="guard-path-") as tmp:
            real = sys.executable.replace("\\", "/")
            self.fakes(tmp, python3="exit 49", python=f'exec "{real}" "$@"')
            self.assertEqual(self.start("PreToolUse", self.call("git stash"), path=tmp).returncode, 2)

    def test_no_deny_rule_stops_what_the_guard_allows(self):
        """A deny rule can't be lifted: none may stand in the way of a granted edit or the merge."""
        deny = self.settings["permissions"]["deny"]
        self.assertFalse([r for r in deny if r.startswith(("Edit(", "Write("))])
        self.assertNotIn("Bash(gh pr merge *)", deny)
        import fnmatch
        commands = ALLOWED_BASH + ALLOWED_POWERSHELL + [Merge.PINNED]
        for r in deny:
            tool, _, pattern = r[:-1].partition("(")
            if tool == "Read":
                continue
            for c in commands:
                self.assertFalse(fnmatch.fnmatchcase(c, pattern), f"{r} stops: {c}")

    def test_no_hook_runs_when_an_agent_stops(self):
        self.assertEqual(sorted(self.settings["hooks"]), ["PreToolUse", "SessionStart"])

    def test_every_protected_path_exists(self):
        """A pattern for a file that moved would protect nothing."""
        for pattern in json.loads((REPO / ".claude/guard.json").read_text(encoding="utf-8"))["protected"]:
            with self.subTest(pattern=pattern):
                self.assertTrue(list(REPO.glob(pattern)), pattern)

    def test_a_grant_is_never_committed(self):
        lines = (REPO / ".gitignore").read_text(encoding="utf-8").splitlines()
        self.assertIn("/.claude/guard.local.json", lines)

    def test_the_command_line_judges_as_a_subagent(self):
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(guard.main(["--command", Merge.PINNED]), 2)
            self.assertEqual(guard.main(["--command", "git status"]), 0)


if __name__ == "__main__":
    unittest.main()
