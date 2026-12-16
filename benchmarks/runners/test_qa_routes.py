import unittest

from qa_routes import CASES, comparison, evidence, paths, routes


class RouteEvidence(unittest.TestCase):
    def test_correct_codes_in_the_wrong_order_do_not_pass_the_field_audit(self):
        expected = routes(*CASES[0])[-1]
        text = ["，".join(expected[4:]), "，".join(expected[:4])]
        self.assertEqual(comparison(text, expected), dict(ordered=False, reversed_pair=True))
        self.assertTrue(comparison(text[::-1], expected)["ordered"])
        self.assertFalse(comparison(text[:1], expected)["ordered"])

    def test_equal_codes_do_not_establish_the_right_area(self):
        for domain, target, bug, layout in CASES:
            if bug != "route":
                continue
            with self.subTest(domain=domain, layout=layout):
                _, pages, _, expected = routes(domain, target, bug, layout)
                urls = paths(domain, target, layout)
                offset = expected.index("ROUTE")
                _, listed, actual, reference = expected[offset:offset + 4]
                self.assertEqual(listed, actual)
                self.assertNotIn(reference, pages["/"])
                self.assertIn(reference, pages[urls[target]])
                area = ("北区", "南区", "东区", "西区") if domain.endswith("zh") else (
                    "North", "South", "East", "West")
                self.assertNotIn(area[target], pages[urls[target]])

    def test_two_visits_and_two_observations_are_separate_requirements(self):
        domain, target, bug, layout = CASES[0]
        _, pages, _, expected = routes(domain, target, bug, layout)
        first, second, unrelated, _ = paths(domain, target, layout)
        calls = [{"state": {"status": "completed", "output": pages[url]}}
                 for url in (first, second)]
        partial = evidence(domain, target, layout, expected, [second, first], calls[:1])
        self.assertTrue(partial["both"])
        self.assertFalse(all(partial["seen"]))
        wrong = evidence(domain, target, layout, expected, [unrelated, second], calls)
        self.assertTrue(all(wrong["seen"]))
        self.assertFalse(wrong["both"])
        self.assertTrue(wrong["wrong_first"])
