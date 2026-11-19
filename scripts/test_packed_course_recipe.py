import unittest

from packed_course_recipe import Identity, compare_saved_body, encode, normalize_membership


def node(name):
    return {"node": ["graph", name]} if name else None


def insert(name, previous=None, following=None):
    path = [{"kind": "blueprint", "value": node(name)}]
    absent = {"path": path, "record": {"presence": "missing"}}
    present = {"path": path, "record": {"presence": "present", "value": {
        "previous": node(previous), "next": node(following), "value": {"title": name}}}}
    return {"change": "property_changed", "property": "ui.authoring_record",
            "before": {"kind": "text", "value": encode(absent)},
            "after": {"kind": "text", "value": encode(present)}}


class MembershipDiffTests(unittest.TestCase):
    def test_compares_neighbor_chain_after_independent_insertion_orders(self):
        forward = [insert("entry"), insert("return", previous="entry")]
        reversed_order = [insert("return"), insert("entry", following="return")]
        Identity().pair_records(normalize_membership(forward), normalize_membership(reversed_order))

    def test_detects_different_committed_node_order(self):
        forward = [insert("entry"), insert("return", previous="entry")]
        different = [insert("return"), insert("entry", previous="return")]
        with self.assertRaisesRegex(ValueError, "complete semantic Diff pairing"):
            Identity().pair_records(normalize_membership(forward), normalize_membership(different))


class SavedBodyTests(unittest.TestCase):
    def test_remapped_node_table_reencodes_keys_and_preserves_child_order(self):
        old_root = "00000001-0000-0000-0000-000000000000"
        old_child = "00000002-0000-0000-0000-000000000000"
        new_child = "00000003-0000-0000-0000-000000000000"
        new_root = "00000004-0000-0000-0000-000000000000"
        ids = Identity()
        ids.bind(old_root, new_root)
        ids.bind(old_child, new_child)
        expected = {"nodes": [{"id": old_root, "children": [{"child": old_child}, {"child": "third"}]},
                              {"id": old_child, "children": []}]}
        observed = {"nodes": [{"id": new_child, "children": []},
                              {"id": new_root, "children": [{"child": new_child}, {"child": "third"}]}]}
        compare_saved_body(expected, observed, ids)
        observed["nodes"][1]["children"].reverse()
        with self.assertRaisesRegex(ValueError, "full Saved body differs"):
            compare_saved_body(expected, observed, ids)


if __name__ == "__main__":
    unittest.main()
