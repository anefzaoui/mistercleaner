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


def line(run: dict) -> str:
    return f"The full run ({run['event']}) failed on main at {run['head_sha']}: {run['html_url']}"


def named_runs(texts: list[str]) -> set[int]:
    """The run ids the issues' texts and comments name (by the run's address)."""
    return {int(n) for t in texts for n in RUN_ADDRESS.findall(t or "")}


def to_report(current: dict, failed: list[dict], named: set[int]) -> list[dict]:
    """The failed runs on main that no issue names yet, oldest first, this run last. `failed`
    are the workflow's finished runs on main that failed; this run hasn't finished."""
    out = [r for r in failed
           if r["id"] != current["id"] and r["id"] not in named and r.get("event") in EVENTS
           and r.get("conclusion") == "failure" and r.get("head_branch") == "main"]
    out.sort(key=lambda r: (r.get("created_at", ""), r["id"]))
    if current["id"] not in named:  # a second attempt of a reported run: not again
        out.append(current)
    return out

