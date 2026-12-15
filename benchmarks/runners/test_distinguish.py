import unittest

from distinguish import analyze, choose, mask


class WitnessTests(unittest.TestCase):
    def test_unknown_does_not_distinguish_or_bridge(self):
        self.assertEqual(mask([False, None, True]), 0b010)
        rows = [{"id": n, "facts": {"value": {"kind": "text", "value": str(n)}},
                 "truncated_facts": [{"name": "value"}] if n else []} for n in range(2)]
        result = analyze(rows)
        self.assertEqual(result["unresolved"], 1)
        self.assertEqual(result["dropped_columns"], 0)

    def test_greedy_can_pay_for_a_redundant_field(self):
        # The cheap broad field leaves two pairs requiring both other fields.
        greedy, best = choose({"a": 0b111100, "b": 0b110010, "c": 0b001101},
                              {"a": 4, "b": 4, "c": 4})
        self.assertEqual(greedy, {"a", "b", "c"})
        self.assertEqual(best, {"b", "c"})

    def test_distinct_labels_do_not_preserve_a_requested_value(self):
        rows = [{"label": label, "facts": {"value": {"kind": "text", "value": value}}}
                for label, value in [("A", "red"), ("B", "blue")]]
        result = analyze(rows)
        self.assertEqual(result["unresolved"], 0)
        self.assertEqual(result["dropped_varying"], 1)
