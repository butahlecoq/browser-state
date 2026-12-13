import json
import unittest

from qa_steps import measurements


class StepTests(unittest.TestCase):
    def test_require_matched_steps_and_frozen_usage(self):
        start = {"type": "step_start", "timestamp": 10}
        finish = {"type": "step_finish", "timestamp": 14, "part": {"tokens": {
            "input": 1, "output": 2, "reasoning": 3, "cache": {"read": 4}}}}
        cost = dict(wall_ms=7, calls=0, recorded_tokens=6, tool_errors=0, eval=0, follow_up_reads=0)

        def replay(*events):
            return measurements("\n".join(map(json.dumps, events)).encode(), cost)

        self.assertEqual(replay(start, finish)["outside_event_span_ms"], 3)
        with self.assertRaisesRegex(ValueError, "unpaired"):
            replay(start, finish, start)
        with self.assertRaisesRegex(ValueError, "unpaired"):
            replay(finish, start)
        with self.assertRaisesRegex(ValueError, "disagree"):
            replay(start, finish, start, finish)
