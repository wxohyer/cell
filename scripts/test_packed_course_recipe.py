import unittest

from packed_course_recipe import Identity, encode, normalize_membership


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


if __name__ == "__main__":
    unittest.main()
