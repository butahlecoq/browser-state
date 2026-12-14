import unittest

from runtime_map import cohort


class CohortTests(unittest.TestCase):
    def test_equal_pair_does_not_hide_later_change_or_lost_hit(self):
        samples = [{"initial": True, "rows": [3, 1, 0]},
                   {"initial": False, "rows": [3, 1, 0]},
                   {"initial": False, "rows": [None, 7, 4]}]
        result = cohort(samples)
        self.assertEqual((result["equal_pair"], result["later_changed"]), (3, 3))
        self.assertEqual((result["initial_centers"], result["initial_misses"]), (2, 1))
        self.assertEqual((result["lost_hit"], result["disconnected"]), (1, 1))
        samples[2]["initial"] = True
        self.assertEqual(cohort(samples), {"reset": True})

    def test_only_first_loss_counts_for_an_original_hit(self):
        counts = cohort([{"initial": True, "rows": [3, 3, 3, 1]},
                         {"initial": False, "rows": [None, 4, 5, None]},
                         {"initial": False, "rows": [None, None, None, None]}])
        self.assertEqual(counts["lost_hit"], 3)
        self.assertEqual((counts["lost_detached"], counts["lost_no_center"],
                          counts["lost_center_miss"]), (1, 1, 1))
