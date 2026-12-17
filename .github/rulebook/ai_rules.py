"""Write every AI coding assistant's rules file from AGENTS.md, the one source.

AGENTS.md holds the project's rules for AI assistants. Codex, Jules, Devin, Amp, opencode and
most newer tools read it as it is. The others look for their own file in their own place
(CLAUDE.md, .github/copilot-instructions.md, .cursor/rules/...): this script writes each of them
with the same text, the tool's front matter where it needs one, and the links adjusted to the
file's folder. Edit AGENTS.md, never a generated file, then run this script and commit them
together. CI runs it with --check.

Usage:
    python .github/rulebook/ai_rules.py           write the files
    python .github/rulebook/ai_rules.py --check   exit 1 and name the files that differ
    python .github/rulebook/ai_rules.py --list    the files and the tool that reads each

Standard-library Python 3.9 or newer. Reads AGENTS.md; writes only the files listed in TARGETS.
Exit codes: 0 done or up to date, 1 a file is out of date, 2 bad command line or no AGENTS.md.
"""
import argparse
import pathlib
import re
import sys

SOURCE = "AGENTS.md"
NOTE = ("<!-- Made from AGENTS.md by .github/rulebook/ai_rules.py: edit AGENTS.md, then run it. "
        "Don't edit this file. -->\n\n")

# (file, the tool that reads it, front matter or None). Front matter must be the file's first lines.
TARGETS = [
    ("CLAUDE.md", "Claude Code", None),
    (".github/copilot-instructions.md", "GitHub Copilot", None),
    ("GEMINI.md", "Gemini CLI", None),
    ("QWEN.md", "Qwen Code", None),
    (".cursor/rules/project.mdc", "Cursor",
     "---\ndescription: The project's rules for AI assistants\nalwaysApply: true\n---\n\n"),
    (".cursorrules", "Cursor (older versions)", None),
    (".windsurf/rules/project.md", "Windsurf", "---\ntrigger: always_on\n---\n\n"),
    (".windsurfrules", "Windsurf (older versions)", None),
    (".clinerules", "Cline", None),
    (".roo/rules/project.md", "Roo Code", None),
    (".continue/rules/project.md", "Continue",
     "---\nname: The project's rules for AI assistants\nalwaysApply: true\n---\n\n"),
    (".junie/guidelines.md", "JetBrains Junie", None),
    (".amazonq/rules/project.md", "Amazon Q Developer", None),
    (".kiro/steering/project.md", "Kiro", "---\ninclusion: always\n---\n\n"),
    (".rules", "Zed", None),
    (".augment-guidelines", "Augment", None),
    (".trae/rules/project_rules.md", "Trae", None),
    (".openhands/microagents/repo.md", "OpenHands", None),
    (".grok/rules/project.md", "Grok Build", None),
]
# Aider reads the files its config names, so it reads AGENTS.md itself.
AIDER = (".aider.conf.yml",
         "# Aider reads the project's rules for AI assistants (made by .github/rulebook/ai_rules.py).\n"
         "read: [AGENTS.md]\n")

# A Markdown link or image target: ](target) or ](target "title").
LINK = re.compile(r"(\]\()([^)\s]+)")
# Targets that don't depend on the file's folder.
ABSOLUTE = re.compile(r"^([a-z][a-z0-9+.-]*:|#|/|\{\{)", re.IGNORECASE)


def relink(text, depth):
    """Relative links in AGENTS.md (at the root) made to work from a file `depth` folders down."""
    if depth == 0:
        return text
    up = "../" * depth

    def fix(match):
        target = match.group(2)
        return match.group(0) if ABSOLUTE.match(target) else match.group(1) + up + target

    return LINK.sub(fix, text)


def text_for(path, front, source_text):
    """The whole content of one generated file."""
    depth = path.count("/")
    return (front or "") + NOTE + relink(source_text, depth)


def wanted(root):
    """Every generated file's path and the text it must hold."""
    source = root / SOURCE
    if not source.is_file():
        raise FileNotFoundError(f"{source} not found: AGENTS.md is the source of every AI rules file.")
    text = source.read_text(encoding="utf-8").replace("\r\n", "\n")
    files = [(path, text_for(path, front, text)) for path, _tool, front in TARGETS]
    files.append(AIDER)
    return files


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--check", action="store_true", help="exit 1 if a file differs; write nothing")
    parser.add_argument("--list", action="store_true", help="list the files and their tools")
    parser.add_argument("--root", default=str(pathlib.Path(__file__).resolve().parents[2]),
                        help="the repository's root (default: two folders above this script)")
    args = parser.parse_args(argv)
    root = pathlib.Path(args.root)
    if args.list:
        for path, tool, _front in TARGETS:
            print(f"{path}  ({tool})")
        print(f"{AIDER[0]}  (Aider; reads AGENTS.md)")
        print(f"{SOURCE}  (the source; Codex, Jules, Devin, Amp, opencode and others read it as it is)")
        return 0
    try:
        files = wanted(root)
    except FileNotFoundError as error:
        print(error, file=sys.stderr)
        return 2
    stale = []
    for path, text in files:
        target = root / path
        current = target.read_text(encoding="utf-8") if target.is_file() else None
        if current == text:
            continue
        if args.check:
            stale.append(path)
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        with open(target, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(text)
        stale.append(path)
    if args.check:
        if stale:
            print("Out of date: " + ", ".join(stale) + ". Run python .github/rulebook/ai_rules.py "
                  "and commit the files it writes.")
            return 1
        print(f"All {len(files)} AI rules files match AGENTS.md.")
        return 0
    print(f"Wrote {len(stale)} of {len(files)} AI rules files" + (f": {', '.join(stale)}" if stale else "."))
    return 0


if __name__ == "__main__":
    sys.exit(main())
