import unittest

from active_crash import baseline_ok, target


class ActiveCrashTests(unittest.TestCase):
    def test_only_diagnostic_allows_center_drift(self):
        first = dict(connected=True, value="false", center=True, hits=0)
        missed = dict(first, center=False)
        self.assertFalse(baseline_ok(first, missed, "false", False))
        self.assertTrue(baseline_ok(first, missed, "false", True))
        for invalid in [dict(first, connected=False), dict(first, hits=1),
                        dict(first, value="true"), {"matches": 2}]:
            self.assertFalse(baseline_ok(first, invalid, "false", True))

    def test_exact_action_must_be_unique_and_pinned(self):
        actions = [dict(id=0, role="button", kind="click", name="Menu")]
        view = dict(state_id=1, matched=1, candidates=[dict(actions=actions)])

        def find(state):
            return target(lambda *args, **kwargs: view, {"state_id": state}, "Menu", False)

        self.assertEqual(find(1), 0)
        self.assertIsNone(find(2))
        actions.append(dict(actions[0], id=1))
        self.assertIsNone(find(1))
