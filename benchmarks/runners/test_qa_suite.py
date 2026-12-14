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
    return suite(2)["tasks"] + zh["tasks"] + multilingual() + domains()


def domains():
    return json.loads((feedback.SUITE.parent / "qa-domains-v1.json").read_text())["tasks"]


def multilingual():
    return json.loads((feedback.SUITE.parent / "qa-i18n-v1.json").read_text())["tasks"]


class QaSuiteTests(unittest.TestCase):
    def test_domain_transfer_requires_distinct_hosts_and_one_cited_result(self):
        tasks = domains()
        self.assertEqual(len(tasks), 5)
        for key in ("id", "locale", "goal"):
            self.assertEqual(len({t[key] for t in tasks}), len(tasks))
        self.assertEqual(len({urlsplit(t["root"]).hostname for t in tasks}), len(tasks))
        for task in tasks:
            initial = {"location": task["source"], "ready": "complete", "values": task["admit"]["expected"]}
            url = task["source"] + ("?filter=1" if task.get("cite_retained_page") else "")
            page = {**initial, "location": url, "values": task["expected"]}
            answer = {**task["expected"], "url": url}
            self.assertEqual(feedback.judge(task, answer, [page], initial)["status"], "pass")
            for other in (initial, {**page, "location": url + "?other"}, {**page, "ready": "loading"}):
                self.assertEqual(feedback.judge(task, answer, [other], initial)["status"], "fail")

    def test_dropping_a_nonjoiner_is_not_an_exact_round_trip(self):
        task = next(t for t in multilingual() if t["locale"] == "fa")
        original = task["expected"]
        altered = {**original, "lower": original["lower"].replace("\u200c", "")}
        page = {"values": original, "location": task["source"], "ready": "complete"}
        initial = {**page, "values": task["admit"]["expected"]}
        answer = {**original, "url": task["source"]}
        self.assertEqual(feedback.judge(task, {**answer, **altered}, [page], initial)["status"], "fail")
        self.assertEqual(feedback.judge(task, answer, [{**page, "values": altered}], initial)["status"], "fail")

    def test_language_matrix_rejects_wrong_locale_and_unfinished_pages(self):
        tasks = multilingual()
        common = {"en", "ja", "ko", "es", "pt-br"}
        self.assertEqual(len(tasks), 11)
        for family, locales in [("PY", common | {"fa"}), ("DJ", common)]:
            rows = [t for t in tasks if t["family"] == family]
            self.assertEqual({t["locale"] for t in rows}, locales)
            self.assertEqual(len({t["goal"] for t in rows}), 1)
            for task in rows:
                page = {"values": task["expected"], "location": task["source"], "ready": "complete"}
                initial = {**page, "values": task["admit"]["expected"]}
                answer = {**task["expected"], "url": task["source"]}
                other = next(t["source"] for t in rows if t != task)
                for bad in [initial, {**page, "location": other}, {**page, "ready": "loading"}]:
                    self.assertEqual(feedback.judge(task, answer, [bad], initial)["status"], "fail")
                self.assertEqual(feedback.judge(task, {**answer, "url": other}, [page], initial)["status"], "fail")
                self.assertEqual(feedback.judge(task, answer, [page], {**initial, "location": other})["status"], "invalid")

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
                    source = {**page, "values": feedback.admit_task(task)["expected"]}
                    return feedback.judge(task, reply, pages, source)["status"]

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
