import unittest

from replay_summary import summarize
from replay_live import verify_calls


class ReplaySummaryTests(unittest.TestCase):
    def test_completion_order_is_not_execution_order(self):
        events = [{"tool": "browser_state_state_" + name, "state": {"input": args}}
                  for name, args in [("expand", {"region": 2}), ("screenshot", {"state_id": 1})]]
        calls = [{"tool": "state_screenshot", "args": {"state_id": 1}, "error": None},
                 {"tool": "state_expand", "args": {"region": 2}, "error": None}]
        self.assertFalse(verify_calls(events, calls, "ab" * 32, "session"))
        calls[1]["args"]["region"] = 3
        with self.assertRaises(RuntimeError):
            verify_calls(events, calls, "ab" * 32, "session")

    def test_workflow_requires_exact_accounting_for_exploration(self):
        row = {"mode": "workflow", "agent": {"status": "pass"}, "source_after": True,
               "original_page": True, "replay_page": True, "calls": 3, "exploratory": [3],
               "replay_exit": 0, "replay": {"matched": 2, "total": 2, "llm_calls": 0,
               "status": "intents_matched", "omitted": [{"seq": 3}], "unverified": []}}
        report = summarize({"valid": row, "wrong_step": {**row, "exploratory": [4]},
                            "strict": {**row, "mode": "semantic"}})
        self.assertEqual(report["replayed_page_match"], 1)

    def test_partial_match_and_blocked_trace_do_not_earn_replay_credit(self):
        complete = {"agent": {"status": "pass"}, "source_after": True,
                    "original_page": True, "replay_page": True, "calls": 4,
                    "replay_exit": 0, "replay": {"matched": 4, "total": 4, "llm_calls": 0,
                    "status": "intents_matched", "unverified": [4]}}
        report = summarize({
            "a": complete,
            "b": {**complete, "replay": {"blocked": "unsupported"}, "replay_exit": 1},
            "c": {**complete, "replay_page": False},
            "d": {**complete, "source_after": False},
            "e": {**complete, "replay": {**complete["replay"], "matched": 3}},
            "f": {**complete, "agent": {"status": "fail"}},
        })
        self.assertEqual(report["agent_pass"], 4)
        self.assertEqual(report["playback_started"], 4)
        self.assertEqual(report["intents_matched"], 3)
        self.assertEqual(report["replayed_page_match"], 2)
        self.assertEqual(report["reproduced_agent_pass_page"], 1)
        self.assertEqual(report["replayed_with_unverified_effects"], 3)
