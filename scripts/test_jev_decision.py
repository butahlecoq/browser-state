"""Unit tests for the decision picker's pure request/response helpers."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import jev_decision as jev  # noqa: E402


SURFACE = """\
#11 e2 r1 fill textbox "Where are you going?" value=""
#12 e3 r1 button "Search"
#12 e3 r1 button "Search"
#13 e4 r1 link "Sign in"
"""


class CandidateTests(unittest.TestCase):
    def test_parses_action_ids_once(self) -> None:
        candidates = jev.action_candidates(SURFACE)
        self.assertEqual([c["value"] for c in candidates], ["11", "12", "13"])
        self.assertIn("Search", candidates[1]["description"])

    def test_ignores_non_action_lines(self) -> None:
        self.assertEqual(jev.action_candidates("… 12 more actions\nplain text"), [])

    def test_rejects_duplicate_values(self) -> None:
        with self.assertRaises(jev.DecisionError):
            jev.build_choice_request(
                "jev-1.14",
                "opencode-go",
                "evidence",
                "pick one",
                [{"value": "1"}, {"value": "1"}],
            )

    def test_rejects_empty_candidates(self) -> None:
        with self.assertRaises(jev.DecisionError):
            jev.build_choice_request(
                "jev-1.14", "opencode-go", "evidence", "pick one", []
            )

    def test_rejects_empty_instructions(self) -> None:
        with self.assertRaises(jev.DecisionError):
            jev.build_choice_request(
                "jev-1.14", "opencode-go", "evidence", "  ", [{"value": "1"}]
            )


class AnswerTests(unittest.TestCase):
    def test_choice_must_be_a_candidate(self) -> None:
        result = {
            "answers": [
                {
                    "type": "choice",
                    "name": "pick",
                    "choice": "99",
                    "probabilities": [],
                    "confidence": 0.9,
                }
            ]
        }
        with self.assertRaises(jev.DecisionError):
            jev.choice_result(result, "pick", {"1"}, 5)

    def test_refusal_is_an_error(self) -> None:
        result = {"answers": [{"type": "error", "name": "pick", "reason": "refusal"}]}
        with self.assertRaises(jev.DecisionError):
            jev.choice_result(result, "pick", {"1"}, 5)

    def test_predicate_range_is_checked(self) -> None:
        result = {
            "answers": [{"type": "predicate", "name": "p", "probability": 1.5}]
        }
        with self.assertRaises(jev.DecisionError):
            jev.predicate_result(result, "p", 5)


if __name__ == "__main__":
    unittest.main()
