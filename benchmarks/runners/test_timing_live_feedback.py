import json
from pathlib import Path
import unittest

from timing_live_feedback import analyze, union_ms


class TimingTests(unittest.TestCase):
    def test_parallel_intervals_are_counted_once(self):
        self.assertEqual(union_ms([(1, 5), (2, 4), (4, 8), (9, 10)]), 8)
        with self.assertRaises(ValueError):
            union_ms([(3, 1)])

    def test_complete_disjoint_breakdown_and_duplicate_events(self):
        tool = {"type": "tool_use", "timestamp": 150, "part": {
            "id": "call", "tool": "read", "state": {
                "status": "completed", "time": {"start": 110, "end": 150}}}}
        events = [{"type": "step_start", "timestamp": 100}, tool, tool,
                  {"type": "step_finish", "timestamp": 160},
                  {"type": "step_start", "timestamp": 180},
                  {"type": "step_finish", "timestamp": 200}]
        result = analyze(events, 120)
        self.assertEqual(result["tool_union_ms"], 40)
        self.assertEqual(result["inter_step_gap_ms"], 20)
        self.assertEqual(result["within_step_outside_recorded_tools_ms"], 40)
        self.assertEqual(result["outside_event_span_ms"], 20)
        self.assertTrue(result["tool_timing_complete"])
        self.assertEqual(len(result["tools"]), 1)

    def test_unknown_tool_time_is_not_zero_or_measured_model_time(self):
        events = [{"type": "step_start", "timestamp": 100},
                  {"type": "tool_use", "timestamp": 150, "part": {
                      "id": "unknown", "state": {"status": "completed"}}},
                  {"type": "step_finish", "timestamp": 200}]
        result = analyze(events, 100)
        self.assertFalse(result["tool_timing_complete"])
        self.assertEqual(result["missing_tool_timings"], 1)
        with self.assertRaises(ValueError):
            analyze(events, 50)

    def test_published_replay_is_complete_and_additive(self):
        root = Path(__file__).resolve().parents[1]
        data = json.loads((root / "results/live-feedback-v1-timing/summary.json").read_text())
        self.assertEqual(len(data["rows"]), 10)
        self.assertEqual({r["task"] for r in data["rows"]}, {"LF1", "LF2", "LF3", "LF4", "LF6"})
        for arm in ("state", "browse"):
            total = data["totals"][arm]
            self.assertTrue(total["tool_timing_complete"])
            self.assertEqual(total["wall_ms"], sum(total[k] for k in (
                "tool_union_ms", "inter_step_gap_ms",
                "within_step_outside_recorded_tools_ms", "outside_event_span_ms")))
        self.assertEqual(data["totals"]["state"]["wall_ms"] - data["totals"]["browse"]["wall_ms"], 16059)


if __name__ == "__main__":
    unittest.main()
