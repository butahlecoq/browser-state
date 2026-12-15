import json
from pathlib import Path
import tempfile
import unittest

from catalog_behavior import ARMS, ISOLATE, KEYS, reconcile, variant
from catalog_chromium import outcome


class CatalogTests(unittest.TestCase):
    def setUp(self):
        self.registry = [dict(name="state_" + key, description="Use state_act or state_act_batch",
                              inputSchema={"properties": {"state_id": {"type": "integer"},
                                            "argument": {"description": "See state_act",
                                                         "enum": ["state_act"]}}}) for key in KEYS]

    def test_aliases_are_invertible_and_do_not_rename_argument_values(self):
        for arm in ARMS:
            tools, back = variant(self.registry, arm)
            self.assertEqual(len(back), 8 if arm == "small" else 16)
            self.assertEqual(len(set(back.values())), len(tools))
            for tool in tools:
                properties = tool["inputSchema"]["properties"]
                self.assertIn("state_id", properties)
                self.assertEqual(properties["argument"]["enum"], ["state_act"])
                ref = properties["argument"]["description"].split()[-1]
                self.assertEqual(back[ref], "state_act")
        self.assertEqual(variant(self.registry, "reverse")[0], self.registry[::-1])

    def test_foreign_session_cannot_supply_a_matching_call(self):
        tools, back = variant(self.registry, "native")
        events = [dict(type="step_start", part=dict(sessionID="current")),
                  dict(type="tool_use", part=dict(tool="browser_state_act"))]
        with tempfile.TemporaryDirectory() as d:
            folder = Path(d)
            (folder / "listed.json").write_text(json.dumps(tools))
            (folder / "calls.jsonl").write_text(json.dumps(
                dict(name="state_act", _meta={"ai.opencode/sessionID": "other"})))
            self.assertEqual(reconcile(folder, events, tools, back)[0], "foreign_receipt")

    def test_isolation_changes_one_label_without_touching_descriptions(self):
        baseline, _ = variant(self.registry, "neutral")
        for arm in ISOLATE:
            if arm == "neutral":
                continue
            tools, _ = variant(self.registry, arm)
            changed = [(x, y) for x, y in zip(baseline, tools, strict=True) if x != y]
            (x, y), = changed
            self.assertEqual(dict(x, name=y["name"]), y)

    def test_wrong_and_duplicate_submissions_cannot_hide_behind_saved_page(self):
        visits = ["/shelf", "/poems"]
        record = {"book": ["poems-1"]}
        self.assertEqual(outcome("shelf", visits, [record]), "match")
        self.assertEqual(outcome("shelf", visits, [record, record]), "multiple")
        self.assertEqual(outcome("shelf", visits, [{"book": ["stories-1"]}]), "wrong")
        self.assertEqual(outcome("shelf", ["/shelf"], [record]), "unconfirmed")
