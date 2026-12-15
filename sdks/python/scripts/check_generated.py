#!/usr/bin/env python3
"""Drift check: regenerate into a temp dir and diff against the committed layer."""
import runpy
import sys
from pathlib import Path

sys.argv = [str(Path(__file__).with_name("generate.py")), "--check", *sys.argv[1:]]
runpy.run_path(sys.argv[0], run_name="__main__")
