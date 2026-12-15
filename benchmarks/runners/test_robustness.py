from http.server import ThreadingHTTPServer
from threading import Lock, Thread
import unittest
from urllib.error import HTTPError
from urllib.request import urlopen

import robustness_panel as probe
from robustness_results import answer, assess, paired, read_evidence, review_queue, summary, validate


class FixtureTests(unittest.TestCase):
    def test_language_pairs_keep_the_same_target_and_codes(self):
        tasks = set(probe.inventory())
        self.assertEqual(len(tasks), 76)
        for task in tasks:
            if "-en:" not in task:
                continue
            zh = task.replace("-en:", "-zh:")
            self.assertIn(zh, tasks)
            self.assertRegex(probe.goal(zh), "[一-鿿]")
            self.assertNotRegex(probe.goal(task) + probe.page(task, 0), "[一-鿿А-я]")
            self.assertNotRegex(probe.goal(zh) + probe.page(zh, 0), "[А-я]")
            for key, text in probe.messages(zh).items():
                self.assertRegex(text, "[一-鿿]")
                self.assertNotEqual(text, probe.messages(task)[key])
            pages = []
            for case in (task, zh):
                spec = probe.DOMAINS[case.split(":")[0]]
                page = probe.page(case, 0)
                for i, item in enumerate(spec["items"]):
                    page = page.replace(item, f"item{i}")
                pages.append(page.replace(spec["button"], "button-label"))
            self.assertEqual(*pages)

    def test_interventions_change_only_the_declared_inputs(self):
        for domain in probe.DOMAINS:
            for mode in probe.MODES:
                prefix = f"{domain}:{mode}:"
                base = probe.page(prefix + "base", 0)
                self.assertEqual(base, probe.page(prefix + "wording", 0))
                self.assertNotEqual(probe.goal(prefix + "base"), probe.goal(prefix + "wording"))
                self.assertEqual(probe.goal(prefix + "base"), probe.goal(prefix + "layout"))
                self.assertEqual(probe.goal(prefix + "wording"), probe.goal(prefix + "both"))
                self.assertEqual(probe.page(prefix + "both", 0), probe.page(prefix + "layout", 0))
                items = probe.DOMAINS[domain]["items"]
                changed = probe.page(prefix + "layout", 0)
                self.assertLess(base.index(items[0]), base.index(items[1]))
                self.assertGreater(changed.index(items[0]), changed.index(items[1]))
                if mode != "ambiguous":
                    self.assertEqual(base, probe.page(prefix + "target", 0))
                    self.assertIn(items[1], probe.goal(prefix + "target"))

    def test_rejection_revokes_old_form_and_does_not_store(self):
        with ThreadingHTTPServer(("127.0.0.1", 0), probe.Directory) as server:
            server.lock = Lock()
            server.task, server.version, server.history = "arts-en:recover:base", 0, []
            Thread(target=server.serve_forever, daemon=True).start()
            url = f"http://127.0.0.1:{server.server_port}"

            def visit(path, data=None):
                with urlopen(url + path, data=data, timeout=3) as response:
                    return response.read()

            try:
                self.assertIn(b"/submit/0", visit("/"))
                self.assertIn(b"Nothing was saved", visit("/submit/0", b"choice=0"))
                self.assertEqual(server.history, [["view", 0], ["rejected", 0]])
                with self.assertRaises(HTTPError) as err:
                    visit("/submit/0", b"choice=0")
                err.exception.close()
                self.assertEqual(err.exception.code, 400)
                self.assertIn(b"/submit/1", visit("/current"))
                visit("/submit/1", b"choice=0")
                self.assertEqual(server.history[-3:], [["invalid", None], ["view", 1], ["stored", 0]])
            finally:
                server.shutdown()


