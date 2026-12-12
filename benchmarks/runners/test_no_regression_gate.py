"""Structural checks for the no-regression gate.

The gate file is the machine-readable baseline that S7.9 will enforce. Until the
runner exists, this test keeps the file honest: every suite has a pinned
baseline arm, the rules point at arms that exist, and the product guarantees
(false success, zero-LLM replay) cannot be silently dropped.
"""

from __future__ import annotations

import json
import unittest
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
GATE = ROOT / "benchmarks" / "gates" / "no-regression-v1.json"
SPEC = ROOT / "docs" / "spec-state-layer-v1.ru.md"


class NoRegressionGateTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.gate = json.loads(GATE.read_text(encoding="utf-8"))

    def test_schema_and_pin(self) -> None:
        self.assertEqual(
            self.gate["schema"], "browser-state/no-regression-gate/v1"
        )
        date.fromisoformat(self.gate["pinned_at"])
        self.assertEqual(self.gate["candidate"], "browse+state-layer")
        self.assertIsInstance(self.gate["activation"]["issue"], int)

    def test_spec_exists(self) -> None:
        self.assertTrue(SPEC.exists(), f"missing spec: {SPEC}")
        self.assertIn(
            "no-regression-v1.json", SPEC.read_text(encoding="utf-8")
        )

    def test_suites_have_a_pinned_baseline_arm(self) -> None:
        suites = self.gate["suites"]
        self.assertGreaterEqual(len(suites), 3)
        for name, suite in suites.items():
            with self.subTest(suite=name):
                self.assertIn("baseline_arm", suite)
                self.assertIn(suite["baseline_arm"], suite["arms"])
                self.assertIn(suite["severity"], {"blocker", "report_only"})

    def test_counts_are_consistent(self) -> None:
        for name, suite in self.gate["suites"].items():
            for arm_name, arm in suite["arms"].items():
                with self.subTest(suite=name, arm=arm_name):
                    self.assertGreater(arm["total"], 0)
                    self.assertGreaterEqual(arm["completed"], 0)
                    self.assertLessEqual(arm["completed"], arm["total"])
                    for metric in ("wall_s", "tokens_k", "calls"):
                        if metric in arm:
                            self.assertGreater(arm[metric], 0)

    def test_ratio_rules_reference_an_existing_arm(self) -> None:
        rules = self.gate["rules"]
        for rule_name, rule in rules.items():
            if rule["type"] != "max_ratio":
                continue
            with self.subTest(rule=rule_name):
                self.assertGreater(rule["ratio"], 0)
                for suite_name, suite in self.gate["suites"].items():
                    if rule.get("skip_if_missing") and suite["severity"] != "blocker":
                        continue
                    if rule["baseline"] not in suite["arms"]:
                        # report-only suites may not carry the arm yet
                        if suite["severity"] == "blocker":
                            self.fail(
                                f"suite {suite_name} has no arm {rule['baseline']}"
                            )

    def test_completion_is_no_loss(self) -> None:
        completion = self.gate["rules"]["completion"]
        self.assertEqual(completion["type"], "no_lost_task")
        self.assertEqual(completion["severity"], "blocker")
        for name, suite in self.gate["suites"].items():
            with self.subTest(suite=name):
                if suite["severity"] == "report_only":
                    continue
                self.assertIn(completion["baseline"], suite["arms"])

    def test_replay_is_zero_llm_and_bounded(self) -> None:
        replay = self.gate["rules"]["replay"]
        self.assertEqual(replay["type"], "min_ratio_of_live")
        self.assertEqual(replay["max_llm_calls"], 0)
        self.assertGreater(replay["ratio"], 0)
        self.assertLessEqual(replay["ratio"], 1)

    def test_false_success_is_zero(self) -> None:
        rule = self.gate["rules"]["false_success"]
        self.assertEqual(rule["type"], "max_absolute")
        self.assertEqual(rule["max"], 0)

    def test_oracle_commands_are_pinned(self) -> None:
        commands = self.gate["rules"]["oracle"]["commands"]
        self.assertIn("cargo test --workspace", commands)
        self.assertIn("cargo test -p state-harness --test scenarios", commands)


if __name__ == "__main__":
    unittest.main()
