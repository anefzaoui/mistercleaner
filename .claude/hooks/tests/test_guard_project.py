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
import time
import unittest
from concurrent.futures import ThreadPoolExecutor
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
TERMINAL = "mcp__terminal__run_in_terminal"
OURS = "anefzaoui/mistercleaner"
PINNED = f"gh pr merge 12 --merge --match-head-commit {SHA} -R {OURS}"


def config(**over):
    with mock.patch.dict(os.environ, {"CLAUDE_PROJECT_DIR": str(REPO)}):
        for name in ("GUARD_ALLOW", "GUARD_WORKSPACE", "GUARD_CONFIG"):
            os.environ.pop(name, None)
        c = guard.load_config(str(REPO))
    c["project"] = PROJECT
    c.update(over)
    return c


@contextlib.contextmanager
def system(windows):
    """Judge as on Windows, or as on Linux and macOS, whatever this machine is."""
    with mock.patch.object(guard, "WINDOWS", windows, create=True), \
            mock.patch.object(guard, "HOME", "C:\\home\\me" if windows else "/srv/me"):
        forget()
        yield
    forget()


def forget():
    """The guard remembers paths for the one call it lives for; the tests change the system."""
    for name in ("candidates", "checkout_above", "resolved"):
        if hasattr(guard, name):
            getattr(guard, name).cache_clear()


