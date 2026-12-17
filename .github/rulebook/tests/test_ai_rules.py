"""Tests for .github/rulebook/ai_rules.py. Run: python -m unittest discover -s .github/rulebook/tests"""
import contextlib
import importlib.util
import io
import pathlib
import tempfile
import unittest

HERE = pathlib.Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("ai_rules", HERE.parent / "ai_rules.py")
ai_rules = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ai_rules)

SOURCE = """# Rules for AI assistants

Read [CONTRIBUTING.md](CONTRIBUTING.md) and [the verify skill](.claude/skills/verify/SKILL.md#run-it).
See [below](#rules), [AI Rulebook](https://github.com/anefzaoui/ai-rulebook), [mail](mailto:a@example.org),
[root](/docs/x.md) and ![a picture](docs/pic.png "title").
"""


def run(root, *args):
    out = io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
        code = ai_rules.main(["--root", str(root), *args])
    return code, out.getvalue()


class Relink(unittest.TestCase):
    def test_root_file_keeps_links(self):
        self.assertEqual(ai_rules.relink(SOURCE, 0), SOURCE)

    def test_nested_file_gets_relative_links_fixed(self):
        text = ai_rules.relink(SOURCE, 2)
        self.assertIn("](../../CONTRIBUTING.md)", text)
        self.assertIn("](../../.claude/skills/verify/SKILL.md#run-it)", text)
        self.assertIn('](../../docs/pic.png "title")', text)

    def test_absolute_targets_untouched(self):
        text = ai_rules.relink(SOURCE, 1)
        for kept in ("](#rules)", "](https://github.com/anefzaoui/ai-rulebook)",
                     "](mailto:a@example.org)", "](/docs/x.md)"):
            self.assertIn(kept, text)

    def test_unfilled_slot_untouched(self):
        slot = "{" * 2 + "GITHUB_URL" + "}" * 2  # built, so the setup script leaves it alone
        self.assertIn(f"]({slot}/x)", ai_rules.relink(f"[a]({slot}/x)", 3))


class Generate(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.tmp.name)
        (self.root / "AGENTS.md").write_text(SOURCE, encoding="utf-8")

    def tearDown(self):
        self.tmp.cleanup()

    def test_writes_every_target_then_check_passes(self):
        code, out = run(self.root)
        self.assertEqual(code, 0, out)
        for path, _tool, front in ai_rules.TARGETS:
            text = (self.root / path).read_text(encoding="utf-8")
            if front:
                self.assertTrue(text.startswith(front), path)
            self.assertIn("Made from AGENTS.md", text, path)
            self.assertIn("# Rules for AI assistants", text, path)
        self.assertIn("read: [AGENTS.md]", (self.root / ".aider.conf.yml").read_text(encoding="utf-8"))
        self.assertEqual(run(self.root, "--check")[0], 0)

    def test_front_matter_is_the_first_line(self):
        run(self.root)
        mdc = (self.root / ".cursor/rules/project.mdc").read_text(encoding="utf-8")
        self.assertTrue(mdc.startswith("---\n"))

    def test_links_fit_each_folder(self):
        run(self.root)
        self.assertIn("](CONTRIBUTING.md)", (self.root / "CLAUDE.md").read_text(encoding="utf-8"))
        self.assertIn("](../CONTRIBUTING.md)",
                      (self.root / ".github/copilot-instructions.md").read_text(encoding="utf-8"))
        self.assertIn("](../../CONTRIBUTING.md)",
                      (self.root / ".openhands/microagents/repo.md").read_text(encoding="utf-8"))

    def test_check_names_a_stale_file_and_writes_nothing(self):
        run(self.root)
        (self.root / "AGENTS.md").write_text(SOURCE + "\nA new rule.\n", encoding="utf-8")
        before = (self.root / "GEMINI.md").read_text(encoding="utf-8")
        code, out = run(self.root, "--check")
        self.assertEqual(code, 1)
        self.assertIn("GEMINI.md", out)
        self.assertEqual((self.root / "GEMINI.md").read_text(encoding="utf-8"), before)

    def test_hand_edit_of_a_generated_file_is_caught(self):
        run(self.root)
        with open(self.root / ".clinerules", "a", encoding="utf-8") as handle:
            handle.write("an edit by hand\n")
        code, out = run(self.root, "--check")
        self.assertEqual(code, 1)
        self.assertIn(".clinerules", out)

    def test_crlf_checkout_still_matches(self):
        run(self.root)
        path = self.root / "QWEN.md"
        path.write_bytes(path.read_bytes().replace(b"\n", b"\r\n"))
        self.assertEqual(run(self.root, "--check")[0], 0)

    def test_second_run_writes_nothing(self):
        run(self.root)
        code, out = run(self.root)
        self.assertEqual(code, 0)
        self.assertIn("Wrote 0 of", out)

    def test_missing_source_is_exit_2(self):
        (self.root / "AGENTS.md").unlink()
        code, out = run(self.root, "--check")
        self.assertEqual(code, 2)
        self.assertIn("AGENTS.md", out)

    def test_every_target_path_is_unique_and_relative(self):
        paths = [p for p, _t, _f in ai_rules.TARGETS] + [ai_rules.AIDER[0]]
        self.assertEqual(len(paths), len(set(paths)))
        for path in paths:
            self.assertFalse(path.startswith("/") or ".." in path, path)


if __name__ == "__main__":
    unittest.main()
