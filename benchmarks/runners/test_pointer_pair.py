import unittest

from pointer_pair import Browse, recover_menu, snapshot_ref


class PointerTests(unittest.TestCase):
    def test_exact_ref_only(self):
        line = '  - button "Menu" [ref=e7 expanded]'
        self.assertIsNone(snapshot_ref(line + "\n" + line, "Menu"))
        self.assertIsNone(snapshot_ref(line, "Men"))
        self.assertIsNone(snapshot_ref('- link "Menu" [ref=e1]', "Menu"))
        self.assertEqual(snapshot_ref(line, "Menu"), "e7")

    def test_aria_fallback_is_a_read(self):
        replies = iter(['{"tab":2,"url":"https://example.org/"}', "No match",
                        '  - button "فتح القائمة" [ref=a15] [cursor=pointer]'])
        tools = []

        def cli(tool, *args):
            tools.append(tool)
            return next(replies)

        driver = Browse(cli, "https://example.org/")
        self.assertEqual(driver.resolve("فتح القائمة"), ("a15", "aria"))
        self.assertEqual(tools, ["navigate", "snapshot", "snapshot"])

    def test_recovery_requires_refusal_and_focus_inside_dialog(self):
        driver = Browse(lambda *args: '{"tab":1,"url":"x"}', "x")
        recover_menu(driver, {"return": {"error": "dispatch unknown"}}, True)
        driver.evaluate = lambda expr: [{}, 1, False]
        log = {"return": {"error": "dialog is on top"}}
        recover_menu(driver, log, True)
        self.assertNotIn("recovery", log)
