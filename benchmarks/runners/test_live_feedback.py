"""Oracle guard tests only. These do not replace the real live task sources."""
import copy
import hashlib
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import live_feedback as feedback
import pass1


class FeedbackTests(unittest.TestCase):
    def setUp(self):
        self.tasks = json.loads(feedback.SUITE.read_text())["tasks"]

    def test_goal_only_tasks_preserve_regional_oracles_without_qa_instructions(self):
        def inventory(name):
            return json.loads((feedback.SUITE.parent / f"{name}.json").read_text())["tasks"]

        for goal, qa in zip(inventory("goals-domains-v1"), inventory("qa-domains-v1"), strict=True):
            self.assertEqual(goal["id"], "GOAL-" + qa["id"])
            self.assertNotIn("qa_steps", goal)
            for key in ("root", "source", "expected", "fields", "admit", "stay_on_page", "cite_retained_page"):
                self.assertEqual(goal.get(key), qa.get(key))
            prompt = pass1.prompt(feedback.agent_task(goal))
            self.assertIn(goal["goal"], prompt)
            self.assertNotIn("QA scenario", prompt)
            self.assertNotIn("submit this form", prompt)
            self.assertNotIn("selector", prompt)

    def test_independent_pairs_keep_order_and_incomplete_denominator(self):
        tasks = self.tasks[:2]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "target/debug").mkdir(parents=True)
            (root / "target/debug/state-harness").write_bytes(b"test")
            args = SimpleNamespace(out=root, recover_from=None, endpoint="test")
            manifest = {"independent_pairs": True, "unavailable": [tasks[0]["id"]]}
            with patch.object(pass1, "REPO", root), patch.object(pass1, "cdp", return_value=[{}]), \
                    patch.object(feedback.subprocess, "run", return_value=SimpleNamespace(stdout="", returncode=0)), \
                    patch.object(feedback.urllib.request, "urlopen", return_value=io.StringIO('{"webSocketDebuggerUrl":"ws://test"}')), \
                    patch.object(pass1, "start_viewport_guard", return_value=lambda: None), \
                    patch.object(pass1, "pages", return_value=[]), patch.object(feedback, "probe", return_value={}), \
                    patch.object(pass1, "execute") as execute:
                self.assertEqual(feedback.run(args, tasks, manifest), 2)
                execute.assert_not_called()
            rows = json.loads((root / "summary.json").read_text())
            self.assertEqual([r["arm"] for r in rows], ["browse", "state"])
            self.assertTrue(all(r["judgment"]["status"] == "invalid" for r in rows))
            metrics = json.loads((root / "metrics.json").read_text())
            self.assertEqual(metrics["requested_cells"], 4)
            self.assertFalse(metrics["complete_valid_pairing"])

    def test_root_probe_waits_past_unknown_body_and_partial_header(self):
        task = self.tasks[3]
        pages = [
            {"location": task["root"], "ready": "loading", "heading": "", "values": {"body": None}},
            {"location": task["root"], "ready": "interactive", "heading": "",
             "values": {"body": "PostgreSQL navigation header " * 5}},
            {"location": task["root"], "ready": "complete",
             "heading": "Chapter 9. Functions and Operators",
             "values": {"body": "Actual chapter contents " * 10}},
        ]
        with patch.object(feedback.pass1, "cdp", side_effect=[
                [{"targetId": "owned-probe"}], [{}, {}], [{}]]) as cdp, \
                patch.object(feedback, "extract", side_effect=pages) as extract, \
                patch.object(feedback.time, "sleep"):
            result = feedback.root_probe("endpoint", task)
        self.assertEqual(result, pages[-1])
        self.assertEqual(extract.call_count, 3)
        self.assertEqual(cdp.call_args.args[1][0]["params"]["targetId"], "owned-probe")

    def test_close_target_ignores_a_target_that_already_vanished(self):
        with patch.object(feedback.pass1, "cdp",
                          side_effect=RuntimeError("No target with given id found")):
                feedback.close_target("endpoint", "gone")

    def test_only_invalid_admission_is_rechecked_and_still_needs_two_witnesses(self):
        tasks = [{**task, "actions": True} for task in self.tasks[:2]]
        first, second = [{"location": t["source"], "values": t["expected"]} for t in tasks]
        missing = {**first, "values": {}}
        with tempfile.TemporaryDirectory() as tmp, \
                patch.object(feedback, "probe", side_effect=[missing, missing, second, second,
                                                           first, missing]) as probe, \
                patch.object(feedback, "root_probe", return_value={"values": {"body": "ok"}}):
            admitted = feedback.admit_sources(SimpleNamespace(endpoint="test", out=Path(tmp)), tasks)
        self.assertEqual(probe.call_count, 6)
        self.assertTrue(admitted[tasks[1]["id"]]["admitted"])
        failed = admitted[tasks[0]["id"]]
        self.assertFalse(failed["admitted"])
        self.assertFalse(failed["previous_invalid"]["admitted"])
        with patch.object(feedback.pass1, "cdp",
                          side_effect=RuntimeError("other CDP failure")):
            with self.assertRaises(RuntimeError):
                feedback.close_target("endpoint", "still-there")

    def test_readiness_does_not_confuse_unknown_with_expected_none(self):
        task = {**self.tasks[0], "availability_only": True, "expected": {"body": None}}
        page = {"location": task["source"], "ready": "complete", "heading": "Header",
                "values": {"body": None}}
        self.assertFalse(feedback.probe_ready(task, page))
        page["values"]["body"] = "navigation only"
        page["heading"] = ""
        self.assertFalse(feedback.probe_ready(task, page))
        page["values"]["body"] = "Actual page content with enough text to prove the document loaded."
        self.assertTrue(feedback.probe_ready(task, page))
        page["ready"] = "loading"
        self.assertFalse(feedback.probe_ready(task, page))

    def test_recovery_retains_valid_failures_without_any_model_rerun(self):
        task = self.tasks[0]
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            prior, out = root / "prior", root / "out"
            prior.mkdir()
            out.mkdir()
            (prior / "state-harness-frozen").write_bytes(b"frozen test executable")
            manifest = {"task_ids": [task["id"]], "suite_sha256": "frozen-suite",
                        "model": "same-model", "endpoint": "endpoint", "limits": {},
                        "pass1_sha256": "same-runner-helper",
                        "binary_sha256": hashlib.sha256(b"frozen test executable").hexdigest()}
            (prior / "manifest.json").write_text(json.dumps(manifest))
            rows = [{"task": task["id"], "arm": arm, "judgment": {
                "status": status, "reason": "original valid result"}}
                for arm, status in (("state", "fail"), ("browse", "pass"))]
            (prior / "summary.json").write_text(json.dumps(rows))
            args = SimpleNamespace(out=out, recover_from=prior, endpoint="endpoint", model="same-model")
            with patch.object(feedback.pass1, "cdp", return_value=[{}]), \
                    patch.object(feedback.subprocess, "run",
                                 return_value=SimpleNamespace(stdout="version", returncode=0)), \
                    patch.object(feedback.urllib.request, "urlopen",
                                 return_value=io.StringIO('{"webSocketDebuggerUrl":"ws://test"}')), \
                    patch.object(feedback.pass1, "start_viewport_guard", return_value=lambda: None), \
                    patch.object(feedback.pass1, "execute") as execute:
                self.assertEqual(feedback.run(args, [task], dict(manifest)), 0)
                execute.assert_not_called()
            retained = json.loads((out / "summary.json").read_text())
            self.assertEqual([r["judgment"]["status"] for r in retained], ["fail", "pass"])
            changed = {**manifest, "model": "different"}
            with self.assertRaisesRegex(RuntimeError, "model"):
                feedback.recovery_rows(prior, changed)
            with self.assertRaisesRegex(RuntimeError, "capture_gate"):
                feedback.recovery_rows(prior, {**manifest, "capture_gate": "mirror"})
            metrics = feedback.write_metrics(out, retained[:1], 1, paired=False)
            self.assertFalse(metrics["complete_valid_pairing"])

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

    def test_action_task_grounds_on_a_same_origin_final_page(self):
        task = {"id": "HF", "source": "https://example.test/login", "actions": True,
                "fields": {"flash": {"selector": "#flash", "pattern": "(ok)"}},
                "expected": {"flash": "ok"}}
        final = {"location": "https://example.test/secure", "ready": "complete",
                 "values": {"flash": "ok"}}
        answer = {"flash": "ok", "url": "https://example.test/secure"}
        self.assertEqual(feedback.judge(task, answer, [final], final)["status"], "pass")
        self.assertEqual(feedback.judge(task, {**answer, "flash": "no"}, [final], final)["status"], "fail")
        other = {**final, "location": "https://other.test/secure"}
        self.assertEqual(feedback.judge(task, answer, [other], final)["status"], "fail")
        loading = {**final, "ready": "loading"}
        self.assertEqual(feedback.judge(task, answer, [final], loading)["status"], "invalid")
        self.assertEqual(feedback.judge(task, answer, [], final)["status"], "fail")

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
