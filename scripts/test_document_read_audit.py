import unittest

from document_read_audit import Inventory, Record


class ReadSpanTest(unittest.TestCase):
    def test_whole_mixed_segment_includes_other_document_and_unclassified_gap(self):
        inventory = Inventory()
        def add(start, length, owner):
            record = Record("0" * 64, start, length, "1" * 64)
            inventory.register(record, owner)
            return record.path()
        path = add(0, 10, "metadata")
        add(10, 14, "selected-asset")
        add(28, 12, "unopened-asset")
        self.assertEqual(inventory.classify(path, 5, 31, "selected-asset"),
                         {"metadata": 5, "selected": 14, "unrelated": 8, "unclassified": 4})
        self.assertEqual(inventory.classify(path, 11, 10, "selected-asset"),
                         {"selected": 10, "unclassified": 0})
        self.assertEqual(inventory.classify("unrecognized.bin", 0, 9, "selected-asset"),
                         {"unclassified": 9})


if __name__ == "__main__":
    unittest.main()
