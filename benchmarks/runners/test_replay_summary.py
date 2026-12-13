import unittest

from replay_summary import summarize


class ReplaySummaryTests(unittest.TestCase):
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
