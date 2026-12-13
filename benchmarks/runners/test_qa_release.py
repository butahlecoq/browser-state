"""Offline evidence checks. Synthetic rows exercise the publisher, never count as QA runs."""
import copy
import json
import unittest

import qa_release as release


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.suite = json.loads(release.SUITE.read_text())
        self.manifest = {"suite": self.suite["id"],
                         "task_ids": [t["id"] for t in self.suite["tasks"]]}
        self.rows = []
        for task in self.suite["tasks"]:
            page = {"location": task["source"], "values": task["expected"], "ready": "complete"}
            for arm in release.ARMS:
                prefix = "browser_state_state_" if arm == "state" else "browse_"
                self.rows.append({
                    "task": task["id"], "arm": arm,
                    "judgment": {"status": "pass", "reason": "PRIVATE"},
                    "source_after": page, "final_evidence": [copy.deepcopy(page)],
                    "result": {"exit": 0, "stop_reason": None, "wall_ms": 5,
                               "texts": [json.dumps({**task["expected"], "url": task["source"]})],
                               "tokens": {"input": 1, "output": 2, "reasoning": 3, "private": "PRIVATE"},
                               "tools": [{"tool": "browser_state_state_act", "status": "error"},
                                         {"tool": prefix + "eval", "status": "completed",
                                          "input": "PRIVATE"}]},
                })

    def publish(self):
        return release.report(self.suite, self.manifest, self.rows)

    def test_complete_pairs_keep_failures_and_export_only_counts(self):
        self.rows[0]["result"]["texts"] = ["PRIVATE"]
        self.rows[0]["judgment"]["status"] = "fail"
        data = self.publish()
        self.assertTrue(data["complete_valid_pairing"])
        self.assertEqual(data["totals"]["state"]["fail"], 1)
        self.assertNotIn("PRIVATE", json.dumps(data))
        self.assertEqual(data["cells"][0]["cost"], {
            "calls": 2, "tool_errors": 1, "eval": 1, "follow_up_reads": 1,
            "recorded_tokens": 6, "wall_ms": 5})

    def test_missing_invalid_duplicate_and_subset_are_not_complete(self):
        self.rows.pop()
        self.rows[0] = {**self.rows[0], "judgment": {"status": "invalid"}}
        data = self.publish()
        self.assertFalse(data["complete_valid_pairing"])
        self.assertEqual(data["totals"]["browse"]["unstarted"], 1)
        self.assertEqual(data["totals"]["state"]["invalid"], 1)
        self.rows.append(copy.deepcopy(self.rows[0]))
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.publish()
        self.manifest["task_ids"].pop()
        with self.assertRaisesRegex(ValueError, "inventory"):
            self.publish()

    def test_forged_pass_and_other_tab_cannot_survive_recheck(self):
        self.rows[0]["final_evidence"] = []
        self.rows[1]["result"]["texts"] = ["no answer"]
        self.rows[2]["final_evidence"][0]["location"] += "?another"
        self.rows[3]["result"]["tools"] = []
        data = self.publish()
        self.assertFalse(data["complete_valid_pairing"])
        self.assertEqual(sum(r["false_success"] for r in data["totals"].values()), 4)
