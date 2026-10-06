"""Negative fixtures ensure graph regeneration cannot authorize forbidden edges."""
import copy
import json
from pathlib import Path
import unittest
import workspace_dependencies as checker

POLICY = json.loads(checker.POLICY.read_text())


def package(name, directory=None):
    directories = {
        "cell_id": "id",
        "cell_permission": "permission",
        "cell_core": "core",
        "cell_storage": "storage",
        "cell_project": "project",
        "blueprint_editor": "editor/blueprint",
    }
    return {"name": name, "manifest_path": str(checker.ROOT / (directory or directories.get(name, name)) / "Cargo.toml"), "dependencies": [], "features": {}}


class PolicyTests(unittest.TestCase):
    def test_forbidden_edges_in_every_kind_and_platform(self):
        for source, dest in [("cell_id", "cell_core"), ("cell_permission", "db"), ("cell_core", "cell_storage"), ("blueprint", "blueprint_editor"), ("eui_components", "cell_project"), ("eui_components", "eui_winit")]:
            for kind in [None, "dev", "build"]:
                for target in [None, 'cfg(target_arch = "wasm32")']:
                    a, b = package(source), package(dest)
                    a["dependencies"] = [{"name": dest, "path": str(Path(b["manifest_path"]).parent), "kind": kind, "target": target, "optional": True}]
                    errors = checker.validate([a, b], POLICY)
                    self.assertTrue(any(error.startswith("forbidden layer edge:") for error in errors), (source, dest, kind, target, errors))
                    checker.render([a, b])
                    self.assertTrue(checker.validate([a, b], POLICY))

    def test_test_exception_is_scoped_and_cannot_reach_apps(self):
        a, b = package("blueprint_editor"), package("cell_storage")
        edge = {"name": "cell_storage", "path": str(checker.ROOT / "storage"), "kind": "dev", "target": None, "optional": False}
        a["dependencies"] = [edge]
        self.assertFalse(checker.validate([a, b], POLICY))
        edge["kind"] = "build"
        self.assertTrue(checker.validate([a, b], POLICY))
        b["manifest_path"] = str(checker.ROOT / "app/storage/Cargo.toml")
        edge.update(path=str(checker.ROOT / "app/storage"), kind="dev")
        self.assertTrue(checker.validate([a, b], POLICY))

    def test_ecs_edge_requires_its_optional_feature(self):
        a, b = package("input"), package("cell_core")
        a["dependencies"] = [{"name": "cell_core", "path": str(checker.ROOT / "core"), "kind": None, "target": None, "optional": False}]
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
