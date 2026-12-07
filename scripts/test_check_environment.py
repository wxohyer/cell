"""Exercise LFS inventory checks without changing the checkout or Git index."""

import contextlib
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import check_environment as check


class EnvironmentCheckTests(unittest.TestCase):
    def inspect_lfs(self, tracked):
        content = b"asset bytes"
        oid = hashlib.sha256(content).hexdigest()
        listing = {"files": [
            {"name": name, "oid": oid, "size": len(content)}
            for name in ("materialized.png", "missing.png")
        ]}

        def run(*command):
            if command == ("git", "lfs", "ls-files", "--json"):
                output = json.dumps(listing)
            elif command == ("git", "ls-files", "--cached", "-z"):
                output = "\0".join(tracked) + "\0"
            else:
                output = ""
            return {"output": output, "exit_code": 0}

        with tempfile.TemporaryDirectory() as temp, contextlib.redirect_stdout(io.StringIO()) as out:
            root = Path(temp)
            (root / "materialized.png").write_bytes(content)
            with patch.object(check, "ROOT", root), patch.object(check, "run", side_effect=run):
                code = check.main()
        return code, json.loads(out.getvalue())["lfs"]

    def test_staged_removal_does_not_require_a_worktree_copy(self):
        code, report = self.inspect_lfs(["materialized.png"])
        self.assertEqual(code, 0)
        self.assertEqual(report, {
            "files": [{"path": "materialized.png", "materialized": True}],
            "failures": [],
        })

    def test_missing_but_still_tracked_asset_fails(self):
        code, report = self.inspect_lfs(["materialized.png", "missing.png"])
        self.assertEqual(code, 1)
        self.assertEqual(report["failures"], ["missing.png"])


if __name__ == "__main__":
    unittest.main()
