"""Tests of tools/ci/affected.py, standard library only:

    python3 -m unittest discover -s tools/ci/tests

Small workspaces are written to temporary folders for the crate graph; the last tests read this
repository itself, so a new file or crate that the analyzer can't judge fails here first.
"""

