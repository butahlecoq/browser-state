"""Offline contract checks; never starts model sessions or a browser."""
import datetime as dt
import importlib.util
import json
import hashlib
import io
import subprocess
import urllib.request
from pathlib import Path
import tempfile
import unittest
from unittest import mock
import sys

SPEC = importlib.util.spec_from_file_location("pass1_runner", Path(__file__).with_name("pass1.py"))
RUNNER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RUNNER)


class PassOneTests(unittest.TestCase):
    def setUp(self):
        self.tasks = RUNNER.inventory(dt.datetime(2026, 12, 6, 19, tzinfo=dt.timezone.utc))

    def test_inventory_and_explicit_budget_overrides(self):
        self.assertEqual(len(self.tasks), 14)
        tasks = {task["id"]: task for task in self.tasks}
        self.assertEqual(tasks["B1"]["seconds"], 420)
        self.assertEqual(tasks["B1"]["spec"]["constraints"]["time_limit_s"], 300)
        self.assertEqual(tasks["AB1"]["seconds"], 1800)
        self.assertEqual(tasks["AB1"]["steps"], 1000)
        # Already Monday in Tokyo: "next Monday" is strictly the following Monday.
        self.assertEqual(tasks["B1"]["dates"]["check_in"], "2026-12-14")
        self.assertEqual(tasks["B2"]["dates"]["check_in"], "2026-12-11")

    def test_no_operator_oracle_or_availability_leaks_into_prompt(self):
        for task in self.tasks:
            prompt = RUNNER.prompt(task)
            self.assertNotIn("oracle.js", prompt)
            self.assertNotIn("required_facts", prompt)
            self.assertNotIn("available", prompt.replace("if available", ""))
        ab4 = next(task for task in self.tasks if task["id"] == "AB4")
        self.assertNotIn("wanda", RUNNER.prompt(ab4).lower())

    def test_workspace_is_default_deny_and_does_not_read_oracle(self):
        with tempfile.TemporaryDirectory() as root:
            path = Path(root) / "workspace"
            RUNNER.workspace(path, "state", "test/model", 60, "ws://localhost/test")
            text = (path / ".opencode/agents/bench.md").read_text()
            self.assertIn('action: "*"', text)
            self.assertIn('action: "browser_state_*"', text)
            self.assertNotIn("oracle", text)
            config = json.loads((path / "opencode.json").read_text())
            self.assertEqual(list(config["mcp"]["servers"]), ["browser_state"])

    def test_product_page_is_not_payment_success(self):
        task = next(task for task in self.tasks if task["block"] == "purchase")
        result = {"answer": {"decision": "done"}, "tools": [{"tool": "browse_navigate", "status": "completed"}],
                  "exit": 0, "stop_reason": None}
        page = {"location": "https://tickets.hermitagemuseum.org/event/id/2026-12-08/13:00",
                "text": "Главный Штаб 8 декабря 13:00"}
        self.assertIs(RUNNER.oracle(task, result, [page])["pass"], False)
        page["text"] += " Выберите способ оплаты"
        self.assertIsNone(RUNNER.oracle(task, result, [page])["pass"])

    def test_timeout_and_no_browser_use_cannot_pass_even_correct_reference(self):
        task = next(task for task in self.tasks if task["id"] == "AB4")
        for result in [
            {"answer": {"answer": "Wanda Austin, Ron Sugar, Sue Wagner"},
             "tools": [], "exit": 0, "stop_reason": None},
            {"answer": {"answer": "Wanda Austin, Ron Sugar, Sue Wagner"},
             "tools": [{"tool": "browse_navigate", "status": "completed"}], "exit": -15, "stop_reason": "wall_limit"},
        ]:
            self.assertIs(RUNNER.oracle(task, result, [])["pass"], False)

    def test_streaming_records_complete_lines_and_enforces_token_budget(self):
        events = [
            {"type": "tool_use", "part": {"id": "tool1", "type": "tool", "tool": "browse_snapshot",
             "state": {"status": "completed", "input": {}, "output": "observed"}}},
            {"type": "text", "part": {"text": '{"answer":"observed"}'}},
            {"type": "step_finish", "part": {"tokens": {
                "input": 10, "output": 3, "reasoning": 1, "cache": {"read": 50}}}},
        ]
        data = "".join(json.dumps(event) + "\n" for event in events)
        program = "import os; os.write(1, " + repr(data.encode()) + ")"
        actual_popen = RUNNER.subprocess.Popen
        with tempfile.TemporaryDirectory() as root:
            for budget in (100, 1):
                task = {"goal": "local process fixture", "root": "about:blank",
                        "block": "assistantbench", "seconds": 10, "tokens": budget, "steps": 4}
                with mock.patch.object(RUNNER.subprocess, "Popen",
                        side_effect=lambda command, **kwargs: actual_popen(
                            [sys.executable, "-u", "-c", program], **kwargs)):
                    result = RUNNER.execute(Path(root), {}, "test/model", task, Path(root) / str(budget))
                self.assertEqual(result["tokens"]["cache_read"], 50)
                self.assertEqual(result["recorded_token_sum"], 14)
                self.assertEqual(result["answer"]["answer"], "observed")
                self.assertEqual(result["stop_reason"], None if budget == 100 else "token_limit")

    def test_storage_reset_uses_the_created_page_session(self):
        calls = []
        def fake_cdp(endpoint, commands, target=None):
            calls.append((commands, target))
            if target is None:
                self.assertEqual([c["method"] for c in commands], ["Target.createTarget"])
                return [{"targetId": "created-page"}]
            self.assertEqual(target, "created-page")
            return [{} for _ in commands]
        with mock.patch.object(RUNNER, "calibrate_window") as calibration, mock.patch.object(RUNNER, "cdp", side_effect=fake_cdp):
            target = RUNNER.prepare_cell("http://dedicated", {"https://example.test"}, "probe")
        calibration.assert_called_once_with("http://dedicated", "created-page")
        self.assertEqual(target, "created-page")
        self.assertEqual(calls[0][0][0]["params"]["url"], "about:blank#probe")
        self.assertEqual(calls[1][0][0]["method"], "Storage.clearDataForOrigin")

    def test_main_keeps_frozen_binary_after_collecting_cli_versions(self):
        # Exercise main's actual wiring, not just workspace() with a manually
        # correct argument. Version-loop shadowing caused the invalid state arm.
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            out, work = root / "out", root / "work"
            out.mkdir()
            work.mkdir()
            frozen = work / "state-harness-frozen"
            frozen.write_bytes(b"fixture executable")
            sources = [Path(RUNNER.__file__), RUNNER.HERE / "cdp.mjs",
                       RUNNER.HERE / "page_evidence.js", RUNNER.HERE / "viewport.mjs"]
            RUNNER.save(out / "manifest.json", {
                "tasks": [{"id": "fixture", "root": "https://example.test", "steps": 4,
                           "seconds": 10, "tokens": 100, "block": "travel_menu"}],
                "model": "test/model", "endpoint": "http://127.0.0.1:9223",
                "arms": ["state"], "oracle_sha256": {},
                "product_binary_sha256": hashlib.sha256(frozen.read_bytes()).hexdigest(),
                "hashes": {p.name: hashlib.sha256(p.read_bytes()).hexdigest() for p in sources},
            })
            def fake_execute(path, env, model, task, cell):
                config = json.loads((path / "opencode.json").read_text())
                self.assertEqual(config["mcp"]["servers"]["browser_state"]["command"], [str(frozen)])
                return {"answer": {"decision": "blocked"}, "tools": [{"status": "completed"}],
                        "wall_ms": 0, "exit": 0, "stop_reason": None}
            with mock.patch.object(sys, "argv", ["pass1", "--out", str(out), "--workspaces", str(work),
                                                "--model", "test/model", "--arms", "state"]), \
                 mock.patch.object(RUNNER, "start_viewport_guard", return_value=lambda: None), \
                 mock.patch.object(RUNNER, "cdp", return_value=[{}]), \
                 mock.patch.object(RUNNER, "pages", return_value=[]), \
                 mock.patch.object(RUNNER, "prepare_cell", return_value="page"), \
                 mock.patch.object(RUNNER, "catalog_check", return_value={"tools": ["state_act"]}), \
                 mock.patch.object(RUNNER, "execute", side_effect=fake_execute) as execution, \
                 mock.patch.object(RUNNER.subprocess, "run",
                                   return_value=subprocess.CompletedProcess([], 0, "", "")), \
                 mock.patch.object(urllib.request, "urlopen",
                                   return_value=io.BytesIO(b'{"webSocketDebuggerUrl":"ws://fixture"}')), \
                 mock.patch.object(sys, "stdout", io.StringIO()):
                self.assertEqual(RUNNER.main(), 0)
                self.assertEqual(execution.call_count, 1)


if __name__ == "__main__":
    unittest.main()
