import json
from pathlib import Path
import tempfile
import unittest

from document_read_audit import Inventory, Record


class ReadSpanTest(unittest.TestCase):
    def test_rejects_obsolete_bootstrap_or_head_before_traversal(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / ".cell").mkdir()
            for bootstrap, head in [(1, 1), (2, 2), (2, 3), (3, 2)]:
                with self.subTest(bootstrap=bootstrap, head=head):
                    (root / "project.json").write_text(json.dumps({
                        "format": "cell-document-project", "version": bootstrap,
                    }))
                    (root / ".cell/HEAD.json").write_text(json.dumps({
                        "schema": "cell.document-project.head", "version": head,
                    }))
                    with self.assertRaisesRegex(ValueError, "document-project/3"):
                        Inventory().scan(root, "unused")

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
