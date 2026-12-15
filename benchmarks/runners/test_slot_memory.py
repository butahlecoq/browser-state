import unittest

from slot_memory import canonical, pack, session, table, table_savings, unpack
from test_context_cost import turn


class SlotTests(unittest.TestCase):
    def test_only_future_steps_benefit_and_reset_forces_checkpoint(self):
        events = []
        for i in range(3):
            view = dict(state_id=i, observation_id=i + 1, surface="x" * 500)
            start, call, end = turn(str(i), canonical(view).decode())
            call["part"]["tool"] = "browser_state_state_observe"
            call["part"]["state"]["input"] = {"state_id": i - 1}
            events.extend([start, call, end])
        result = session(events)
        self.assertEqual(result["runs_hits"], 2)
        self.assertEqual(result["runs_bytes"], 2 * result["runs"])
        self.assertGreater(result["runs"], 0)
        self.assertEqual(result["reset2"], result["runs"])
        result = session([*events, *turn("last")])
        self.assertEqual(result["reset2"] * 3, result["runs"] * 2)

    def test_middle_edits_keep_types_order_and_omissions(self):
        fixed = [{"name": "測" * 100}]
        before = dict(state_id=1, observation_id=4, actions=fixed + [True] + fixed, title="old")
        for middle in ([], [1], [None, False], fixed * 2):
            after = dict(state_id=2, observation_id=5, actions=fixed + middle + fixed)
            delta = pack(before, after, True)
            self.assertIn("_copy", delta)
            self.assertEqual(canonical(unpack(before, delta)), canonical(after))
            self.assertIs(pack(before, after, False), after)

    def test_same_pin_different_view_is_not_a_base(self):
        base = dict(state_id=1, observation_id=4, surface="a" * 500)
        delta = pack(base, dict(base, observation_id=5), True)
        for wrong in (None, dict(base, surface="b" * 500), dict(base, observation_id=3)):
            with self.assertRaises(ValueError):
                unpack(wrong, delta)

    def test_nested_tables_do_not_coerce_absence_null_or_reordered_keys(self):
        rows = [{"long_column": i, "other": None} for i in range(20)]
        rows[1] = {"other": True, "long_column": "1"}
        value = [[rows, rows], [{"a": None}, {}]]
        self.assertGreater(table_savings(value), 0)
        self.assertEqual(canonical(table(table(value), True)), canonical(value))
        self.assertEqual(table_savings({"_rows": rows}), 0)
