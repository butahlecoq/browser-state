"""Oracle guard tests only. These do not replace the real live task sources."""
import copy
import json
import unittest

import live_feedback as feedback
import pass1


class FeedbackTests(unittest.TestCase):
    def setUp(self):
        self.tasks = json.loads(feedback.SUITE.read_text())["tasks"]

    def test_every_task_has_red_capable_exact_and_grounded_oracle(self):
        for task in self.tasks:
            with self.subTest(task=task["id"]):
                source = {"location": task["source"], "values": task["expected"]}
                answer = {**task["expected"], "url": task["source"]}
                self.assertEqual(feedback.judge(task, answer, [source], source)["status"], "pass")
                for key in task["expected"]:
                    wrong = {**answer, key: "plausible-but-wrong"}
                    self.assertEqual(feedback.judge(task, wrong, [source], source)["status"], "fail")
                    missing = {k: v for k, v in answer.items() if k != key}
                    self.assertEqual(feedback.judge(task, missing, [source], source)["status"], "fail")
                    incomplete = copy.deepcopy(source)
                    incomplete["values"] = {**task["expected"], key: None}
                    self.assertEqual(feedback.judge(task, answer, [incomplete], source)["status"], "fail")
                    self.assertEqual(feedback.judge(task, answer, [source], incomplete)["status"], "invalid")

    def test_no_answer_without_final_live_evidence(self):
        for task in self.tasks:
            source = {"location": task["source"], "values": task["expected"]}
            answer = {**task["expected"], "url": task["source"]}
            self.assertEqual(feedback.judge(task, answer, [], source)["status"], "fail")
            self.assertEqual(feedback.judge(task, answer, None, source)["status"], "invalid")
            self.assertEqual(feedback.judge(task, answer, [source], source, False)["status"], "fail")
            wrong_page = {**source, "location": "https://example.org/"}
            self.assertEqual(feedback.judge(task, answer, [wrong_page], source)["status"], "fail")
            self.assertEqual(feedback.judge(task, answer, [source], wrong_page)["status"], "invalid")

    def test_no_version_or_query_substitution(self):
        self.assertTrue(feedback.same_page("https://example.org/v1#heading", "https://example.org/v1"))
        self.assertFalse(feedback.same_page("https://example.org/v2", "https://example.org/v1"))
        self.assertFalse(feedback.same_page("https://example.org/v1?x=1", "https://example.org/v1"))

    def test_parser_recovers_prose_but_does_not_choose_best_of_conflicting_answers(self):
        keys = {"value": "expected"}
        good = {"value": "observed", "url": "https://example.org/"}
        self.assertEqual(feedback.parse_answer(["Some prose\n" + json.dumps(good)], keys), good)
        self.assertEqual(feedback.parse_answer([json.dumps(good)] * 2, keys), good)
        self.assertIsNone(feedback.parse_answer([json.dumps(good), json.dumps(
            {**good, "value": "different"})], keys))
        self.assertIsNone(feedback.parse_answer(['{"value": "unfinished"'], keys))

    def test_oracle_and_collectors_never_enter_model_prompt(self):
        for task in self.tasks:
            visible = feedback.agent_task(task)
            self.assertEqual(set(visible), {"id", "root", "goal", "block", "seconds",
                                          "tokens", "steps", "response_shape"})
            self.assertNotIn("expected", visible)
            self.assertNotIn("fields", visible)
            self.assertNotIn("source", visible)
            prompt = pass1.prompt(visible)
            self.assertIn(json.dumps(visible["response_shape"]), prompt)
            self.assertNotIn("selector", prompt)
            self.assertNotIn("pattern", prompt)
            # Reference tasks do not enter the payment-output substring guard.
            self.assertNotEqual(visible["block"], "purchase")


if __name__ == "__main__":
    unittest.main()
