#!/usr/bin/env python3
"""The companion never changes or relaxes the C7 managed installation tree."""
import io
from pathlib import Path
import sys
import tarfile
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import package_cell_editor_agent_sdk as sdk


class CompanionTests(unittest.TestCase):
    def setUp(self):
        root = Path('/Volumes/App/codex/Cell-editor-cli/agent/a5/package-tests')
        root.mkdir(parents=True, exist_ok=True)
        self.temp = tempfile.TemporaryDirectory(dir=root)
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.source = self.root / 'source'
        for name in sdk.FILES:
            path = self.source / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('中文 companion ' + name, encoding='utf-8')

    def test_fixed_regular_members_reproducible_content_and_no_cli_layout_write(self):
        one, two = self.root / 'one.tar.gz', self.root / 'two.tar.gz'
        result = sdk.package(one, self.source)
        sdk.package(two, self.source)
        self.assertEqual(one.read_bytes(), two.read_bytes())
        self.assertEqual(result['files'], list(sdk.FILES))
        with tarfile.open(fileobj=io.BytesIO(one.read_bytes()), mode='r:gz') as archive:
            self.assertEqual(archive.getnames(), ['cell_editor_agent_sdk/' + name for name in sdk.FILES])
            for item in archive.getmembers():
                self.assertTrue(item.isfile())
                self.assertEqual(item.mode, 0o644)
                name = item.name.removeprefix('cell_editor_agent_sdk/')
                self.assertEqual(archive.extractfile(item).read(), (self.source / name).read_bytes())
        self.assertFalse((self.root / 'bin').exists())
        self.assertFalse((self.root / 'Helpers').exists())

    def test_existing_archive_is_preserved_and_symlink_source_is_rejected(self):
        output = self.root / 'existing.tar.gz'
        output.write_bytes(b'KEEP USER ARCHIVE')
        with self.assertRaises(FileExistsError):
            sdk.package(output, self.source)
        self.assertEqual(output.read_bytes(), b'KEEP USER ARCHIVE')
        path = self.source / sdk.FILES[0]
        path.unlink()
        path.symlink_to(self.source / sdk.FILES[1])
        with self.assertRaises(ValueError):
            sdk.package(self.root / 'bad.tar.gz', self.source)
        self.assertFalse(list(self.root.glob('.cell-agent-sdk-*')))


if __name__ == '__main__':
    unittest.main()