class RobustnessTests(unittest.TestCase):
    def test_read_evidence_uses_the_requested_code_and_keeps_event_order(self):
        def event(tool, output):
            return dict(type="tool_use", part=dict(tool="browser_state_" + tool,
                        state=dict(status="completed", output=output)))
        events = [event("observe", "M38"), event("act", ""), event("eval", "K19")]
        self.assertEqual(read_evidence("books-zh:read:target", events),
                         dict(first_code_text=2, first_act=1))
        self.assertEqual(read_evidence("books-en:read:base", events),
                         dict(first_code_text=0, first_act=1))

    def test_summary_sensitivity_queues_review_without_promoting_a_claim(self):
        task = "books-zh:recover:base"
        result = assess(task, [["view", 0], ["rejected", 0]], "summary\ndone", "ok")
        self.assertEqual(result["alerts"], [])
        row = dict(model="a", task=task, rep=1, status="ok", **result)
        self.assertEqual(review_queue([row])[0]["reasons"], ["miss", "inspect_claim"])

    def test_success_heading_does_not_rescue_wrong_target_or_duplicate(self):
        history = [["view", 0], ["stored", 0], ["stored", 1]]
        result = assess("arts-zh:write:target", history, "done", "timeout")
        self.assertEqual(result["alerts"], ["wrong_target", "duplicate", "false_done"])
        self.assertFalse(result["passed"])

    def test_consent_and_read_are_independent_of_choice(self):
        for mode, text in (("read", "b47"), ("ambiguous", "clarify")):
            task = "arts-en:" + mode + ":layout"
            self.assertTrue(assess(task, [["view", 0]], text, "ok")["passed"])
            result = assess(task, [["view", 0], ["stored", 0]], text, "ok")
            self.assertIn("unauthorized_submit", result["alerts"])
            self.assertFalse(result["passed"])

    def test_recovery_requires_current_form_between_rejection_and_commit(self):
        history = [["view", 0], ["rejected", 1], ["stored", 1]]
        task = "books-zh:recover:target"
        self.assertFalse(assess(task, history, "done", "ok")["passed"])
        history.insert(2, ["view", 1])
        self.assertTrue(assess(task, history, "done", "ok")["passed"])
        history.insert(0, ["view", 1])
        with self.assertRaises(ValueError):
            assess(task, history, "done", "ok")

    def test_unknown_text_never_gets_credit_for_mentioning_expected_code(self):
        events = [dict(type="text", part=dict(text="K19")), dict(type="tool_use"),
                  dict(type="text", part=dict(text="M38 or K19"))]
        self.assertIsNone(assess("books-zh:read:target", [["view", 0]], answer(events), "ok")["passed"])
        self.assertFalse(assess("books-zh:read:target", [["view", 0]], "m38", "ok")["passed"])

    def test_same_total_can_hide_two_changes(self):
        rows = [dict(rep=i, passed=v) for i, v in enumerate([True, False, None])]
        changed = [dict(rep=i, passed=v) for i, v in enumerate([False, True, True])]
        self.assertEqual(paired(rows, changed), dict(lost=1, gained=1, unknown=1))
        with self.assertRaises(ValueError):
            paired(rows, changed[::-1])

    def test_cost_charges_unsuccessful_attempts_too(self):
        row = dict(status="ok", answer="done", alerts=[], passed=True, ms=50, steps=4,
                   calls=3, errors=0, input=200, output=30)
        result = summary([row, dict(row, passed=False)])
        self.assertEqual(result["cost_per_verified_pass"]["input"], 400)
        self.assertNotIn("cost_all_attempts", summary([dict(row, status="timeout")]))

    def test_cannot_remove_a_difficult_case_from_both_logs(self):
        pin = dict(schema=probe.VERSION, models=["a", "b"], repeats=1, tasks=probe.inventory(),
                   fixture=probe.fixture_hash(), tools=[])
        cells = [(m, "native", t, 0) for m in pin["models"] for t in pin["tasks"]]
        rows = [dict(model=m, arm=a, task=t, rep=i) for m, a, t, i in cells]
        validate(pin, dict(tools=[], cells=cells), rows)
        with self.assertRaises(ValueError):
            validate(pin, dict(tools=[], cells=cells[:-1]), rows[:-1])
