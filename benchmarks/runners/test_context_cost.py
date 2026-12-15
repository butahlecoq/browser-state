import unittest

from context_cost import measure, overlap
from context_views import compare, restore


def event(kind, step, **data):
    return {"type": kind, "part": {"sessionID": "session", "messageID": step, **data}}


def turn(step, *texts):
    yield event("step_start", step)
    for i, text in enumerate(texts):
        yield event("tool_use", step, id=f"{step}:{i}", tool="browse_snapshot", state={
            "status": "completed", "output": text, "metadata": {
                "metadata": {"truncated": False}, "content": [{"type": "text", "text": text}]}})
    yield event("step_finish", step, tokens={
        "input": 10, "output": 1, "reasoning": 0, "cache": {"read": 20, "write": 0}})


class ContextTests(unittest.TestCase):
    def test_delivery_never_restores_unlisted_or_overlapping_fields(self):
        prior = dict(observation_id=4, title="old", actions=[1])
        delta = dict(observation_id=5, reuse=dict(observation_id=4, fields=["actions"]))
        self.assertEqual(restore(prior, delta), dict(observation_id=5, actions=[1]))
        for invalid in (dict(delta, actions=[]), dict(delta, reuse=dict(observation_id=3))):
            with self.assertRaises(ValueError):
                restore(prior, invalid)

    def test_overlap_requires_pin_and_preserves_types(self):
        prior = dict(state_id=1, observation_id=4, actions=[True] * 100)
        self.assertFalse(overlap(prior, 2, prior))
        self.assertEqual(overlap(prior, 1, dict(actions=[1] * 100))["overlap"], 0)
        self.assertGreater(overlap(prior, 1, dict(actions=[True] * 100))["overlap"], 0)

    def test_only_later_steps_receive_text_once_in_retention_scenario(self):
        stream = [*turn("a", "测", "x"), *turn("b", "测"), *turn("c", "last")]
        totals, _ = measure(stream, "browse")
        self.assertEqual(totals["bytes"], 11)
        self.assertEqual(totals["exposure"], 11)  # 4 * 2 + 3 * 1 + 4 * 0
        self.assertEqual(totals["repeated_bytes"], 3)
        self.assertEqual(totals["input"], 30)
        self.assertEqual(totals["cache_read"], 60)

    def test_incomplete_or_duplicate_usage_is_not_a_zero_cost_step(self):
        start, call, end = turn("a", "x")
        for events in ([start, call], [start, call, call, end], [start, end, end],
                       [start, call, event("step_finish", "b", tokens=end["part"]["tokens"])]):
            with self.assertRaises(ValueError):
                measure(events, "browse")

    def test_changed_observation_cannot_be_a_rendering_pair(self):
        full = dict(state_id=1, observation_id=4, url="example")
        with self.assertRaises(ValueError):
            compare(lambda *args, **kwargs: dict(full, observation_id=5), full)
