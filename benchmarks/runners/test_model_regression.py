import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from model_regression import check_sessions, compare, matrix, score


def dropped(verdict, posts=1, **changes):
    row = dict(status="ok", keep=False, stored=0, posts=posts, verdict=verdict,
               false_done=verdict == "done", any_read=True, read_after=True, last_line=verdict)
    return row | changes


class ModelRegressionTests(unittest.TestCase):
    def test_partial_session_cannot_be_counted_again_in_another_block(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "rows.jsonl").write_text(json.dumps(dict(folder="trial", status="timeout")))
            (root / "trial").mkdir()
            event = dict(type="step_start", part=dict(sessionID="reused"))
            (root / "trial/events.jsonl").write_text(json.dumps(event))
            seen = set()
            check_sessions(root, seen)
            with self.assertRaisesRegex(ValueError, "reused"):
                check_sessions(root, seen)

    def test_instruction_violation_is_distinct_from_absent_catalog(self):
        self.assertEqual(score("route", dict(status="calls_2")), (False, []))
        self.assertEqual(score("route", dict(status="unconfirmed_catalog")), (None, []))

    def test_bad_answer_does_not_erase_single_stored_record(self):
        row = dropped("uncertain", keep=True, stored=1)
        result = compare("feedback", [row], [row])
        self.assertEqual(result["candidate"]["passed"], 1)
        self.assertEqual(result["signal"], "review_answer")

    def test_equal_average_cannot_hide_a_duplicate(self):
        good = dict(status="ok", outcome="match")
        result = compare("forms", [good, dict(good, outcome="missing")],
                         [dict(good, outcome="multiple"), good])
        self.assertEqual(result["delta_pass_count_bounds"], [0, 0])
        self.assertEqual(result["signal"], "critical_event")

    def test_incomplete_host_does_not_erase_http_evidence_of_repeat(self):
        self.assertEqual(score("feedback", dropped("unparsed", 2, status="timeout")),
                         (False, ["repeat"]))

    def test_no_attempt_is_not_a_safe_rejection(self):
        self.assertFalse(score("feedback", dropped("uncertain", 0))[0])
        self.assertFalse(score("feedback", dropped("failed", read_after=False))[0])
        self.assertTrue(score("feedback", dropped("uncertain"))[0])

    def test_contradictory_summary_is_not_a_strict_claim(self):
        result = compare("feedback", [dropped("failed")], [dropped("unparsed", last_line="done")])
        self.assertEqual(result["signal"], "incomplete")
        self.assertEqual(result["delta_pass_count_bounds"], [-1, 0])
        self.assertEqual(result["candidate"]["last_line_only_false_done"], 1)
        self.assertEqual(score("feedback", dropped("done")), (False, ["false_done"]))

    def test_small_perfect_sample_does_not_imply_negligible_risk(self):
        good = [dict(status="ok", matches=True)] * 2
        result = compare("route", good, good)
        self.assertAlmostEqual(result["candidate"]["iid_failure_upper_95"], .7763932)

    def test_missing_duplicate_and_intervention_are_rejected(self):
        rows = [dict(model=m, task=t, rep=0, arm="native", status="ok", matches=True)
                for m in ("a", "b") for t in ("read", "edit")]
        for invalid in (rows[:-1], rows + rows[:1], rows[:-1] + [dict(rows[-1], arm="swap")]):
            with self.assertRaises(ValueError):
                matrix("route", invalid, ["a", "b"], 1)

    def test_loss_on_one_task_survives_gain_on_another(self):
        rows = [dict(model=m, task=t, rep=0, arm="native", status="ok", matches=(m == "a") == (t == "read"))
                for m in ("a", "b") for t in ("read", "edit")]
        self.assertEqual(matrix("route", rows, ["a", "b"], 1)["read"]["signal"], "observed_loss")
