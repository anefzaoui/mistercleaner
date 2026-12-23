"""Tests for kit/hooks/guard.py: every real incident is refused, and ordinary work is not.

A guard that blocks real work gets turned off, so the allowed cases matter as much as the refused ones.
Run: python3 kit/tests/test_guard.py
"""
import importlib.util
import io
import json
import os
import sys
import tempfile
import unittest
from contextlib import redirect_stderr
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("guard", os.path.join(HERE, "..", "guard.py"))
guard = importlib.util.module_from_spec(spec)
spec.loader.exec_module(guard)

ROOT = tempfile.mkdtemp(prefix="guard-test-")
WS = os.path.join(ROOT, "work").replace("\\", "/")
PROJECT = os.path.join(ROOT, "project").replace("\\", "/")
RUN = WS + "/run-notes"  # a notes folder inside the checkout, not its checklist
for folder in (WS + "/.git", PROJECT + "/.git", RUN):
    os.makedirs(folder, exist_ok=True)


def cfg(**over):
    c = {"workspace": WS, "protected": list(guard.DEFAULT_PROTECTED),
         "secrets": list(guard.DEFAULT_SECRETS), "allow": [], "project": PROJECT}
    c.update(over)
    return c


def rule(command, **over):
    """The id of the rule a command breaks, or None."""
    try:
        guard.check_command(command, cfg(**over), WS)
    except guard.Refusal as r:
        return r.rule
    return None


class Refused(unittest.TestCase):
    cases = [
        ("git stash", "stash"), ("git stash pop", "stash"), ("git -C /x/y stash apply", "stash"),
        ("git reset --hard origin/main", "discard-work"), ("git clean -fdx", "discard-work"),
        ("git checkout -- .", "discard-work"), ("git checkout .", "discard-work"),
        ("git restore src/a.rs", "discard-work"),
        ("git push --force origin main", "force-push"), ("git push -f", "force-push"),
        ("git push origin +main", "force-push"), ("git push --force-with-lease", "force-push"),
        ("git commit --no-verify -m x", "skip-hooks"),
        ('git commit -m "Fix the crash (Fixes #12)"', "closing-word"),
        ('gh pr create --title t --body "Closes #4"', "closing-word"),
        ("gh pr merge 12 --squash", "merge"),
        ("gh api -X PUT repos/o/r/pulls/3/merge -f merge_method=squash", "merge"),
        ("env", "env-dump"), ("printenv", "env-dump"), ("export -p", "env-dump"),
        ("declare -x", "env-dump"), ("set", "env-dump"), ("Get-ChildItem env:", "env-dump"),
        ("gci env: | sort Name", "env-dump"),
        ("ps aux | grep node", "process-args"), ("ps -ef", "process-args"),
        ("Get-CimInstance Win32_Process | select ProcessId, CommandLine", "process-args"),
        ("pkill -f server.py", "kill-by-name"), ("taskkill /IM node.exe /F", "kill-by-name"),
        ("Stop-Process -Name brave", "kill-by-name"),
        ("rm o*.bin h*.txt", "wildcard-delete"),  # a real cleanup that ran in the owner's checkout
        ("rm -rf build", "relative-delete"), ("Remove-Item -Recurse tmp", "relative-delete"),
        ("find /tmp/x -name '*.log' -delete", "wildcard-delete"),
        ("ls | xargs rm", "wildcard-delete"),
        ("rm -rf /etc/other", "outside-workspace"),
        ("function cli { & mdm.exe @args }", "alias-name"),  # ran Clear-Item instead
        ("python3 -m http.server --bind 0.0.0.0 8000", "public-bind"),
        ("node server.js --host 0.0.0.0", "public-bind"),
        ("cat .env", "secret-read"), ("cat ~/.ssh/id_ed25519", "secret-read"),
        ("echo x > tests/acceptance/login.spec.ts", "protected-path"),
        ("sed -i s/a/b/ scripts/check.sh", "protected-path"),
        ("bash -c 'git stash pop'", "stash"),
        ("powershell -Command \"git reset --hard\"", "discard-work"),
        ("cd /x && git stash", "stash"),
        ("FOO=1 git push -f", "force-push"),
        ("$cli = Join-Path $root 'mdm.exe'; cli --version", "alias-name"),  # the 11-28 incident
        ("cat k/.env.local", "secret-read"),
        ("Remove-Item -Recurse -Force target\\debug\\incremental", "relative-delete"),
        ("Remove-Item -Path C:\\Windows\\Temp\\x -ErrorAction SilentlyContinue", "outside-workspace"),
        ("Get-ChildItem C:\\out\\; git stash", "stash"),  # the backslash once hid the next command
        ("cd D:\\work\\ && git reset --hard", "discard-work"),
        ("echo 'a > b' > scripts/check.sh", "protected-path"),
        ('echo x >> "scripts/check.sh"', "protected-path"),
    ]

    def test_each_case_is_refused_by_its_rule(self):
        for command, expected in self.cases:
            with self.subTest(command=command):
                self.assertEqual(rule(command), expected)


