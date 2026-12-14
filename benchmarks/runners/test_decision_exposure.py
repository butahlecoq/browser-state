import json
import unittest

from decision_exposure import analyze, calls


def step(key, start, *tools):
    yield {"type": "step_start", "timestamp": start, "part": {"messageID": key}}
    for i, (name, args, result) in enumerate(tools):
        state = {"input": args, "output": json.dumps(result), "status": "completed",
                 "time": {"start": start + i, "end": start + i + 1}}
        yield {"type": "tool_use", "timestamp": start + i + 1, "part": {
            "id": f"{key}-{i}", "messageID": key, "tool": "browser_state_state_" + name,
            "state": state}}


class DecisionTests(unittest.TestCase):
    def test_select_argument_joins_only_the_exact_action_and_pin(self):
        page = {"state_id": 8, "select_arguments": {"items": [
            {"action_id": i, "operation": "select", "entity": 9,
             "choices": [{"label": "Same", "value": v}]} for i, v in enumerate(["01", "1"])]}}
        args = {"operation": "select", "value": "01", "action_id": 0, "state_id": 8}
        events = [*step("a", 0, ("navigate", {}, page)), *step("b", 2, ("act", args, {})),
                  *step("c", 4, ("act", dict(args, action_id=1), {})),
                  *step("d", 6, ("act", dict(args, state_id=9), {}))]
        counts = analyze(list(calls(events)))
        self.assertEqual((counts["selects"], counts["choice"], counts["page_choice"]), (3, 1, 1))

    def test_link_evidence_must_join_a_delivered_action_in_the_same_state(self):
        response = {"entities": [{"state_id": 8, "actions": [{"id": 0, "kind": "click"}]}],
                    "link_evidence": {"state_id": 8, "items": [{"action_id": 0}]}}
        def audit():
            return analyze(list(calls(step("a", 0, ("read", {}, response)))))
        self.assertEqual(audit()["link_items"], 1)
        response["link_evidence"]["state_id"] = 7
        with self.assertRaises(ValueError):
            audit()

    def test_only_earlier_steps_with_matching_pin_and_explicit_targets_count(self):
        page = {"state_id": 7, "entities": [{"actions": [1]}],
                "surface": '#0 e8 r1 fill textbox "Input"'}
        lookup = {"state_id": 7, "actions": [{"id": 2, "kind": "click"}]}
        batch = {"state_id": "7", "items": [{"action_id": i} for i in range(3)]}
        events = [*step("a", 0, ("navigate", {}, page)),
                  *step("b", 2, ("read", {}, lookup), ("act_batch", batch, {})),
                  *step("c", 6, ("act", {"state_id": 8, "action_id": 0}, {}))]
        counts = analyze(list(calls(events)))
        self.assertEqual((counts["page"], counts["lookup"], counts["unseen"]), (1, 0, 3))

    def test_owner_option_does_not_authorize_child_or_conflicting_operation(self):
        options = [{"value": "01"}]
        row = {"state_id": 7, "facts": {"options": {"kind": "options", "value": options}},
               "actions": [{"id": 0, "kind": "select"}]}
        args = {"state_id": 7, "operation": "select", "value": "01", "action_id": 0}
        events = [*step("a", 0, ("read", {}, row)), *step("b", 2, ("act", args, {})),
                  *step("c", 4, ("snapshot", {}, {"state_id": 7, "actions": [
                      {"id": 0, "kind": "click"}]})), *step("d", 6, ("act", args, {}))]
        counts = analyze(list(calls(events)))
        self.assertEqual((counts["owner_option"], counts["choice"], counts["conflict"]), (1, 0, 1))

    def test_a_plan_or_another_observation_is_not_rendered_evidence(self):
        result = {"next": {"state_id": 9, "observation_id": 2, "plan": "wanted"},
                  "content_changes": {"source": "rendered-text", "to_observation_id": 1,
                                      "items": [{"text": "wanted"}]}}
        read = ("expand", {"query": "wanted"}, {"state_id": 9, "matched": 0})
        events = [*step("a", 0, ("act", {}, result)), *step("b", 2, read)]
        result["content_changes"]["to_observation_id"] = 2
        events.extend(step("c", 4, ("act", {}, result)))
        events.extend(step("d", 6, read))
        counts = analyze(list(calls(events)))
        self.assertEqual((counts["zero_matches"], counts["prior_excerpt"]), (2, 1))
