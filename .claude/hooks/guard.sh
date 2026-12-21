# Starts guard.py with whatever Python 3 this machine has (python3, python, or Windows' py).
# .claude/settings.json reads this file into the shell that Claude Code starts (one process less
# per call), with $1 set: --hook before a tool call, --session at a session's start.
#
# Only a refusal by guard.py itself stops a call (exit 2). guard.py says it with 42, and its own
# failure with 43, because Python exits with 1 and 2 for its own reasons (an option it doesn't know,
# a missing script) and a broken setup must not lock anyone out of their tools.
# Windows' `python3` may be the Microsoft Store's stand-in, which runs nothing and leaves the call
# unread, so the next name is tried. macOS' /usr/bin/python3 is a stand-in too until Apple's command
# line tools are there, and opens a window that offers them: it is not started then.
#
# No Python 3 at all: the calls go ahead, and every session says at its start that the guard is off.
for py in python3 python py; do
  command -v "$py" >/dev/null 2>&1 || continue
  if [ -x /usr/bin/xcode-select ] && [ "$(command -v "$py")" = /usr/bin/python3 ]; then
    /usr/bin/xcode-select -p >/dev/null 2>&1 || continue
  fi
  "$py" -I "${CLAUDE_PROJECT_DIR}/.claude/hooks/guard.py" "$1" --refusal-code 42 --failure-code 43
  case $? in
    0) exit 0 ;;
    42) exit 2 ;;
    43) exit 1 ;; # guard.py ran and failed: it said why, and Claude Code shows it
    1) broken=1 ;; # Python ran, guard.py didn't: too old a Python, or a mistake in the file
  esac
done
if [ "$1" = --session ]; then
  echo '{"systemMessage": "guard: off in this session, no Python 3 could run it (tried python3, python, py). The deny rules in .claude/settings.json still hold. See .claude/hooks/README.md."}'
fi
exit "${broken:-0}"
