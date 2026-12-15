import json
from types import SimpleNamespace
import unittest
from unittest.mock import Mock

from catalog_relay import feedback
from dispatch_feedback import Store, final_status, metrics
from feedback_results import evidence


class FeedbackTests(unittest.TestCase):
    def test_unrelated_replies_are_never_reinterpreted(self):
        for dispatch, effect in (("unknown", "inconclusive"), ("acknowledged", "satisfied"),
                                 ("rejected", "inconclusive")):
            text = json.dumps(dict(dispatch=dispatch, effect=effect))
            block = {"text": text}
            self.assertFalse(feedback({"result": {"content": [block]}}, "explain"))
            self.assertEqual(block["text"], text)

    def test_note_does_not_change_other_evidence(self):
        body = dict(dispatch="acknowledged", effect="inconclusive", next={"url": "demo"})
        block = {"text": json.dumps(body)}
        self.assertTrue(feedback({"result": {"content": [block]}}, "explain"))
        actual = json.loads(block["text"])
        self.assertTrue(actual.pop("effect_note"))
        self.assertEqual(actual, body)

    def test_late_check_does_not_justify_a_repeat(self):
        result = metrics([("write", 1), ("write", 2), ("read", 2)], "done")
        self.assertTrue(result["read_after"])
        self.assertFalse(result["checked_before_repeat"])
        self.assertTrue(result["false_done"])

    def test_do_not_credit_a_claim_before_the_last_call(self):
        events = [dict(type="text", part=dict(text="done")), dict(type="tool_use")]
        self.assertEqual(final_status(events), "unparsed")
        self.assertEqual(final_status(events + [dict(type="text", part=dict(text="failed"))]), "failed")

    def test_summary_sensitivity_is_separate_from_primary_verdict(self):
        events = [dict(type="text", part=dict(text="Steps exhausted.\n\ndone"))]
        self.assertEqual(final_status(events), "unparsed")
        self.assertEqual(final_status(events, last_line=True), "done")

    def test_title_only_repeats_displayed_text(self):
        page = Mock()
        handler = SimpleNamespace(server=SimpleNamespace(titles=False), page=page)
        Store.page_with_title(handler, "Receipt", "<h1>Receipt</h1>")
        plain = page.call_args.args[0]
        handler.server.titles = True
        Store.page_with_title(handler, "Receipt", plain)
        self.assertEqual(page.call_args.args[0], "<title>Receipt</title>" + plain)

    def test_duplicate_feedback_intervention_invalidates_cell(self):
        output = json.dumps(dict(dispatch="acknowledged", effect="not_verified"))
        part = dict(tool="browser_state_act", state=dict(status="completed", output=output))
        event = dict(type="tool_use", part=part)
        with self.assertRaises(ValueError):
            evidence([event, event], "rename", "shelf")