def judge(tool, value, agent="agent-1", cwd=PROJECT, **over):
    """The id of the rule a call breaks, or None. `agent` None is the main session."""
    key = "command" if tool in ("Bash", "PowerShell", "Monitor", TERMINAL) else "file_path"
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
    ("git reset --merge", "discard-work"), ("git reset -q --merge ORIG_HEAD", "discard-work"),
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
    ("grep -n --exclude x token .env", "secret-read"), ("grep -e token k/a.key", "secret-read"),
    ("grep -A 3 token .env", "secret-read"), ("sed -ne 1p .env", "secret-read"),
    ("grep -f .env docs/a.md", "secret-read"),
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
    (PINNED, "merge"),
    ("echo 12 | xargs gh pr merge --merge", "merge"), ("xargs -n 1 git stash apply < list.txt", "stash"),
    ("echo 'gh pr merge 12 --merge' | sh", "merge"), ("printf 'git stash\\n' | bash -s", "stash"),
    ("cat <<'EOF' | bash\ngit stash\nEOF", "stash"), ("bash <<< 'git stash'", "stash"),
    ("sudo -u me gh pr merge 12", "merge"), ("env -u GH_TOKEN gh pr merge 12", "merge"),
    ("timeout -k 5 60 gh pr merge 12", "merge"), ("start '' gh pr merge 12", "merge"),
    ("cmd //c start /b gh pr merge 12", "merge"), ("winpty gh pr merge 12", "merge"),
    ("stdbuf -oL gh pr merge 12", "merge"), ("stdbuf -o L gh pr merge 12", "merge"),
    ("powershell 'gh pr merge 12'", "merge"), ("powershell -ep Bypass gh pr merge 12", "merge"),
    ("find . -name x -exec sh -c 'git stash' \\;", "stash"),
    ("env -u HOME", "env-dump"),
    ("git push --mirror origin", "force-push"),
    ("git checkout HEAD crates/a.rs", "discard-work"), ("git checkout main REVIEW.md", "discard-work"),
    ("git checkout ./", "discard-work"), ("git checkout :/", "discard-work"),
    ("git checkout '*.rs'", "discard-work"), ("git checkout -q HEAD~1 docs", "discard-work"),
    ("rm -rf D:/code/mistercleaner/.claude", "protected-path"),
    ("rm -rf /d/code/mistercleaner/.github/", "protected-path"),
    ("rm -rf D:/code/mistercleaner/.git", "root-delete"), ("mv .git E:/build/git", "root-delete"),
    ("mv .github E:/build/x", "protected-path"), ("cp -r E:/build/x/. .github", "protected-path"),
    ("cp -r E:/build/x/* .github/", "protected-path"), ("cp -rT E:/build/x .github", "protected-path"),
    ("cp -r E:/build/ci tools/", "protected-path"), ("cp -r E:/build/.github .", "protected-path"),
    ("mv E:/build/ci tools/", "protected-path"), ("mv tools E:/build/x", "protected-path"),
    ("rm -rf D:/code/mistercleaner/tools", "protected-path"),
    # A word that is another option's value lifts nothing.
    ("gh pr merge 12 --merge --subject -h", "merge"), ("gh pr merge 12 --merge -t --help", "merge"),
    ("gh pr merge 12 --merge --help", "merge"), ("gh pr merge -b -h 12", "merge"),
    ("gh pr --merge=true merge 12", "merge"), ("gh pr -t x merge 12", "merge"),
    ("gh api -X GET -X PUT repos/o/r/pulls/12/merge", "merge"),
    ("gh api -H -X=GET -X PUT repos/o/r/pulls/12/merge", "merge"),
    ("gh api repos/o/r/merges -f base=main -q --method=GET", "merge"),
    ("env -u --help", "env-dump"), ("env -u --version", "env-dump"),
    ("git clean -f -e -n", "discard-work"), ("git clean -fd --exclude -n", "discard-work"),
    ("git clean -f -- -n", "discard-work"), ("git restore -- --staged", "discard-work"),
    ("git restore -s --staged a.rs", "discard-work"), ("pkill node -p", "kill-by-name"),
    ("git checkout --ours crates/a.rs", "discard-work"),
    ("cp E:/build/REVIEW.md .", "protected-path"), ("git mv .github old", "protected-path"),
    ("git rm -r tools", "protected-path"),
    ("gh -R o/r pr merge 12 --auto", "merge"),
    ("gh api graphql -f query='mutation { mergePullRequest(input: {}) { clientMutationId } }'", "merge"),
    # A quote or a bracket in a comment, a here-document or an escape opens and closes nothing.
    ("echo $(date # don't\n)\ngit stash", "stash"), ("echo \"$(date # don't )\n)\"; git stash", "stash"),
    ("echo $(date # :)\ngit stash )", "stash"), ("cat <(date # it's\n); git stash; echo 'a'", "stash"),
    ("gh pr create -t t --body \"$(cat <<'EOF'\nIt doesn't matter :(\nEOF\n)\"; git stash", "stash"),
    ("x=$(cat <<EOF\n5\" wide\nEOF\n)\ngit stash", "stash"), ("echo $(echo don\\'t); git stash; echo 'a'", "stash"),
    ("echo \"$(echo \"it's\")\"; git stash", "stash"), ("echo $(echo $# ${#x} ${x#'}'}); git stash", "stash"),
    ("echo \"${x:-\"it's\"}\"; git stash; echo 'a'", "stash"), ("echo $'don\\'t'; git stash; echo 'a'", "stash"),
    ("cat <<EOF\nIt's $(git stash)\nEOF", "stash"), ("cat <<-EOF\n\t5\" `git stash`\n\tEOF", "stash"),
    ("echo \"$(cat <<EOF\n$(git stash)\nEOF\n)\"", "stash"), ("cat <<\\EOF\ndon't\nEOF\ngit stash; echo 'a'", "stash"),
    ("cat <<'END OF'\ndon't\nEND OF\ngit stash; echo 'a'", "stash"), ("cat <<}E\n5\"\n}E\ngit stash; echo '\"'", "stash"),
    ("cat <<EOF\nIt's `date # )\ngit stash`\nEOF'\n", "stash"),
    ("(( x << y ))\ngit stash", "stash"), ("echo $(( x << y ))\ngit stash", "stash"),
    # Inside $(...), a line that begins with the marker and holds a ) ends the text; the rest of it runs.
    ("echo \"$(cat <<'EOF'\ndon't\nEOF)\"; git stash; echo 'a'", "stash"),
    ("echo $(cat <<'EOF'\na\nEOF git stash)\nEOF\n)", "stash"), ("echo $(cat <<'EOF'\na\nEOF)\ngit stash\nEOF\n)", "stash"),
    ("cat <<EOF\n$(cat <<'E'\na\nE git stash)\nEOF", "stash"), ("(cat <<'EOF'\na\nEOF)\ngit stash", "stash"),
    ("coproc git stash", "stash"), ("coproc S { git stash; }", "stash"),
    ("{ echo a; }#b; git stash; }", "stash"), ("echo a#b; git stash", "stash"), ("echo $#; git stash", "stash"),
    ("echo `echo \\`date\\` 'a'`; git stash", "stash"),
    # Nothing closes it: all of it is judged, to its last character.
    ("echo $(date; git stash", "stash"), ("echo 'a; git stash", "stash"), ("echo \"a; git stash", "stash"),
    ("echo \"$(date; git stash\"", "stash"), ("echo ${x; git stash", "stash"), ("echo `date; git stash", "stash"),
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
    # A block that runs on this machine, and what follows a block that doesn't.
    ("$r = Invoke-Command -ScriptBlock { git stash }", "stash"),
    ("$r = Invoke-Command -VMName vm-1 { Get-Date }; git stash", "stash"),
    # A block in a variable that may also run here, or a machine that isn't in sight.
    ("$sb = { git stash }; & $sb", "stash"), ("$sb = { git stash }", "stash"),
    ("$sb = { git stash }; Invoke-Command -ScriptBlock $sb", "stash"),
    ("$sb = { git stash }; Invoke-Command -VMName vm-1 -ScriptBlock $sb; & $sb", "stash"),
    ("$sb = { git stash }; Invoke-Command -VMName vm-1 -ScriptBlock $sb; Start-Job $sb", "stash"),
    ("$(; $sb = { git stash }; icm -VMName vm-1 $sb ); & $sb", "stash"),
    ("$sb = { Get-Date }; Invoke-Command -VMName vm-1 -ScriptBlock $sb; git stash", "stash"),
    ("Invoke-Command @p -ScriptBlock { git stash }", "stash"),
    # What is in brackets runs here, and so does a block that is called at once.
    ("Invoke-Command -VMName vm-1 -Credential (Stop-Process -Name mistercleaner) -ScriptBlock { Get-Date }",
     "kill-by-name"),
    ("Invoke-Command -VMName vm-1 -Credential (& { git stash }) { Get-Date }", "stash"),
    ("Invoke-Command -Session (Get-It ($x = git stash)) { Get-Date }", "stash"),
    ("Invoke-Command -Session (Get-It) { Get-Date }; git stash", "stash"),
    ("Invoke-Command -ScriptBlock { git stash } -ArgumentList (Get-It)", "stash"),
    ("(Invoke-Command -VMName vm-1 { Get-Date }); git stash", "stash"),
    ("$sb = { git stash }.Invoke(); Invoke-Command -VMName vm-1 $sb", "stash"),
    ("$sb = { git stash } .Invoke(); Invoke-Command -VMName vm-1 $sb", "stash"),
    ("$sb = { git stash } | ForEach-Object { & $_ }; Invoke-Command -VMName vm-1 $sb", "stash"),
    ("Invoke-Command -VMName vm-1 { git stash }.Invoke()", "stash"),
    ("$p = @{ ScriptBlock = $x }; Invoke-Command @p -ScriptBlock { git stash }", "stash"),
    ("$p = @{ VMName = 'vm-1' }; $p.Remove('VMName'); Invoke-Command @p -ScriptBlock { git stash }", "stash"),
    # A quote or a bracket in a comment, a string or a here-string opens and closes nothing.
    ("Invoke-Command -VMName vm-1 -Credential (Get-It v) { # don't wait\n Get-Date\n}\ngit stash", "stash"),
    ("Invoke-Command -VMName vm-1 { # don't wait\n Get-Date\n}\ngit stash", "stash"),
    ("Invoke-Command -VMName vm-1 { Get-Date # }\n}\ngit stash # isn't", "stash"),
    ("$sb = { # don't wait\n Get-Date\n}\nInvoke-Command -VMName vm-1 $sb\ngit stash", "stash"),
    ("Invoke-Command -VMName vm-1 { <# don't\n wait #> Get-Date }\ngit stash", "stash"),
    ("Invoke-Command -VMName vm-1 -Credential (Get-It <# it's ( #> v) { Get-Date }; git stash", "stash"),
    ("Invoke-Command -VMName vm-1 { Set-It @'\ndon't # {\n'@\n}\ngit stash", "stash"),
    ("Invoke-Command -VMName vm-1 { Set-It @\"\n5\" # {\n\"@\n}\ngit stash", "stash"),
    ("Invoke-Command -VMName vm-1 { Write-Output don`'t `\" }\ngit stash", "stash"),
    ("Invoke-Command -VMName vm-1 { $x = 1# don't\n}\ngit stash", "stash"),
    ("Invoke-Command -VMName vm-1 { \"$(Get-It \"it's\")\" }; git stash", "stash"),
    ("Write-Output $(Get-It # don't )\n); git stash", "stash"), ("$x = 1# don't\ngit stash", "stash"),
    ("$x = 1# don't\nWrite-Output a<#b C# -a#\ngit stash; $x = 1# don't", "stash"),
    ("Write-Output a<#b#>c; git stash", "stash"), ("Write-Output ${it's}; git stash", "stash"),
    ("Write-Output \u201cit's\u201d 'a'; git stash", "stash"),
    # Nothing closes it: all of it is judged, to its last character.
    ("icm -VMName vm-1 (Get-It # it's v\n); git stash", "stash"), ("icm -VMName vm-1 (Get-It v; git stash", "stash"),
    ("Invoke-Command -VMName vm-1 { git stash", "stash"), ("$sb = { Get-Date; icm -VMName v $sb; git stash", "stash"),
    ("Invoke-Command -VMName vm-1 { Write-Output 'a }; git stash", "stash"),
    ("Write-Output 'a; git stash", "stash"), ("Write-Output \"a; git stash", "stash"),
    ("Write-Output @'\na; git stash", "stash"), ("Write-Output @(1; git stash", "stash"),
    ("Write-Output @\"\n5\" $(git stash)\n\"@", "stash"), ("Write-Output @\"\n$(Get-It \"it's\") $(git stash)\n\"@", "stash"),
    # A table that names a machine only in a comment or a string, or is itself a comment.
    ("$p = @{ # VMName = 'vm-1'\n}\nInvoke-Command @p -ScriptBlock { git stash }", "stash"),
    ("$p = @{ ArgumentList = 'a; VMName = b' }\nInvoke-Command @p -ScriptBlock { git stash }", "stash"),
    ("Invoke-Command @p -ScriptBlock { git stash }; $p = @{ VMName = 'vm-1' }", "stash"),
    ("# $p = @{ VMName = 'vm-1' }\nInvoke-Command @p -ScriptBlock { git stash }", "stash"),
    ("Invoke-Command -VMName vm-1 { git stash } <# now #>.Invoke()", "stash"),
    ("$r = ForEach-Object { Remove-Item C:\\Temp\\* }", "wildcard-delete"),
    ("gh pr merge 12 --squash", "merge"),
    ("Start-Process gh -ArgumentList 'pr','merge','12'", "merge"),
    ("Start-Process gh -ArgumentList @('pr', 'merge', '12') -NoNewWindow -Wait", "merge"),
    ("Start-Process -FilePath gh.exe -ArgumentList 'pr merge 12'", "merge"),
    ("powershell \"gh pr merge 12\"", "merge"), ("'git stash' | iex", "stash"),
    ("powershell -EncodedCommand ZwBpAHQAIABzAHQAYQBzAGgA", "stash"),
    ("Get-Content ~\\.ssh\\id_ed25519", "secret-read"),
    ("Remove-Item -Recurse -Force .github", "relative-delete"),
    ("Remove-Item D:\\code\\mistercleaner\\.github -Recurse", "protected-path"),
    ("Move-Item .claude E:\\build\\x", "protected-path"), ("Rename-Item .github old", "protected-path"),
    ("Copy-Item E:\\build\\x\\* .github -Recurse -Force", "protected-path"),
    ("Copy-Item E:\\build\\ci tools -Recurse", "protected-path"),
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
    "git reset --keep HEAD~1", "git reset --mixed HEAD~1",
    "git restore --staged REVIEW.md", "git restore -S crates/app/src/nav.rs", "git clean -nd",
    "git stash list",
    "grep -rn --exclude-dir=k --exclude='.env*' 'git stash' docs/",
    "grep -rn 'fn clean' . --exclude-dir k --exclude .env", "grep -rn --exclude-dir k -A 3 clean crates",
    "grep -n -e .env .gitignore", "grep -rne .env docs", "rg -n clean -g .env --glob k/ crates",
    "grep -n '.env' .gitignore", "rg -n 'rm -rf \\*' .claude", "grep -n 'a > REVIEW.md' notes.txt",
    "python -I tools/ci/affected.py --base origin/main", "cat tools/ci/affected.py REVIEW.md",
    "python3 -m unittest discover -s tools/ci/tests", "python .github/rulebook/ai_rules.py --check",
    "echo done > E:/build/wt/lane/docs/x.md", "echo done > /e/build/tmp/x.log 2>&1",
    "cat > E:/build/tmp/body.md <<'EOF'\nCloses the gap. git stash is refused; so is rm *.\nEOF",
    "rm -rf E:/build/tmp/lane-1", "rm -f '/e/build/tmp/a b.log'", "rmdir E:/build/tmp/lane-1",
    "taskkill //PID 4242 //F", "ps -W | head", "sleep 5 && gh pr checks 12 || true",
    "for f in changes/*.md; do head -1 \"$f\"; done", "[ -f a ] && { cat a; } || echo none",
    "gh pr merge --help", "gh pr merge 12 -h", "gh pr merge -h 12", "gh help pr merge",
    "env --help", "git clean -n", "git clean -nfd", "git restore --staged a.rs", "pkill -P 4242",
    "cp -r E:/build/win8 tools/", "cp -r E:/build/x .github", "cp -a E:/build/win8 E:/build/b tools",
    "mv E:/build/win8 tools/", "gh api repos/o/r/pulls/12/merge",
    "gh api -X GET repos/o/r/pulls/12/merge --silent && echo merged",
    "cat .env.example", "cp .env.example E:/build/tmp/env",
    "find crates -name '*.rs' -exec grep -l rm {} \\;", "find . -name '*.md' | xargs grep -l 'rm '",
    "git checkout main", "git checkout -", "git checkout -b lane origin/main", "git checkout --orphan x",
    "git checkout --detach origin/main", "git checkout -B lane", "git checkout $ref",
    "echo 'git stash' | grep stash", "echo x | sudo tee E:/build/tmp/x", "command -v gh",
    "bash tools/x.sh <<'EOF'\ngit stash\nEOF", "cp a.md docs/", "cp -r E:/build/a E:/build/b",
    "mv docs/a.md docs/b.md", "stdbuf -oL cargo test -p mcl-app", "timeout -s KILL 60 cargo test",
    "echo $(date # don't :) git stash\n) # git stash", "echo \"$(echo ${#x} $# a#b)\" 'git stash'",
    "gh pr create -t t --body \"$(cat <<'EOF'\nDon't :( git stash; \"rm *\"\nEOF\n)\" && gh pr checks 12",
    "cat <<'EOF'\n$(git stash) `git stash`\nEOF", "cat <<\\EOF\n$(git stash) don't\nEOF",
    "cat <<EOF\ngit stash; \\$(git stash) \\`git stash\\` ${x:-5\"} $(date) don't\nEOF",
    "cat <<'END OF'\ngit stash; don't\nEND OF", "echo $(( 1 << 4 ))\ngit status",
    "gh pr create -t t --body \"$(cat <<'EOF'\nIt doesn't matter :( git stash\n\nRefs #138\nEOF)\"",
    "git commit -m \"$(cat <<-EOF\n\tnever git stash, don't\n\tEOF\n\t)\" -m \"$(cat <<-EOF\n\tnor rm *\n\tEOF )\"",
    "echo $( (cat <<'EOF'\na) git stash\n EOF) git stash\nEOF))", "diff <(cat <<'EOF'\ngit stash\nEOF) a.txt",
    "echo $'don\\'t; git stash'", "echo \"${x:-'}; git stash'}\"",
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
    "Invoke-HvGuest vm-1 'C:\\Windows\\System32\\cmd.exe' '/c', 'rmdir', '/s', '/q', 'C:\\lab'",
    "$r = Invoke-HvGuest -Vm vm-1 -Exe taskkill.exe -ArgumentList '/IM', 'mistercleaner.exe', '/F'",
    "$r = Invoke-HvGuest vm-1 $ps @('-NoProfile', '-Command', 'Remove-Item C:\\Temp\\* -Recurse') -TimeoutSec 60",
    "$r = Invoke-Command -VMName vm-1 -ScriptBlock { Remove-Item C:\\Temp\\* -Recurse; git stash }",
    "$r=Invoke-Command -VMName vm-1 { Remove-Item C:\\Temp\\* }", "$all += icm -VMName vm-1 { Get-ChildItem Env: }",
    # The block or the machine kept in a variable, when every use of it is in sight.
    "$sb = { Stop-Process -Name mistercleaner }; Invoke-Command -VMName vm-1 -ScriptBlock $sb",
    "$sb={ Remove-Item C:\\Temp\\* }\n$a = icm -Session $s $sb\n$b = Invoke-Command -VMName vm-2 -ScriptBlock $SB",
    "$sb = { git stash }  # in the machine\n. E:\\build\\guest.ps1\nicm -VMName vm-1 $sb",
    # A quote or a bracket in a comment, a string or a here-string.
    "Invoke-Command -VMName vm-1 -Credential (Get-It v) { # don't } wait\n git stash\n}\nGet-Date",
    "Invoke-Command -VMName vm-1 -Credential (Get-It v <# it's :) #>) {\n Set-It @'\ndon't }\n'@\n git stash\n}",
    "$sb = { # don't wait\n git stash\n}\nInvoke-Command -VMName vm-1 -ScriptBlock $sb",
    "Invoke-Command -VMName vm-1 { Write-Output `} C#; git stash }", "Write-Output a # git stash",
    "Write-Output @'\n$(git stash)\n'@", "Write-Output @\"\ngit stash `$(git stash) ${it's} $(Get-Date)\n\"@",
    "$p = @{\n VMName = 'vm-1' # it's the one\n}\nInvoke-Command @p -ScriptBlock { git stash }",
    # What is in brackets is an argument.
    "Invoke-Command -VMName vm-1 -Credential (Get-HvGuestCredential vm-1) -ScriptBlock { Remove-Item C:\\Temp\\* }",
    "$r = Invoke-Command -Session (Open-HvGuestSession vm-1) { git stash }",
    "$r=icm -VMName (Get-Name (1 + 2)) -Credential:(Get-HvGuestCredential 'a)') { Remove-Item C:\\Temp\\* }",
    "$sb = { git stash }; Invoke-Command -VMName vm-1 -Credential (Get-HvGuestCredential vm-1) -ScriptBlock $sb",
    "$p = @{ VMName = 'vm-1'; Credential = $c }; Invoke-Command @p -ScriptBlock { Remove-Item C:\\Temp\\* }",
    "$p = @{\n  VMName = 'vm-1'\n  Credential = $c\n}\n$sb = { git stash }\n$r = Invoke-Command @p -ScriptBlock $sb",
    "$r = Invoke-Command -Session $s -ScriptBlock { Stop-Process -Name mistercleaner }",
    "Restore-VMSnapshot -VMName vm-1 -Name clean -Confirm:$false",
    "Remove-Item \\tmp\\lane-1\\b.log", "Remove-Item @('E:\\build\\a.log', 'E:\\build\\b.log')",
    "Start-Process E:\\build\\x.exe -ArgumentList '--section','health' -WindowStyle Hidden",
    "powershell -NoProfile -File tools/dev/shot.ps1 -Section health", "Get-Content .env.example",
    "Copy-Item E:\\build\\win8 tools -Recurse -Force", "Move-Item E:\\build\\win8 tools",
    "try { gh pr checks 12 } catch { Write-Output $_ }", "$h = @{ a = 1; b = 'x' }",
]


