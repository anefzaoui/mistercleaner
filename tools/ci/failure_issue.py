#!/usr/bin/env python3
"""Open, or add to, the one "CI failed on main" issue, for every failed full run on main.

    python3 tools/ci/failure_issue.py

Run by ci.yml's `failure issue` job when a push's or the nightly's run fails on main. That job runs
one at a time across runs (its concurrency group), so two runs can't both find no issue and both
open one. But the group keeps only one job running and one waiting: a third failed run close
behind replaces the waiting job, and that job's run would never be reported. So the job that runs
reports its own run and every failed run of the same workflow on main from the last days that no
such issue names yet: a run whose job was replaced is reported by the next one. A run is named
once: by its address, in the issues' text and comments.

Environment: GH_TOKEN (issues: write, actions: read), GITHUB_REPOSITORY, GITHUB_RUN_ID, and
GITHUB_API_URL (GitHub's own when unset). Standard library only.
"""

from __future__ import annotations

import json
import os
import re
import sys
import urllib.parse
import urllib.request
from datetime import datetime, timedelta, timezone

TITLE = "CI failed on main"
# The runs that report: main's pushes and the nightly. A manual run is watched by whoever ran it;
# a pull request's run shows on the pull request.
EVENTS = {"push", "schedule"}
# How far back a failed run is looked for. A reported run is named in an issue or a comment made
# after the run, so the same window finds it there.
DAYS = 7
RUN_ADDRESS = re.compile(r"/actions/runs/(\d+)")
# ci.yml's job names: the one result every run has, and the job that runs this script.
CI_OK = "ci-ok"
ISSUE_JOB = "failure issue"


def line(run: dict) -> str:
    return f"The full run ({run['event']}) failed on main at {run['head_sha']}: {run['html_url']}"


def named_runs(texts: list[str]) -> set[int]:
    """The run ids the issues' texts and comments name (by the run's address)."""
    return {int(n) for t in texts for n in RUN_ADDRESS.findall(t or "")}


def replaced(jobs: list[dict]) -> bool:
    """Whether a run that ended as cancelled failed first and had its issue job replaced in the
    queue: its ci-ok failed and its issue job was cancelled. A run a maintainer cancels has its
    issue job skipped instead (`!cancelled()`), and is no failure."""
    result = {j.get("name"): j.get("conclusion") for j in jobs}
    return result.get(CI_OK) == "failure" and result.get(ISSUE_JOB) == "cancelled"


def to_report(current: dict, failed: list[dict], named: set[int]) -> list[dict]:
    """The failed runs on main that no issue names yet, oldest first, this run last. `failed`
    are the workflow's finished runs on main that failed; this run hasn't finished."""
    out = [r for r in failed
           if r["id"] != current["id"] and r["id"] not in named and r.get("event") in EVENTS
           and r.get("head_branch") == "main"]
    out.sort(key=lambda r: (r.get("created_at", ""), r["id"]))
    if current["id"] not in named:  # a second attempt of a reported run: not again
        out.append(current)
    return out


def next_link(header: str | None) -> str | None:
    """The `rel="next"` address in a Link header."""
    for part in (header or "").split(","):
        m = re.match(r'\s*<([^>]+)>\s*;\s*rel="next"', part)
        if m:
            return m.group(1)
    return None


class Api:
    """GitHub's REST API, with the job's token."""

    def __init__(self, token: str, base: str = "https://api.github.com"):
        self.token, self.base = token, base.rstrip("/")

    def request(self, method: str, url: str, body: dict | None = None) -> tuple[object, str | None]:
        req = urllib.request.Request(
            url if url.startswith("https://") else self.base + url, method=method,
            data=json.dumps(body).encode("utf-8") if body is not None else None,
            headers={"Authorization": f"Bearer {self.token}",
                     "Accept": "application/vnd.github+json",
                     "X-GitHub-Api-Version": "2022-11-28", "User-Agent": "ci-failure-issue"})
        with urllib.request.urlopen(req, timeout=60) as resp:
            return json.loads(resp.read().decode("utf-8") or "null"), resp.headers.get("Link")

    def get(self, path: str) -> dict:
        return self.request("GET", path)[0]

    def get_all(self, path: str, params: dict[str, str], key: str | None = None) -> list[dict]:
        """Every page of a list (`key`: the list's name in an object, such as workflow_runs)."""
        out: list[dict] = []
        url: str | None = path + "?" + urllib.parse.urlencode(params)
        while url:
            data, link = self.request("GET", url)
            out += data[key] if key else data
            url = next_link(link)
        return out

    def post(self, path: str, body: dict) -> dict:
        return self.request("POST", path, body)[0]


def report(api: Api, repo: str, run_id: str, now: datetime) -> str:
    """Report this run and the failed runs not yet named; what was done, in one line."""
    current = api.get(f"/repos/{repo}/actions/runs/{run_id}")
    since = (now - timedelta(days=DAYS)).strftime("%Y-%m-%dT%H:%M:%SZ")
    def runs(conclusion: str) -> list[dict]:
        return api.get_all(f"/repos/{repo}/actions/workflows/{current['workflow_id']}/runs",
                           {"branch": "main", "status": conclusion, "created": f">={since}",
                            "exclude_pull_requests": "true", "per_page": "100"},
                           key="workflow_runs")

    # A run whose issue job was replaced in the queue may end as cancelled rather than failed
    # (its ci-ok failed either way): its jobs tell.
    failed = runs("failure")
    for r in runs("cancelled"):
        if r.get("event") in EVENTS and replaced(
                api.get_all(f"/repos/{repo}/actions/runs/{r['id']}/jobs",
                            {"filter": "latest", "per_page": "100"}, key="jobs")):
            failed.append(r)

    def ours(issues: list[dict]) -> dict[int, dict]:
        return {i["number"]: i for i in issues
                if i.get("title") == TITLE and "pull_request" not in i}

    # The open issue whatever its age, and every one changed in the window (closed ones too: a
    # run reported there before it was closed is not reported again). The issues themselves, not
    # a search: the search index can miss an issue opened seconds ago, by the job before this one.
    open_ = ours(api.get_all(f"/repos/{repo}/issues", {"state": "open", "per_page": "100"}))
    issues = {**ours(api.get_all(f"/repos/{repo}/issues",
                                 {"state": "all", "since": since, "per_page": "100"})), **open_}
    texts = [i.get("body") or "" for i in issues.values()]
    for n in sorted(issues):
        texts += [c.get("body") or "" for c in api.get_all(
            f"/repos/{repo}/issues/{n}/comments", {"since": since, "per_page": "100"})]

    runs = to_report(current, failed, named_runs(texts))
    if not runs:
        return f"run {run_id} is already reported: nothing to add"
    body = "\n\n".join(line(r) for r in runs)
    if open_:
        n = max(open_)  # the newest, as before
        api.post(f"/repos/{repo}/issues/{n}/comments", {"body": body})
        return f"added {len(runs)} run(s) to #{n}"
    issue = api.post(f"/repos/{repo}/issues", {"title": TITLE, "body": body})
    return f"opened #{issue.get('number')} with {len(runs)} run(s)"


def main() -> int:
    env = os.environ
    api = Api(env["GH_TOKEN"], env.get("GITHUB_API_URL") or "https://api.github.com")
    print(report(api, env["GITHUB_REPOSITORY"], env["GITHUB_RUN_ID"], datetime.now(timezone.utc)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
