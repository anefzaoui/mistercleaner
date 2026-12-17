"""Tests of tools/ci/affected.py, standard library only:

    python3 -m unittest discover -s tools/ci/tests

Small workspaces are written to temporary folders for the crate graph; the last tests read this
repository itself, so a new file or crate that the analyzer can't judge fails here first.
"""

from __future__ import annotations

import contextlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import affected  # noqa: E402

REPO = Path(__file__).resolve().parents[3]