class Allowed(unittest.TestCase):
    cases = [
        "git status", "git stash list", "git commit -m 'Refs #12: fix the crash'",
        "git restore --staged src/a.rs", "git checkout -b feature", "git checkout main",
        "git push origin feature", "git log --oneline -5", "git reset --soft HEAD~1",
        "gh pr view 12", "gh pr create --title t --body-file " + WS + "/body.md",
        "grep -rn 'git stash' docs/",  # text about a rule is not the act
        "echo 'never run: rm -rf *'",
        "rm -rf " + WS + "/run-1", "rm " + WS + "/out.txt",
        "ps -eo pid,comm", "printenv HOME", "export PATH=$PATH:/x", "set -euo pipefail",
        "python3 -m http.server --bind 127.0.0.1 8000",
        "cat README.md", "cat " + WS + "/notes.md",
        "echo hi > " + WS + "/out.txt", "echo hi > /dev/null", "cmd 2>&1",
        "function Invoke-Cli { & mdm.exe @args }",
        "cat <<'EOF' > " + WS + "/x.md\nrm -rf *\ngit stash\nEOF",
        "Get-Content " + WS + "/log.txt -Tail 20",
        "env FOO=1 python3 x.py",
        "Remove-Item -Recurse $out", "rm -rf \"$RUN_DIR/x\"",  # unknown until expanded
        "$h = 'C:/tools/send.ps1'; & $h -Tab 1",  # a variable called with & runs its value
        "pkill -P 16139", "Remove-Item Env:MDM_TOKEN -ErrorAction SilentlyContinue",
        "Remove-Item -LiteralPath '" + WS + "/a.lock' -Recurse -Force -ErrorAction SilentlyContinue",
        "if (x) { Remove-Item " + WS.replace("/", "\\") + "\\b.log }", "gh pr comment 5 --body 'this closes #4 once merged'",
        "awk 'NR>75' " + WS + "/a.log", "grep -o '<dt>[^<]*</dt>' " + WS + "/a.html",  # a > in quotes
        "Select-String -Path a.md -Pattern '^(<<<<<<<|=======|>>>>>>>)'",
        "cat >> " + RUN + "/REVIEW.md <<'EOF'\nnotes\nEOF",  # a notes file, not the checklist
    ]

    def test_ordinary_work_passes(self):
        for command in self.cases:
            with self.subTest(command=command):
                self.assertIsNone(rule(command))

    def test_allow_list_lets_a_role_do_its_act(self):
        self.assertIsNone(rule("gh pr merge 12 --squash", allow=["merge"]))

    def test_no_workspace_means_no_workspace_rule(self):
        self.assertIsNone(rule("rm -rf /var/tmp/run-7", workspace=None))


class HookMode(unittest.TestCase):
    def run_hook(self, call):
        stdin = io.StringIO(json.dumps(call))
        err = io.StringIO()
        with mock.patch.object(sys, "stdin", stdin), redirect_stderr(err), \
                mock.patch.dict(os.environ, {"CLAUDE_PROJECT_DIR": PROJECT, "GUARD_WORKSPACE": WS}):
            code = guard.main(["--hook"])
        return code, err.getvalue()

    def test_refusal_exits_2_with_reason_and_alternative(self):
        code, err = self.run_hook({"tool_name": "Bash", "tool_input": {"command": "git stash"}})
        self.assertEqual(code, 2)
        self.assertIn("[stash]", err)
        self.assertIn("Instead:", err)

    def test_edit_of_a_frozen_test_is_refused(self):
        code, err = self.run_hook({"tool_name": "Edit", "tool_input": {
            "file_path": PROJECT + "/tests/acceptance/a.test.js"}})
        self.assertEqual(code, 2)
        self.assertIn("[protected-path]", err)

    def test_write_outside_workspace_is_refused(self):
        code, _ = self.run_hook({"tool_name": "Write", "tool_input": {"file_path": ROOT + "/elsewhere.txt"}})
        self.assertEqual(code, 2)

    def test_write_inside_workspace_passes(self):
        code, _ = self.run_hook({"tool_name": "Write", "tool_input": {"file_path": WS + "/a.txt"}})
        self.assertEqual(code, 0)

    def test_read_of_a_secret_is_refused(self):
        code, _ = self.run_hook({"tool_name": "Read", "tool_input": {"file_path": PROJECT + "/.env"}})
        self.assertEqual(code, 2)

    def test_bad_input_is_exit_1_not_a_silent_pass(self):
        err = io.StringIO()
        with mock.patch.object(sys, "stdin", io.StringIO("not json")), redirect_stderr(err):
            self.assertEqual(guard.main(["--hook"]), 1)


if __name__ == "__main__":
    unittest.main()