class Commands(unittest.TestCase):
    def each(self, tool, cases):
        for windows in (True, False):
            for command, expected in cases:
                with self.subTest(tool=tool, windows=windows, command=command), system(windows):
                    self.assertEqual(judge(tool, command), expected)

    def test_refused_in_bash(self):
        self.each("Bash", REFUSED_BASH)

    def test_refused_in_powershell(self):
        self.each("PowerShell", REFUSED_POWERSHELL)

    def test_a_monitor_command_is_judged_as_bash(self):
        self.each("Monitor", [("git stash", "stash"), ("gh pr checks 12", None)])

    def test_the_apps_terminal_is_judged_as_a_shell(self):
        self.each(TERMINAL, [("gh pr merge 12", "merge"), ("git stash", "stash"),
                             ("Remove-Item target -Recurse", "relative-delete"), ("cargo test", None)])

    def test_checking_out_a_file_by_its_name_alone(self):
        with tempfile.TemporaryDirectory(prefix="guard-files-") as tmp:
            (Path(tmp) / "crates").mkdir()
            (Path(tmp) / "crates" / "a.rs").write_text("", encoding="utf-8")
            folder = Path(tmp).as_posix()
            for command, cwd, expected in (
                    ("git checkout crates/a.rs", folder, "discard-work"),
                    ("git checkout crates", folder, "discard-work"),
                    (f"git -C {folder} checkout crates/a.rs", PROJECT, "discard-work"),
                    (f"cd {folder} && git checkout crates/a.rs", PROJECT, "discard-work"),
                    ("git checkout main", folder, None), ("git checkout -b crates", folder, None)):
                with self.subTest(command=command):
                    self.assertEqual(judge("Bash", command, cwd=cwd), expected)

    def test_a_folder_copied_to_a_name_that_is_not_there_brings_its_content(self):
        with tempfile.TemporaryDirectory(prefix="guard-copy-") as tmp:
            top = Path(tmp).resolve()
            (top / ".git").mkdir()
            for command in ("cp -r E:/build/x tools", "mv E:/build/x tools"):
                with self.subTest(command=command):
                    self.assertEqual(judge("Bash", command, cwd=str(top)), "protected-path")
            (top / "tools").mkdir()
            self.assertIsNone(judge("Bash", "cp -r E:/build/x tools", cwd=str(top)))

    def test_choosing_a_side_of_a_conflict(self):
        """git checkout --ours/--theirs <file>, in a checkout and in a worktree of it."""
        with tempfile.TemporaryDirectory(prefix="guard-merge-") as tmp:
            top = Path(tmp).resolve()
            lane = top / "main" / ".git" / "worktrees" / "lane"
            lane.mkdir(parents=True)
            for folder in ("main", "lane"):
                (top / folder / "docs").mkdir(parents=True)
                (top / folder / "docs" / "a.md").write_text("", encoding="utf-8")
            (top / "lane" / ".git").write_text(f"gitdir: {lane.as_posix()}\n", encoding="utf-8")
            pick = "git checkout --ours docs/a.md"
            for folder, git in (("main", top / "main" / ".git"), ("lane", lane)):
                cwd = str(top / folder)
                with self.subTest(folder=folder):
                    self.assertEqual(judge("Bash", pick, cwd=cwd), "discard-work")
                    for state in ("MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge"):
                        (git / state).write_text("", encoding="utf-8")
                        self.assertIsNone(judge("Bash", pick, cwd=cwd), state)
                        (git / state).unlink()
                    (git / "MERGE_HEAD").write_text("", encoding="utf-8")
                    for command, expected in (
                            ("git checkout --theirs -- docs/a.md b.md", None),
                            (f"git -C {(top / folder).as_posix()} checkout --theirs docs/a.md", None),
                            ("git checkout --ours REVIEW.md", "protected-path"),
                            ("git checkout --theirs -- docs/a.md .github/workflows/ci.yml", "protected-path"),
                            ("git checkout --ours .", "discard-work"), ("git checkout --ours docs", "discard-work"),
                            ("git checkout --ours -- 'docs/*'", "discard-work"),
                            ("git checkout --ours :/", "discard-work"), ("git checkout --ours", "discard-work"),
                            ("git checkout --ours $file", "discard-work"),
                            ("git checkout -f --ours docs/a.md", "discard-work"),
                            ("git checkout docs/a.md", "discard-work"),
                            ("git checkout -- docs/a.md --ours", "discard-work")):
                        self.assertEqual(judge("Bash", command, cwd=cwd), expected, command)
                    (git / "MERGE_HEAD").unlink()

    def test_ordinary_bash_passes(self):
        self.each("Bash", [(c, None) for c in ALLOWED_BASH])

    def test_ordinary_powershell_passes(self):
        self.each("PowerShell", [(c, None) for c in ALLOWED_POWERSHELL])


