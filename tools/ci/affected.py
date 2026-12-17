#!/usr/bin/env python3
"""Which CI jobs a change needs: the crates it affects, and whether anything has to build.

    python3 tools/ci/affected.py --base <sha> [--head HEAD] [--event pull_request]
                                 [--files-from FILE] [--repo DIR]
                                 [--github-output] [--summary]

Ported from Mister Download Manager's tools/ci/affected.py and cut to what Mister Cleaner has: one
system (Windows) and Rust crates only. Like Chromium's `gn analyze`, the changed files are mapped
to the crates that own them or read them, then to every crate that depends on those (the
workspace's manifests, dev-dependencies included).
