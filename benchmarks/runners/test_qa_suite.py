"""Offline contract checks for the paired QA release suite."""
import json
import re
import unittest
from collections import Counter
from urllib.parse import urlsplit

import live_feedback as feedback


def suite(version):
    return json.loads((feedback.SUITE.parent / f"qa-combined-v{version}.json").read_text())


def live_tasks():
    zh = json.loads((feedback.SUITE.parent / "qa-zh-v1.json").read_text())
    return suite(2)["tasks"] + zh["tasks"]


class QaSuiteTests(unittest.TestCase):
    def test_version_and_coverage(self):
        baseline, candidate = suite(1), suite(2)
        self.assertEqual(candidate["id"], "qa-combined-v2")
        tasks = candidate["tasks"]
        indexed = {task["id"]: task for task in tasks}
        self.assertEqual(len(indexed), len(tasks))
        self.assertGreaterEqual(len(tasks), 24)
        hosts = Counter(urlsplit(task["root"]).hostname for task in tasks)
        self.assertGreaterEqual(len(hosts), 6)
        self.assertLessEqual(max(hosts.values()), len(tasks) // 2)
        self.assertEqual(set(candidate["sources"]), {f"https://{host}/" for host in hosts})
        for old in baseline["tasks"]:
            new = indexed[old["id"]]
            if old["id"] == "QA8":
                self.assertNotIn("301", feedback.agent_task(new)["goal"])
                new = {**new, "goal": old["goal"], "qa_steps": old["qa_steps"]}
            self.assertEqual(new, old)

    def test_tasks_and_admission_are_well_formed(self):
        for task in live_tasks():
            with self.subTest(task=task["id"]):
                self.assertTrue(task["qa"] and task["actions"] and task["goal"].strip())
                self.assertTrue(5 <= len(task["qa_steps"]) <= 20)
                self.assertTrue(all(step.strip() for step in task["qa_steps"]))
                self.assertEqual(urlsplit(task["root"]).scheme, "https")
                self.assertIn("admit", task)
                for spec in (task, feedback.admit_task(task)):
                    self.assertTrue(feedback.same_origin(task["root"], spec["source"]))
                    self.assertTrue(spec["fields"])
                    self.assertEqual(spec["fields"].keys(), spec["expected"].keys())
                    for name, field in spec["fields"].items():
                        self.assertTrue(field["selector"].strip())
                        if field.get("count"):
                            self.assertIs(type(spec["expected"][name]), int)
                        else:
                            self.assertGreaterEqual(re.compile(field["pattern"]).groups, 1)
                            self.assertTrue(spec["expected"][name].strip())
                prompt = feedback.agent_task(task)
                self.assertEqual(set(prompt["response_shape"]), set(task["expected"]) | {"url"})
                self.assertTrue(set(prompt).isdisjoint({"expected", "fields", "admit"}))

    def test_each_field_needs_both_answer_and_retained_evidence(self):
        for task in live_tasks():
            with self.subTest(task=task["id"]):
                answer = {**task["expected"], "url": task["source"]}
                page = {"values": task["expected"], "location": task["source"], "ready": "complete"}

                def verdict(reply, pages):
                    return feedback.judge(task, reply, pages, page)["status"]

                self.assertEqual(verdict(answer, [page]), "pass")
                self.assertEqual(verdict(answer, []), "fail")
                self.assertEqual(verdict(answer, None), "invalid")
                self.assertEqual(verdict({**answer, "note": "unexpected"}, [page]), "fail")
                for key in task["expected"]:
                    wrong = {**answer, key: "wrong"}
                    self.assertEqual(verdict(wrong, [page]), "fail")
                    self.assertIsNone(feedback.parse_answer(
                        [json.dumps(answer), json.dumps(wrong)], task["expected"]))
                    changed = {**page, "values": {**page["values"], key: None}}
                    self.assertEqual(verdict(answer, [changed]), "fail")
