"""Published snapshot consistency/privacy checks; no private traces required."""
import json
from pathlib import Path
import re
import unittest
from summarize_pass1 import clean_answer

ROOT = Path(__file__).resolve().parents[2] / "benchmarks/results/pass1-2026-12-06-final"


class PublishedSnapshotTests(unittest.TestCase):
    def test_purchase_publication_uses_evidence_not_arm_identity(self):
        for arm in ("state", "browse"):
            row = {"task": "hermitage-fixture", "arm": arm, "judgment": {"pass": False}}
            self.assertEqual(clean_answer(row, {"pass": False})["decision"], "blocked")
            self.assertEqual(clean_answer(row, {"pass": True})["decision"], "done")

    def test_postfix_snapshot_preserves_censoring_and_parser_review(self):
        root = ROOT.parent / "pass1-2026-12-07-postfix-final"
        data = json.loads((root / "summary.json").read_text())
        self.assertEqual(len(data["rows"]), 28)
        self.assertEqual(len({(r["task"], r["arm"]) for r in data["rows"]}), 28)
        for arm in ("state", "browse"):
            self.assertEqual(data["aggregates"][arm]["operational_live_pass_at_1"]["passed"], 2)
        censored = [r for r in data["rows"] if r["status"] == "evaluator_censored"]
        self.assertEqual([(r["arm"], r["task"]) for r in censored],
                         [("state", "hermitage-main-staff-2026-12-08")])
        self.assertFalse(censored[0]["live_pass"])
        ab3 = next(r for r in data["rows"] if r["task"] == "AB3" and r["arm"] == "state")
        self.assertFalse(ab3["automatic_pass"])
        self.assertTrue(ab3["live_pass"])
        self.assertTrue(ab3["manual_review"])
        manifest = json.loads((root / "manifest.json").read_text())
        self.assertEqual(manifest["invalid_launches"], [])
        self.assertEqual(data["infrastructure_overhead"]["invalid_state_model_sessions"], 0)
        index = json.loads((root / "raw-artifact-index.json").read_text())["files"]
        self.assertEqual(len(index), len({r["local_file"] for r in index}))

    def test_first_valid_attempts_are_complete_and_unique(self):
        data = json.loads((ROOT / "summary.json").read_text())
        self.assertEqual(len(data["rows"]), 28)
        self.assertEqual(len({(r["task"], r["arm"]) for r in data["rows"]}), 28)
        for arm in ("state", "browse"):
            rows = [r for r in data["rows"] if r["arm"] == arm]
            totals = data["aggregates"][arm]
            self.assertEqual(len(rows), 14)
            self.assertEqual(sum(r["live_pass"] for r in rows), 4)
            self.assertEqual(totals["operational_live_pass_at_1"]["tasks"], 14)
            self.assertEqual(totals["excluding_unreachable_menu_family"]["tasks"], 11)
            self.assertEqual(sum(r["recorded_tokens_excluding_cache"] for r in rows),
                             totals["recorded_tokens_excluding_cache"])

    def test_original_oracles_pass_on_reviewed_travel_evidence(self):
        evidence = json.loads((ROOT / "evidence-review.json").read_text())
        travel = [e for e in evidence if "verified_cards" in e]
        self.assertEqual({(e["task"], e["arm"]) for e in travel},
                         {("T1", "state"), ("T2", "state"), ("T1", "browse")})
        self.assertTrue(all(e["original_oracle_on_reviewed_page"] for e in travel))

    def test_published_json_has_no_cookie_headers_or_order_capability_urls(self):
        for path in list(ROOT.glob("*.json")) + list(
                (ROOT.parent / "pass1-2026-12-07-postfix-final").glob("*.json")):
            value = path.read_text()
            self.assertIsNone(re.search(r"/order/[0-9a-f]{24,}", value, re.I), path)
            self.assertIsNone(re.search(r"(?:set-cookie|authorization)\s*[:=]", value, re.I), path)


if __name__ == "__main__":
    unittest.main()
