import json
import unittest

import live_feedback as feedback
from publish_live_feedback import snapshot


class PublicationTests(unittest.TestCase):
    def setUp(self):
        self.suite = json.loads(feedback.SUITE.read_text())
        self.task = self.suite["tasks"][0]
        self.manifest = {"task_ids": [self.task["id"]]}
        page = {"location": self.task["source"], "values": self.task["expected"]}
        self.row = {"task": self.task["id"], "arm": "state",
                    "judgment": {"status": "pass", "reason": "exact grounded answer"},
                    "extracted_answer": {**self.task["expected"], "url": self.task["source"]},
                    "result": {"exit": 0, "stop_reason": None, "tokens": {"input": 42},
                               "wall_ms": 1, "tools": [], "outputs": ["PRIVATE SECRET"]},
                    "final_evidence": [page], "source_after": page}

    def test_partial_does_not_claim_complete_and_never_copies_outputs(self):
        data = snapshot(self.suite, self.manifest, [self.row], [])
        self.assertFalse(data["complete_valid_pairing"])
        self.assertEqual(data["aggregates"]["browse"]["unstarted"], 1)
        self.assertNotIn("PRIVATE SECRET", json.dumps(data))

    def test_pass_requires_original_grounded_evidence_and_unique_cell(self):
        with self.assertRaisesRegex(ValueError, "duplicate"):
            snapshot(self.suite, self.manifest, [self.row, self.row], [])
        self.row["final_evidence"] = []
        with self.assertRaisesRegex(ValueError, "oracle"):
            snapshot(self.suite, self.manifest, [self.row], [])

    def test_invalid_is_not_a_product_failure_and_overhead_is_separate(self):
        self.row["judgment"] = {"status": "invalid", "reason": "PRIVATE ERROR"}
        data = snapshot(self.suite, self.manifest, [self.row], [{"wall_ms": 12}])
        self.assertEqual(data["aggregates"]["state"]["failed"], 0)
        self.assertEqual(data["aggregates"]["state"]["invalid"], 1)
        self.assertFalse(data["complete_valid_pairing"])
        self.assertEqual(data["previous_invalid_overhead"], [{"wall_ms": 12}])
        self.assertNotIn("PRIVATE ERROR", json.dumps(data))

    def test_published_baseline_is_complete_with_preserved_failure_and_overhead(self):
        root = feedback.SUITE.parents[1] / "results/live-feedback-v1-baseline"
        data = json.loads((root / "summary.json").read_text())
        self.assertTrue(data["complete_valid_pairing"])
        self.assertEqual(len(data["rows"]), 12)
        self.assertEqual(len({(r["task"], r["arm"]) for r in data["rows"]}), 12)
        self.assertEqual(data["aggregates"]["state"]["passed"], 5)
        self.assertEqual(data["aggregates"]["browse"]["passed"], 6)
        failed = [(r["task"], r["arm"]) for r in data["rows"] if r["status"] == "fail"]
        self.assertEqual(failed, [("LF5", "state")])
        self.assertEqual(sum(r["retained_from"] is not None for r in data["rows"]), 7)
        self.assertEqual(len(data["previous_invalid_overhead"]), 1)
        self.assertEqual(data["previous_invalid_overhead"][0]["wall_ms"], 18878)
        for arm in ("state", "browse"):
            cells = [r for r in data["rows"] if r["arm"] == arm]
            self.assertEqual(sum(r["wall_ms"] for r in cells),
                             data["aggregates"][arm]["wall_ms_effective_cells"])
            self.assertEqual(sum(r["tool_calls"] for r in cells),
                             data["aggregates"][arm]["tool_calls_effective_cells"])
        index = json.loads((root / "raw-artifact-index.json").read_text())["files"]
        self.assertEqual(len(index), len({r["local_file"] for r in index}))
        for row in data["rows"]:
            self.assertNotIn("outputs", row)
            self.assertNotIn("texts", row)
            self.assertNotIn("result", row)


if __name__ == "__main__":
    unittest.main()
