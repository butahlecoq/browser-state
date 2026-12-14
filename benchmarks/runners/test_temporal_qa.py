import unittest

from decision_exposure import calls
from temporal_qa import audit
from test_decision_exposure import step


class TemporalTests(unittest.TestCase):
    def test_batch_is_one_boundary_and_a_peer_is_not_a_follow_up(self):
        requests = [{"action_id": i} for i in range(3)]
        items = [dict(req, dispatch="acknowledged", effect="satisfied",
                      evidence={"predicate": "value_equals"}) for req in requests[:2]]
        items.append(dict(requests[2], dispatch="unknown", effect="inconclusive"))
        batch = ("act_batch", {"items": requests}, {"items": items})
        events = [*step("a", 0, batch, ("read", {}, {})), *step("b", 3, ("eval", {}, {}))]
        counts = audit(list(calls(events)))
        self.assertEqual((counts["ack"], counts["local_yes"], counts["not_acknowledged"]), (2, 2, 1))
        self.assertEqual((counts["next_step"], counts["next_inspection"], counts["next_eval"]), (1, 0, 1))
        items.reverse()
        with self.assertRaises(ValueError):
            audit(list(calls(step("a", 0, batch))))

    def test_receipt_is_not_an_assertion(self):
        action = ("act", {"action_id": 0, "expect": {"op": "exists"}},
                  {"action_id": 0, "dispatch": "acknowledged", "effect": "satisfied",
                   "evidence": {"predicate": "value_equals"}, "expectation": {"result": "False"}})
        counts = audit(list(calls(step("a", 0, action))))
        self.assertEqual((counts["local_yes"], counts["local_yes_expect_False"]), (1, 1))