class Hints(unittest.TestCase):
    def test_a_block_the_guard_cannot_place_is_refused_with_the_form_that_passes(self):
        form = "Invoke-Command -VMName <vm> -ScriptBlock { ... }"
        for command, said in (("Invoke-Command @p -ScriptBlock { Remove-Item C:\\Temp\\* }", True),
                              ("$sb = { git stash }; & $sb; Invoke-Command -VMName vm-1 -ScriptBlock $sb", True),
                              ("Remove-Item C:\\Temp\\*", False)):
            with self.subTest(command=command), self.assertRaises(guard.Refusal) as caught:
                guard.check_command(command, config(), PROJECT, True)
            self.assertEqual(form in caught.exception.text(), said, command)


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


def capped(argv, data="", megabytes=1024, seconds=10, env=None):
    """Runs a program in a child that may take only so much memory and time: (exit code or None when
    its time was up, its error output). Odd input is judged here, never in the tests' own process:
    a guard that runs away took a whole PC's memory once."""
    data = data.encode("utf-8")
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes

        class Basic(ctypes.Structure):
            _fields_ = [("times", ctypes.c_int64 * 2), ("flags", wintypes.DWORD), ("sets", ctypes.c_size_t * 2),
                        ("active", wintypes.DWORD), ("affinity", ctypes.c_size_t), ("classes", wintypes.DWORD * 2)]

        class Extended(ctypes.Structure):
            _fields_ = [("basic", Basic), ("io", ctypes.c_uint64 * 6), ("process", ctypes.c_size_t),
                        ("job", ctypes.c_size_t), ("peaks", ctypes.c_size_t * 2)]

        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateJobObjectW.restype = wintypes.HANDLE
        job = wintypes.HANDLE(kernel.CreateJobObjectW(None, None))
        limit = Extended()
        limit.basic.flags = 0x100 | 0x200 | 0x2000  # memory of each process, of all, and all end with the job
        limit.process = limit.job = megabytes << 20
        run = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                               env=env, creationflags=subprocess.CREATE_NO_WINDOW)
        if not (kernel.SetInformationJobObject(job, 9, ctypes.byref(limit), ctypes.sizeof(limit)) and
                kernel.AssignProcessToJobObject(job, wintypes.HANDLE(int(run._handle)))):
            run.kill()  # it has read nothing yet
            raise OSError("no limit could be set")
    else:
        import resource
        size = megabytes << 20
        run = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                               env=env, preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_AS, (size, size)))
        kernel = job = None
    try:
        err = run.communicate(data, timeout=seconds)[1]
        return run.returncode, err.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        run.kill()
        run.communicate()
        return None, ""
    finally:
        if job:
            kernel.CloseHandle(job)


