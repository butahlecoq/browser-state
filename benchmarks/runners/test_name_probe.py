import unittest

from name_probe import ARMS, NAMES, surface


class NameProbeTests(unittest.TestCase):
    def test_change_only_labels_and_invert_them_at_scoring(self):
        original = [dict(name=name, description=f"contract {i}", inputSchema={"required": [str(i)]})
                    for i, name in enumerate(NAMES)]
        for arm, names in ARMS.items():
            self.assertEqual(len(set(names)), len(original))
            for reverse in (True, False):
                result = surface(original, arm, reverse)
                self.assertEqual([r["name"] for r in result], list(names[::-1] if reverse else names))
                for row in result:
                    index = names.index(row["name"])
                    self.assertEqual(dict(row, name=NAMES[index]), original[index])
        self.assertEqual(tuple(row["name"] for row in original), NAMES)

    def test_missing_contract_cannot_shrink_catalog_silently(self):
        with self.assertRaises(ValueError):
            surface([{"name": NAMES[0]}], "native", False)
