#!/usr/bin/env python3
"""Which CI jobs a change needs: the crates it affects, and whether anything has to build.

    python3 tools/ci/affected.py --base <sha> [--head HEAD] [--event pull_request]
                                 [--files-from FILE] [--repo DIR]
                                 [--github-output] [--summary]