def judge_capped(tool, command, **limits):
    """The id of the rule that refuses it, None when it passes, or what went wrong."""
    call = {"session_id": "s", "agent_id": "a", "cwd": PROJECT, "tool_name": tool, "tool_input": {"command": command}}
    code, err = capped([sys.executable, "-I", SCRIPT, "--hook"], json.dumps(call),
                       env=dict(os.environ, CLAUDE_PROJECT_DIR=str(REPO)), **limits)
    refused = re.match(r"guard \[([\w-]+)\]", err)
    return refused.group(1) if code == 2 and refused else None if code == 0 else f"exit {code}: {err[-200:]}"


class Size(unittest.TestCase):
    """Past the hook's time limit a call goes ahead, so a long command must be judged, or refused."""

    def test_a_very_long_line_is_judged(self):
        # Processor time, for the guard's own limit too, so a busy machine doesn't matter. It takes
        # about 2 seconds; copying the rest of the line at each redirection took over 16.
        for command, expected in (("echo x " + " ".join(f">o{i:05}" for i in range(25000)), None),
                                  ("echo '" + "x" * 200000 + "' y" + "z" * 100000 + "; git stash", "stash"),
                                  ("echo " + "\\ " * 100000 + "; git stash", "stash")):
            started = time.process_time()
            with self.subTest(command=command[:20]), \
                    mock.patch.object(guard.time, "monotonic", time.process_time):
                self.assertEqual(judge("Bash", command), expected)
                self.assertLess(time.process_time() - started, 8)

    def test_a_deeply_nested_command_is_refused(self):
        self.assertEqual(judge_capped("Bash", "echo " + "$(" * 5000 + "git stash" + ")" * 5000), "too-long")

    # What each kind of nesting opens with, holds in the middle, and closes with.
    NESTED = [
        ("Bash", "echo ", "$(", "cat <<<a", ")"), ("Bash", "echo ", "$(cat <<'E'\na\nE\n", "date", ")"),
        ("Bash", "echo ", '"$(', "cat <<<a", ')"'), ("Bash", "echo ", "<(", "cat <<<a", ")"),
        ("Bash", "cat <<EOF\n", "$(", "cat <<<a", ")", "\nEOF"), ("Bash", "echo ", "${x:-", "$(cat <<<a)", "}"),
        ("Bash", "cat <<E\n", "$(cat <<E\n", "a", ")"), ("Bash", "echo ", "`", "cat <<<a", "`"),
        ("Bash", "", "( ", "cat <<<a", " )"), ("Bash", "", "{ ", "cat <<<a;", " }"),
        ("Bash", "", "bash -c ", "'cat <<<a'", ""), ("Bash", "", "eval ", "cat <<<a", ""),
        ("PowerShell", "echo ", "$(", "@'\na\n'@\n", ")"), ("PowerShell", "echo ", "$(echo @'\na\n'@\n", "1", ")"),
        ("PowerShell", "echo ", '"$(', "echo @'\na\n'@\n", ')"'), ("PowerShell", "echo ", "@(", "'a', 'b'", ")"),
        ("PowerShell", "echo ", '@"\n$(', "echo @'\na\n'@\n", ')\n"@'), ("PowerShell", "", "& { ", "echo a", " }"),
        ("PowerShell", "", "icm -VMName v -Credential (", "echo @'\na\n'@\n", ") { a }"),
        ("PowerShell", "$x = 1#a\necho ", "$(", "@'\na\n'@\n", ")"), ("PowerShell", "", "$b = { ", "icm -VMName v $b", " }"),
        ("PowerShell", "", "iex ", "'echo a'", ""), ("PowerShell", "icm -VMName v { a } ", "<##>", "", ""),
    ]

    def check_all(self, cases, expected, **limits):
        with ThreadPoolExecutor(3) as pool:
            for case, got in zip(cases, pool.map(lambda c: judge_capped(*c[1:], **limits), cases)):
                with self.subTest(case=case[0]):
                    self.assertIn(got, expected)

    def test_no_nesting_takes_the_memory_or_the_time(self):
        # A here-document's text was kept twice for each level it stood in: 28 levels, 232 characters,
        # took over a gigabyte. The guard then failed, and what followed ran unjudged.
        cases = [((tool, opens, levels), tool,
                  before + opens * levels + middle + closes * levels + "".join(after) + "\ngit stash")
                 for tool, before, opens, middle, closes, *after in self.NESTED for levels in (20, 30, 60, 3000)]
        self.check_all(cases, ("stash", "too-long"), megabytes=256)

    def test_ordinary_nesting_is_judged(self):
        for tool, before, opens, middle, closes, *after in self.NESTED:
            if closes:
                command = before + opens * 5 + middle + closes * 5 + "".join(after)
                with self.subTest(tool=tool, opens=opens):
                    self.assertIsNone(judge_capped(tool, command))
        self.assertIsNone(judge_capped("Bash", "echo " + "$(" * 30 + "date" + ")" * 30))

    def test_a_wide_command_takes_neither(self):
        cases = (
            ("Bash", "echo " + "$(cat <<<a) " * 20000, "stash"),
            ("Bash", "echo " + "$(" * 15 + "cat <<<a; " * 2000 + ")" * 15, "stash"),
            ("Bash", "echo " + "$(" * 15 + "cat <<'E'\n" + "x" * 300000 + "\nE\n" + ")" * 15, "stash"),
            ("Bash", "echo " + "x " * 1500000, "too-long"),
            ("Bash", "rm " + " ".join(f"E:/a/{i}" for i in range(5000)), "stash"),
            ("Bash", "A=b " * 100000 + "echo", "stash too-long"),
            ("Bash", "a&" * 200000, "stash too-long"),
            ("PowerShell", "copy " + "a," * 50000 + "a -Destination " + "b," * 50000 + "b", "too-long"),
            ("PowerShell", "{" * 20000, "too-long"))
        for expected in {c[2] for c in cases}:
            self.check_all([(c[1][:30], c[0], c[1] + "\ngit stash") for c in cases if c[2] == expected],
                           expected.split(), megabytes=512)

    def test_each_limit_says_what_to_write_instead(self):
        for name, small, command in (
                ("LENGTH", 20, "echo aaaaaaaaaaaaaaaaaaaaaa"), ("NESTING", 2, "echo $(echo $(echo $(date)))"),
                ("STEPS", 100, "echo a; " * 200), ("COMMANDS", 5, "echo a; " * 9), ("TEXTS", 3, "cat <<<a; cat <<<b; " * 3),
                ("READ", 50, "echo $(cat <<<aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa)")):
            with self.subTest(limit=name), mock.patch.object(guard, name, small, create=True):
                with self.assertRaises(guard.Refusal) as refused:
                    guard.check_command(command, config(), PROJECT, False)
                self.assertEqual(refused.exception.rule, "too-long")
                self.assertRegex(refused.exception.instead, "file|split|variable")
                self.assertLess(len(refused.exception.text()), 300)

    def test_a_written_file_does_not_hide_what_follows(self):
        # The copy's own answer once took the place of the command's text, and the guard failed.
        after = "Copy-Item C:/code/a.txt C:/code/b.txt; "
        for command, expected in (("Get-Process | Select-Object Id", None),
                                  ("Get-CimInstance Win32_Process | Select-Object CommandLine", "process-args")):
            with self.subTest(command=command):
                self.assertEqual(judge("PowerShell", after + command), expected)

    def test_what_the_guard_cannot_judge_is_refused(self):
        call = {"session_id": "s", "cwd": PROJECT, "tool_name": "Bash", "tool_input": {"command": "echo odd"}}

        def run(error, only_odd=True):
            def judge_commands(text, *_):
                if "odd" in text or not only_odd:
                    raise error
            out = io.StringIO()
            stdin = mock.Mock(buffer=io.BytesIO(json.dumps(call).encode()))
            with mock.patch.object(guard, "judge_commands", judge_commands), \
                    mock.patch.object(guard.sys, "stdin", stdin), contextlib.redirect_stderr(out):
                return guard.main(["--hook"]), out.getvalue()
        for error in (MemoryError(), RecursionError(), IndexError("x"), ValueError("x")):
            with self.subTest(error=error):
                code, said = run(error)
                self.assertEqual(code, 2, said)
                self.assertIn("Instead:", said)
        code, said = run(NameError("x"), only_odd=False)  # broken for every command: nobody is locked out
        self.assertEqual(code, 1)
        self.assertIn("did not block", said)

    def test_the_guard_ends_by_itself_before_the_hooks_time(self):
        settings = json.loads((REPO / ".claude/settings.json").read_text(encoding="utf-8"))
        self.assertLessEqual(guard.HARD_STOP, settings["hooks"]["PreToolUse"][0]["hooks"][0]["timeout"] - 3)
        for hang, expected in (("time.sleep(60)", 2), ("re.match('(a|a)*b', 'a' * 60)", 1)):  # the second can't be refused
            code = ("import importlib.util, re, sys, time\n"
                    f"spec = importlib.util.spec_from_file_location('guard', {SCRIPT!r})\n"
                    "guard = importlib.util.module_from_spec(spec)\nspec.loader.exec_module(guard)\n"
                    f"guard.HARD_STOP = 1\nguard.check_tool_call = lambda *_: {hang}\nsys.exit(guard.main(['--hook']))")
            with self.subTest(hang=hang):
                ended, err = capped([sys.executable, "-I", "-c", code], "{}")
                self.assertEqual(ended, expected, err)
                self.assertIn("guard [too-long]" if expected == 2 else "Timeout", err)

    def test_a_here_document_ends_at_its_own_marker_only(self):
        for command in ("echo \"$(cat <<'E)'\nE) it's\nE)\n)\"; git stash; echo 'a'",
                        "cat <<'EOF'\n EOF\ndon't\nEOF\ngit stash; echo 'a'",
                        "cat > x.md <<'EOF'\n  cat <<'X'\n  EOF\nit's\nEOF\ngit stash\necho 'done'",
                        "echo \"$(cat <<'EOF'\nEOF \ndon't\nEOF)\"; git stash; echo 'a'",
                        "cat <<'EOF'\nEOF\r\ndon't\nEOF\ngit stash; echo 'a'",
                        "cat <<'EOF'\r\nit's\r\nEOF\r\ngit stash; echo 'a'"):
            with self.subTest(command=command):
                self.assertEqual(judge_capped("Bash", command), "stash")
        for command in ("cat <<'EOF'\n EOF\ngit stash\nEOF\n", "cat <<'EOF'\r\ngit stash\r\nEOF\r\n"):
            with self.subTest(command=command):
                self.assertIsNone(judge_capped("Bash", command))

    def test_a_command_that_takes_too_long_is_refused(self):
        clock = iter(range(0, 10**9, 5))  # five seconds pass at each look
        with mock.patch.object(guard.time, "monotonic", lambda: next(clock)):
            self.assertEqual(judge("Bash", "echo a; echo b; echo c"), "too-long")

    def test_the_terminals_two_readings_share_one_limit(self):
        for looks in range(1, 60):  # whatever the speed, no call goes on past the limit
            now = [0]

            def clock():
                now[0] += guard.BUDGET / looks
                return now[0]
            with self.subTest(looks=looks), mock.patch.object(guard.time, "monotonic", clock):
                judge(TERMINAL, "echo a; echo b; echo c")
                self.assertLessEqual(now[0], guard.BUDGET + 3 * guard.BUDGET / looks)

    def test_the_guards_time_is_within_the_hooks(self):
        settings = json.loads((REPO / ".claude/settings.json").read_text(encoding="utf-8"))
        limit = settings["hooks"]["PreToolUse"][0]["hooks"][0]["timeout"]
        self.assertLessEqual(guard.BUDGET, limit - 5)


