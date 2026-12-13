import json
import unittest

from check import ROOT, matrix


class EvidenceTests(unittest.TestCase):
    def test_incomplete_or_mismatched_evidence_is_not_a_comparison(self):
        suite = (ROOT / "benchmarks/tasks/qa-combined-v2.json").read_bytes()
        data = json.loads((ROOT / "docs/reports/agent-experience-2026-12-13.json").read_bytes())
        first, *rest = data["cells"]
        for cells in (rest, [first, first, *rest], [{**first, "status": "invalid"}, *rest],
                      [{**first, "usage_complete": False}, *rest]):
            with self.assertRaises(ValueError):
                matrix(2, {**data, "cells": cells}, suite)
        with self.assertRaisesRegex(ValueError, "suite mismatch"):
            matrix(2, data, suite + b"\n")
