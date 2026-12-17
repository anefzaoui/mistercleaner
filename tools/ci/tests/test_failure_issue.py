"""Tests of tools/ci/failure_issue.py, standard library only, with a stand-in for GitHub's API:

    python3 -m unittest discover -s tools/ci/tests
"""

from __future__ import annotations

import sys
import unittest
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import failure_issue as fi  # noqa: E402

REPO = "owner/repo"
NOW = datetime(2026, 12, 17, 12, 0, tzinfo=timezone.utc)


def run(n: int, event: str = "push", conclusion: str | None = "failure",
        branch: str = "main") -> dict:
    return {"id": n, "event": event, "conclusion": conclusion, "head_branch": branch,
            "head_sha": f"{n:040x}", "workflow_id": 7,
            "html_url": f"https://github.com/{REPO}/actions/runs/{n}",
            "created_at": f"2026-12-17T10:{n:02d}:00Z"}


class FakeApi:
    """GitHub as the script reads it: one workflow's runs, the issues and their comments. It
    answers by path; the query is checked where a test cares."""

    def __init__(self, runs: list[dict], issues: list[dict] | None = None,
                 comments: dict[int, list[str]] | None = None):
        self.runs = {r["id"]: r for r in runs}
        self.issues = issues or []
        self.comments = comments or {}
        self.posted: list[tuple[str, dict]] = []
        self.queries: list[tuple[str, dict]] = []

    def get(self, path: str) -> dict:
        return self.runs[int(path.rsplit("/", 1)[1])]

    def get_all(self, path: str, params: dict[str, str], key: str | None = None) -> list[dict]:
        self.queries.append((path, params))
        if path.endswith("/actions/workflows/7/runs"):
            assert key == "workflow_runs"
            # Finished runs only, as GitHub filters them (status=failure is a conclusion).
            return [r for r in self.runs.values() if r["conclusion"] == params["status"]]
        if path.endswith("/issues"):
            return [i for i in self.issues if params["state"] in ("all", i["state"])]
        n = int(path.split("/issues/")[1].split("/")[0])
        return [{"body": b} for b in self.comments.get(n, [])]

    def post(self, path: str, body: dict) -> dict:
        self.posted.append((path, body))
        return {"number": 99}


def issue(n: int, body: str = "", state: str = "open", title: str = fi.TITLE) -> dict:
    return {"number": n, "title": title, "body": body, "state": state}


class ToReport(unittest.TestCase):
    def test_this_run_alone(self):
        self.assertEqual(fi.to_report(run(3, conclusion=None), [], set()),
                         [run(3, conclusion=None)])

    def test_failed_runs_not_named_come_first_oldest_first(self):
        got = fi.to_report(run(5, conclusion=None), [run(4), run(2), run(1)], {1})
        self.assertEqual([r["id"] for r in got], [2, 4, 5])

    def test_a_named_run_is_not_reported_again(self):
        self.assertEqual(fi.to_report(run(5), [run(5)], {5}), [])

    def test_other_events_branches_and_results_are_left(self):
        failed = [run(1, event="workflow_dispatch"), run(2, event="pull_request"),
                  run(3, branch="other"), run(4, conclusion="cancelled"), run(6, event="schedule")]
        got = fi.to_report(run(9, conclusion=None), failed, set())
        self.assertEqual([r["id"] for r in got], [6, 9])


class NamedRuns(unittest.TestCase):
    def test_run_addresses(self):
        texts = ["The full run (push) failed on main at abc: "
                 "https://github.com/o/r/actions/runs/123", None,
                 "see https://github.com/o/r/actions/runs/45/job/6 and runs/77"]
        self.assertEqual(fi.named_runs(texts), {123, 45})


class NextLink(unittest.TestCase):
    def test_next_page(self):
        header = ('<https://api.github.com/x?page=1>; rel="prev", '
                  '<https://api.github.com/x?page=3>; rel="next", '
                  '<https://api.github.com/x?page=9>; rel="last"')
        self.assertEqual(fi.next_link(header), "https://api.github.com/x?page=3")

    def test_last_page(self):
        self.assertIsNone(fi.next_link('<https://api.github.com/x?page=1>; rel="first"'))
        self.assertIsNone(fi.next_link(None))


if __name__ == "__main__":
    unittest.main()
