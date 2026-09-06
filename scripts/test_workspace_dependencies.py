"""Negative fixtures ensure graph regeneration cannot authorize forbidden edges."""
import copy
import json
import unittest
import workspace_dependencies as checker

POLICY = json.loads(checker.POLICY.read_text())


def package(name, directory=None):
    return {"name": name, "manifest_path": str(checker.ROOT / (directory or name) / "Cargo.toml"), "dependencies": [], "features": {}}


class PolicyTests(unittest.TestCase):
    def test_forbidden_edges_in_every_kind_and_platform(self):
        for source, dest in [("cell_id", "cell_core"), ("cell_permission", "db"), ("cell_core", "cell_storage"), ("blueprint", "editor"), ("eui_components", "cell_project"), ("eui_components", "eui_winit")]:
            for kind in [None, "dev", "build"]:
                for target in [None, 'cfg(target_arch = "wasm32")']:
                    a, b = package(source), package(dest)
                    a["dependencies"] = [{"name": dest, "path": str(checker.ROOT / dest), "kind": kind, "target": target, "optional": True}]
                    self.assertTrue(checker.validate([a, b], POLICY), (source, dest, kind, target))
                    checker.render([a, b])
                    self.assertTrue(checker.validate([a, b], POLICY))

    def test_test_exception_is_scoped_and_cannot_reach_apps(self):
        a, b = package("editor"), package("cell_storage")
        edge = {"name": "cell_storage", "path": str(checker.ROOT / "cell_storage"), "kind": "dev", "target": None, "optional": False}
        a["dependencies"] = [edge]
        self.assertFalse(checker.validate([a, b], POLICY))
        edge["kind"] = "build"
        self.assertTrue(checker.validate([a, b], POLICY))
        b["manifest_path"] = str(checker.ROOT / "app/storage/Cargo.toml")
        edge.update(path=str(checker.ROOT / "app/storage"), kind="dev")
        self.assertTrue(checker.validate([a, b], POLICY))

    def test_ecs_edge_requires_its_optional_feature(self):
        a, b = package("input"), package("cell_core")
        a["dependencies"] = [{"name": "cell_core", "path": str(checker.ROOT / "cell_core"), "kind": None, "target": None, "optional": False}]
        self.assertTrue(checker.validate([a, b], POLICY))
        a["dependencies"][0]["optional"] = True
        a["features"] = {"ecs": ["dep:cell_core"]}
        self.assertFalse(checker.validate([a, b], POLICY))
        modified = copy.deepcopy(POLICY)
        modified["exceptions"].append({"source": "input", "destination": "cell_core", "kind": "build", "reason": ""})
        a["dependencies"][0]["kind"] = "build"
        self.assertTrue(checker.validate([a, b], modified))


if __name__ == "__main__":
    unittest.main()
