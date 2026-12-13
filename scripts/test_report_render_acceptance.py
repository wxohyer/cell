import json
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from report_render_acceptance import compare


class CompareTest(unittest.TestCase):
    def setUp(self):
        self.temp = TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.base = Path(self.temp.name)
        self.case = {
            "asset_sha256": "a" * 64, "project_sha256": "b" * 64,
            "recipe_sha256": "c" * 64, "device": "fixture", "backend": "metal",
            "viewport_px": [1920, 1080], "dpi": 2, "present_mode": "fifo",
            "quality": "high", "viewport": "scene", "action": "orbit-1",
            "effects": False, "build_profile": "release",
        }

    def make(self, name, step, work=(), stamps=None, **case_changes):
        stamp = "2026-12-13T09:00:00.000Z"
        host = f"[{stamp} DEBUG cell_host_trace]"
        surface = f"[{stamp} DEBUG cell_ui_surface]"
        lines = [
            "[2026-12-13T08:55:00Z DEBUG cell_ui_surface] enabled=true hierarchy=4 panel=5",
            f"{host} window=1 update_ui layout_ms=1.5 mesh_ms=3",
            f"{surface} capture owner=4 generation=50",
            f"{surface} reused owner=5 generation=50",
        ]
        for i, ms in enumerate(stamps if stamps is not None else [0, step, step * 2]):
            lines.append(
                f"{surface} present mono_ms={ms} interval_ms=0 cpu_ms={step}"
                " mesh_upload=100 atlas_upload=20")
            if i < len(work):
                lines.append(f"{surface} present_ui_work " + work[i])
        log = self.base / (name + ".log")
        log.write_text("\n".join(lines), encoding="utf-8")
        manifest = self.base / (name + ".json")
        manifest.write_text(json.dumps({
            "log": log.name, "start_unix": 1797152399, "end_unix": 1797152401,
            "revision": ("a" if name == "a" else "b") * 40,
            "case": self.case | case_changes,
        }), encoding="utf-8")
        return manifest

    def test_measured_zero_and_missing_are_different(self):
        a = self.make("a", 20)
        b = self.make("b", 10, work=[
            "repaints=0 composites=2 live_draws=1 surface_bakes=0",
        ] * 3)
        r = compare(a, b, 3)
        self.assertIsNone(r["baseline"]["present_ui_work"])
        self.assertIsNone(r["candidate"]["gpu_ms"])
        self.assertEqual(r["candidate"]["present_ui_work"], {
            "repaints": 0, "composites": 6, "live_draws": 3, "surface_bakes": 0,
        })
        self.assertEqual(r["candidate"]["warm_ui_cache"], {
            "all_presents_composited": True, "repaint_presents": 0, "surface_bake_presents": 0,
        })
        self.assertEqual(r["candidate"]["mesh_upload_bytes"], 300)
        self.assertEqual(r["candidate"]["ui_layout_samples"], 1)
        self.assertEqual(r["candidate"]["surface_capture"], 1)
        self.assertEqual(r["candidate"]["static_surface_work"]["panel"], {
            "submitted": 0, "capture": 0, "reused": 1, "direct": 0,
        })
        self.assertEqual(r["candidate_minus_baseline_p95_ms"]["present_gap_ms"], -10)

    def test_cli_fails_on_missing_or_actual_repaint_but_keeps_report(self):
        a = self.make("a", 20)
        for row, expected in (
            ([], 1),
            (["repaints=1 composites=2 live_draws=1 surface_bakes=0"] * 3, 1),
            (["repaints=0 composites=2 live_draws=1 surface_bakes=0"] * 3, 0),
        ):
            with self.subTest(work=row):
                b = self.make("b", 10, work=row)
                script = Path(__file__).with_name("report_render_acceptance.py")
                result = subprocess.run(
                    [sys.executable, str(script), str(a), str(b), "--min-presents", "3",
                     "--require-warm-ui-cache"],
                    text=True, capture_output=True, check=False,
                )
                self.assertEqual(result.returncode, expected, result.stderr)
                self.assertEqual(json.loads(result.stdout)["candidate"]["presents"], 3)

    def test_static_role_requires_own_reuse_without_fallback(self):
        a = self.make("a", 20)
        b = self.make("b", 10)
        out = compare(a, b, 3, static_roles=["panel", "hierarchy", "title"])
        self.assertEqual(out["required_static_roles"], {
            "panel": "pass", "hierarchy": "repaint_or_fallback", "title": "unobserved",
        })
        script = Path(__file__).with_name("report_render_acceptance.py")
        result = subprocess.run(
            [sys.executable, str(script), str(a), str(b), "--min-presents", "3",
             "--require-static-role", "title"], text=True, capture_output=True, check=False,
        )
        self.assertEqual(result.returncode, 1)
        self.assertEqual(json.loads(result.stdout)["required_static_roles"]["title"], "unobserved")

    def test_cache_only_requires_same_build_and_trace_agreement(self):
        a = self.make("a", 20)
        b = self.make("b", 10)
        with self.assertRaisesRegex(ValueError, "same revision"):
            compare(a, b, 3, cache_only=True)
        aa, bb = (json.loads(p.read_text()) for p in (a, b))
        aa["cache_settings"] = {"surface_cache": False, "retained_layer": False}
        bb["cache_settings"] = {"surface_cache": True, "retained_layer": True}
        bb["revision"] = aa["revision"]
        aa["binary_sha256"] = bb["binary_sha256"] = "e" * 64
        a.write_text(json.dumps(aa))
        b.write_text(json.dumps(bb))
        with self.assertRaisesRegex(ValueError, "startup trace"):
            compare(a, b, 3, cache_only=True)
        alog = self.base / aa["log"]
        alog.write_text(alog.read_text().replace("enabled=true", "enabled=false"))
        self.assertEqual(compare(a, b, 3, cache_only=True)["comparison"], "same_build_cache")
        bb["binary_sha256"] = "f" * 64
        b.write_text(json.dumps(bb))
        with self.assertRaisesRegex(ValueError, "binary SHA-256"):
            compare(a, b, 3, cache_only=True)
        bb["binary_sha256"] = aa["binary_sha256"]
        bb["cache_settings"] = aa["cache_settings"]
        b.write_text(json.dumps(bb))
        blog = self.base / bb["log"]
        blog.write_text(blog.read_text().replace("enabled=true", "enabled=false"))
        with self.assertRaisesRegex(ValueError, "different cache settings"):
            compare(a, b, 3, cache_only=True)

    def test_rejects_mismatched_viewport_or_recipe(self):
        a = self.make("a", 20)
        b = self.make("b", 10, viewport_px=[1280, 720], recipe_sha256="d" * 64)
        with self.assertRaisesRegex(ValueError, "viewport_px.*recipe_sha256"):
            compare(a, b, 3)

    def test_requires_all_ui_counters_if_any(self):
        a = self.make("a", 20)
        b = self.make("b", 10, work=[
            "repaints=0 composites=2 live_draws=1 surface_bakes=0",
        ])
        with self.assertRaisesRegex(ValueError, "every measured present"):
            compare(a, b, 3)

    def test_rejects_nonmonotonic_presents(self):
        a = self.make("a", 20)
        b = self.make("b", 10, stamps=[1, 9, 8])
        with self.assertRaisesRegex(ValueError, "must increase"):
            compare(a, b, 3)

    def test_rejects_insufficient_presents(self):
        a = self.make("a", 20)
        b = self.make("b", 10)
        with self.assertRaisesRegex(ValueError, "too few presents"):
            compare(a, b, 4)

    def test_rejects_same_log_reuse(self):
        a = self.make("a", 20)
        b = self.make("b", 20)
        with self.assertRaisesRegex(ValueError, "reuse one log"):
            compare(a, b, 3)


if __name__ == "__main__":
    unittest.main()
