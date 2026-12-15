import unittest

from identity_frames import attempt, resolve
from pointer_pair import Browse


class IdentityTests(unittest.TestCase):
    def test_source_code_or_duplicate_refs_do_not_identify_a_child_field(self):
        field = '- textbox "First name:" [ref=f1a4]'
        replies = iter(['{"tab":1,"url":"x"}', '- code "First name:" [ref=e2]',
                        field + "\n" + field, "No match", field])
        driver = Browse(lambda *args: next(replies), "x")
        self.assertIsNone(resolve(driver, "First name:", "textbox", "fill"))
        self.assertEqual(resolve(driver, "First name:", "textbox", "fill")[0], "f1a4")

    def test_missing_domain_is_not_a_dispatch(self):
        class Stored:
            page = {"state_id": 1}

            def call(self, tool, **args):
                if tool != "find":
                    raise AssertionError("unexpected dispatch")
                action = dict(role="combobox", kind="select", name="Region", id=2)
                return dict(state_id=1, matched=1, shown=1, candidates=[dict(actions=[action])],
                            select_arguments={"items": [{"action_id": 3, "choices": [
                                {"label": "North", "value": "1"}]}]})

        driver = Stored()
        address = resolve(driver, "Region", "combobox", "select", "North")
        self.assertEqual(attempt(driver, address, "select"), {"source": "missing"})