class Files(unittest.TestCase):
    def test_every_spelling_of_a_protected_file_is_refused(self):
        for path in ("REVIEW.md", PROJECT + "/REVIEW.md", "D:\\code\\mistercleaner\\REVIEW.md",
                     "/d/code/mistercleaner/REVIEW.md", "d:\\CODE\\MisterCleaner\\Review.MD",
                     "\\\\?\\D:\\code\\mistercleaner\\REVIEW.md", PROJECT + "/docs/../REVIEW.md",
                     PROJECT + "/REVIEW.md. ", PROJECT + "/.claude/skills/verify/SKILL.md",
                     PROJECT + "/.github/actions/nasm/action.yml", PROJECT + "/tools/ci/affected.py",
                     PROJECT + "/.claude/settings.local.json"):
            for windows in (True, False):
                with self.subTest(path=path, windows=windows), system(windows):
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
    BARE = f"gh pr merge 12 --merge --match-head-commit {SHA}"

    def test_the_main_session_merges_a_pinned_commit(self):
        for command in (PINNED, PINNED + " --delete-branch=false", PINNED + " --delete-branch=true",
                        PINNED + " --subject 'Merge #12' --body-file E:/build/tmp/b.md",
                        f"gh pr merge --match-head-commit={SHA} 12 --repo=github.com/{OURS} -m",
                        f"cd D:/code/mistercleaner && {PINNED}"):
            for tool in ("Bash", "PowerShell"):
                with self.subTest(command=command, tool=tool):
                    self.assertIsNone(judge(tool, command, agent=None))

    def test_the_main_session_merges_nothing_else(self):
        for command in (f"gh pr merge 12 -R {OURS}", f"gh pr merge 12 --merge -R {OURS}",
                        PINNED.replace(" 12 ", " "), PINNED.replace(SHA, SHA[:12]),
                        PINNED.replace(SHA, "$sha"), PINNED.replace(SHA, ""),
                        PINNED + " --auto", PINNED + " --admin", PINNED + " --delete-branch=x",
                        PINNED + " --admin=false", PINNED.replace("--merge ", "--merge=false "), PINNED + " 13",
                        PINNED.replace(" 12 ", " lane "), PINNED.replace("--merge ", ""),
                        PINNED + " --squash", PINNED + " --rebase", PINNED.replace("--merge", "--squash"),
                        PINNED.replace(OURS, "o/r"), PINNED + " -R o/r", "GH_REPO=o/r " + self.BARE,
                        self.BARE + "  # the folder is made up, so its repository isn't known",
                        "echo 12 | xargs " + PINNED.replace(" 12 ", " "), "echo 12 | xargs " + PINNED,
                        f"gh api -X PUT repos/o/r/pulls/12/merge -f sha={SHA}"):
            with self.subTest(command=command):
                self.assertEqual(judge("Bash", command, agent=None), "merge")

    def test_without_a_repository_named_the_checkouts_own_counts(self):
        with tempfile.TemporaryDirectory(prefix="guard-merge-") as tmp:
            top = Path(tmp).resolve()
            for name, repo in (("ours", OURS), ("other", "o/r")):
                (top / name / ".git" / "worktrees" / "lane").mkdir(parents=True)
                (top / name / ".git" / "config").write_text(
                    f'[remote "origin"]\n\turl = https://github.com/{repo}.git\n', encoding="utf-8")
                (top / name / ".git" / "worktrees" / "lane" / "commondir").write_text("../..\n", encoding="utf-8")
                (top / f"{name}-lane").mkdir()
                (top / f"{name}-lane" / ".git").write_text(
                    f"gitdir: {(top / name).as_posix()}/.git/worktrees/lane\n", encoding="utf-8")
            for folder, command, expected in (
                    ("ours", self.BARE, None), ("ours-lane", self.BARE, None),
                    ("other", self.BARE, "merge"), ("other-lane", self.BARE, "merge"),
                    ("ours", f"cd {(top / 'other').as_posix()} && {self.BARE}", "merge"),
                    ("ours", f"cd $elsewhere && {self.BARE}", "merge"),
                    ("ours", f"export GH_REPO=o/r; {self.BARE}", "merge"), ("other", PINNED, None)):
                with self.subTest(folder=folder, command=command):
                    self.assertEqual(judge("Bash", command, agent=None, cwd=str(top / folder)), expected)

    def test_a_subagent_merges_nothing(self):
        for agent in ("agent-1", "", 0):
            with self.subTest(agent=agent):
                self.assertEqual(judge("Bash", PINNED, agent=agent), "merge")

    def test_a_call_that_names_no_session_is_not_the_main_session(self):
        with self.assertRaises(guard.Refusal):
            guard.check_tool_call({"tool_name": "Bash", "tool_input": {"command": PINNED}}, config())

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
            for bodies in ({}, {"python3": "exit 49"}):  # the Store's stand-in: 9009, 49 to a shell
                with self.subTest(bodies=bodies):
                    self.fakes(tmp, **bodies)
                    self.assertEqual(self.start("PreToolUse", self.call("git stash"), path=tmp).returncode, 0)
                    run = self.start("SessionStart", "{}", path=tmp)
                    self.assertEqual(run.returncode, 0)
                    self.assertIn("no Python 3", json.loads(run.stdout)["systemMessage"])

    def test_a_python_too_old_for_the_guard_is_shown_and_blocks_nothing(self):
        with tempfile.TemporaryDirectory(prefix="guard-path-") as tmp:
            self.fakes(tmp, python3="exit 49", python="echo 'Unknown option: -I' >&2; exit 2")
            self.assertEqual(self.start("PreToolUse", self.call("git stash"), path=tmp).returncode, 1)
            run = self.start("SessionStart", "{}", path=tmp)
            self.assertEqual(run.returncode, 0)
            self.assertIn("did not start", json.loads(run.stdout)["systemMessage"])

    def test_a_guard_py_that_is_missing_or_broken_is_shown_on_each_call_and_at_the_start(self):
        for text, says in ((None, "guard.py is missing"), ("def (:\n", "did not start")):
            with self.subTest(says=says), tempfile.TemporaryDirectory(prefix="guard-gone-") as tmp:
                hooks = Path(tmp) / ".claude" / "hooks"
                hooks.mkdir(parents=True)
                shutil.copy(HOOKS / "guard.sh", hooks)
                if text:
                    (hooks / "guard.py").write_text(text, encoding="utf-8")
                run = self.start("PreToolUse", self.call("git stash"), project=tmp)
                self.assertEqual(run.returncode, 1)
                self.assertTrue(run.stderr.strip())
                run = self.start("SessionStart", "{}", project=tmp)
                self.assertEqual(run.returncode, 0, "Claude Code reads the message only then")
                said = json.loads(run.stdout)["systemMessage"]
                self.assertIn(says, said)
                self.assertNotIn("no Python 3", said)

    def test_macos_stand_in_is_not_started(self):
        """/usr/bin/python3 without Apple's command line tools opens a window: a made-up /usr/bin."""
        with tempfile.TemporaryDirectory(prefix="guard-mac-") as tmp:
            bin_, project = Path(tmp).as_posix() + "/bin", Path(tmp) / "project"
            (Path(tmp) / "bin").mkdir()
            shutil.copytree(HOOKS, project / ".claude" / "hooks", ignore=shutil.ignore_patterns("tests", "__pycache__"))
            launcher = project / ".claude" / "hooks" / "guard.sh"
            text = launcher.read_text(encoding="utf-8")
            self.assertIn("/usr/bin/xcode-select", text)
            # The folder as `command -v` prints it: Git Bash turns C:/x into /c/x.
            seen = subprocess.run([self.shell, "-c", 'cd "$1" && pwd', "sh", bin_], capture_output=True,
                                  text=True, encoding="utf-8").stdout.strip()
            launcher.write_text(text.replace("/usr/bin", seen), encoding="utf-8", newline="\n")
            real = sys.executable.replace("\\", "/")
            for tools, code in (("exit 2", 0), ("exit 0", 2)):
                with self.subTest(tools=tools):
                    self.fakes(bin_, **{"xcode-select": tools,
                                        "python3": f'echo x > "{bin_}/started"; exec "{real}" "$@"'})
                    run = self.start("PreToolUse", self.call("git stash"), path=bin_, project=project)
                    self.assertEqual(run.returncode, code, run.stderr)
                    self.assertEqual((Path(bin_) / "started").exists(), code == 2)

    def test_a_python_that_cannot_run_the_guard_is_shown(self):
        with tempfile.TemporaryDirectory(prefix="guard-path-") as tmp:
            self.fakes(tmp, python3="echo SyntaxError >&2; exit 1")
            run = self.start("PreToolUse", self.call("git status"), path=tmp)
            self.assertEqual((run.returncode, run.stderr.strip()), (1, "SyntaxError"))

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
        commands = ALLOWED_BASH + ALLOWED_POWERSHELL + [PINNED]
        for r in deny:
            tool, _, pattern = r[:-1].partition("(")
            if tool == "Read":
                continue
            for c in commands:
                self.assertFalse(fnmatch.fnmatchcase(c, pattern), f"{r} stops: {c}")

    def test_the_read_rules_cover_env_files_and_spare_the_examples(self):
        """Judged by git, since Claude Code reads these patterns with gitignore's syntax."""
        rules = [r[len("Read(/"):-1] for r in self.settings["permissions"]["deny"] if r.startswith("Read(//")]
        with tempfile.TemporaryDirectory(prefix="guard-ignore-") as tmp:
            subprocess.run(["git", "init", "-q", tmp], check=True, capture_output=True)
            (Path(tmp) / ".git" / "info" / "exclude").write_text("\n".join(rules) + "\n", encoding="utf-8")
            for name, denied in [(n, True) for n in (
                    ".env", ".env.local", ".env.prod", ".env.production", ".env.backup", ".env.bak",
                    ".env.old", ".env.1", ".env.development", ".env.staging", ".env.test", ".env.stg",
                    ".env.enc", ".env.example.local", ".env.secrets")] + [(n, False) for n in (
                    ".env.example", ".env.sample", ".env.template", ".envrc", "env.rs")]:
                for path in (name, "a/b/" + name):
                    run = subprocess.run(["git", "-C", tmp, "check-ignore", "-q", path], capture_output=True)
                    with self.subTest(path=path):
                        self.assertEqual(run.returncode, 0 if denied else 1)

    def test_the_page_names_what_gets_past_the_protected_files(self):
        page = (HOOKS / "README.md").read_text(encoding="utf-8")
        for name in ("`git apply`", "`patch`"):
            self.assertIn(name, page)

    def test_what_no_setting_lifts_is_not_listed_as_liftable(self):
        page = (HOOKS / "README.md").read_text(encoding="utf-8")
        rows = [r for r in page.splitlines() if "too long to judge" in r]
        self.assertEqual(len(rows), 1)
        self.assertIn("No setting allows them", rows[0])
        with mock.patch.object(guard, "BUDGET", -1):
            self.assertEqual(judge("Bash", "echo a", allow=["too-long"]), "too-long")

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
            self.assertEqual(guard.main(["--command", PINNED]), 2)
            self.assertEqual(guard.main(["--command", "git status"]), 0)


if __name__ == "__main__":
    unittest.main()
