#!/usr/bin/env python3
"""Standard-library regressions for the local development bundle publisher."""
import contextlib
import io
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

import package_macos_app as package


class OptionsTests(unittest.TestCase):
    def test_startup_uses_existing_cell_directory_and_explicit_access(self):
        with tempfile.TemporaryDirectory() as temporary:
            project = Path(temporary) / 'QA space.cell'
            project.mkdir()
            args = package.parser().parse_args(['--project', str(project), '--access', 'read-only',
                                               '--bundle-id', 'dev.cell.qa.identity'])
            identifier, environment = package.validate_options(args)
            self.assertEqual(identifier, 'dev.cell.qa.identity')
            self.assertEqual(environment, {'CELL_PROJECT_PATH': str(project.resolve()),
                                           'CELL_PROJECT_ACCESS': 'read-only'})
            self.assertEqual(list(project.iterdir()), [], 'packaging does not copy or create author files')
            args.access = None
            self.assertEqual(package.validate_options(args)[1]['CELL_PROJECT_ACCESS'], 'writable')

    def test_automation_write_is_explicit_and_needs_writable_startup_project(self):
        with tempfile.TemporaryDirectory() as temporary:
            project = Path(temporary) / 'isolated.cell'
            project.mkdir()
            args = package.parser().parse_args(['--project', str(project)])
            self.assertNotIn('CELL_EDITOR_AUTOMATION_WRITE', package.validate_options(args)[1])
            args.automation_write = True
            self.assertEqual(package.validate_options(args)[1]['CELL_EDITOR_AUTOMATION_WRITE'], '1')
            args.access = 'read-only'
            with self.assertRaises(package.PackagingError):
                package.validate_options(args)
        with self.assertRaises(package.PackagingError):
            package.validate_options(package.parser().parse_args(['--automation-write']))

    def test_rejects_invalid_identifier_access_without_project_and_non_project(self):
        for options in [['--bundle-id', 'bad id'], ['--bundle-id', 'single'],
                        ['--access', 'read-only']]:
            with self.assertRaises(package.PackagingError):
                package.validate_options(package.parser().parse_args(options))
        with tempfile.TemporaryDirectory() as temporary:
            ordinary = Path(temporary) / 'ordinary'
            ordinary.mkdir()
            file = Path(temporary) / 'file.cell'
            file.write_text('not a directory')
            for project in [ordinary, file]:
                with self.assertRaises(package.PackagingError):
                    package.validate_options(package.parser().parse_args(['--project', str(project)]))
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            package.parser().parse_args(['--access', 'readonly'])

    def test_release_defaults_are_native_packaging_only_and_preserve_explicit_overrides(self):
        inherited = {'CARGO_TARGET_DIR': '/cache', 'CARGO_PROFILE_RELEASE_LTO': 'off',
                     'CARGO_PROFILE_RELEASE_DEBUG': '2'}
        self.assertEqual(package.build_environment(False, inherited), inherited)
        release = package.build_environment(True, inherited)
        self.assertEqual(release['CARGO_TARGET_DIR'], '/cache')
        self.assertEqual(release['CARGO_PROFILE_RELEASE_LTO'], 'off')
        self.assertEqual(release['CARGO_PROFILE_RELEASE_DEBUG'], '2')
        self.assertEqual(release['CARGO_PROFILE_RELEASE_STRIP'], 'symbols')
        self.assertEqual(release['CARGO_PROFILE_RELEASE_CODEGEN_UNITS'], '1')
        self.assertNotIn('CARGO_PROFILE_RELEASE_STRIP', inherited)

    def test_release_cli_applies_and_records_the_effective_profile(self):
        with tempfile.TemporaryDirectory() as temporary:
            metadata = {'target_directory': temporary,
                        'packages': [{'name': 'cell_editor', 'version': '0.1.0'}]}
            with mock.patch.object(sys, 'platform', 'darwin'), \
                 mock.patch.dict(os.environ, {'CARGO_TARGET_DIR': temporary}, clear=True), \
                 mock.patch.object(package.subprocess, 'check_output', side_effect=[
                     json.dumps(metadata).encode(), 'b' * 40, b'']) as query, \
                 mock.patch.object(package.subprocess, 'run') as build, \
                 mock.patch.object(package, 'prepare_function_helper', return_value=(Path(temporary) / 'helper', 'c' * 64)) as helper, \
                 mock.patch.object(package, 'publish_bundle', return_value=Path(temporary) / 'Cell Editor.app') as publish, \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(package.main(['--release', '--offline', '--output', temporary]), 0)
                command = build.call_args.args[0]
                self.assertIn('--release', command)
                self.assertIn('--locked', command)
                self.assertIn('--offline', command)
                actual = build.call_args.kwargs['env']
                helper.assert_called_once_with(Path(temporary), 'release', offline=True)
                self.assertEqual(actual['CELL_FUNCTION_HELPER_SHA256'], 'c' * 64)
                self.assertEqual(query.call_args_list[0].kwargs['env'],
                                 {key: value for key, value in actual.items()
                                  if key != 'CELL_FUNCTION_HELPER_SHA256'})
                for key, value in package.RELEASE_PROFILE_DEFAULTS.items():
                    self.assertEqual(actual[key], value)
                receipt = publish.call_args.kwargs['build']
                self.assertEqual(receipt['profile'], 'release')
                self.assertEqual(receipt['cargo_release_overrides'], package.RELEASE_PROFILE_DEFAULTS)
                self.assertEqual(publish.call_args.kwargs['binary_source'],
                                 Path(temporary) / 'release/cell_editor_desktop')
                self.assertNotIn('CARGO_PROFILE_RELEASE_STRIP',
                                 publish.call_args.kwargs['info'].get('LSEnvironment', {}))

    def test_cli_build_and_metadata_keep_locked_and_offline(self):
        with tempfile.TemporaryDirectory() as temporary:
            metadata = {'target_directory': temporary,
                        'packages': [{'name': 'cell_editor', 'version': '0.1.0'}]}
            with mock.patch.object(sys, 'platform', 'darwin'), \
                 mock.patch.object(package.subprocess, 'check_output', side_effect=[
                     json.dumps(metadata).encode(), 'a' * 40, b'']) as metadata_query, \
                 mock.patch.object(package.subprocess, 'run') as build, \
                 mock.patch.object(package, 'prepare_function_helper', return_value=(Path(temporary) / 'helper', 'b' * 64)) as helper, \
                 mock.patch.object(package, 'publish_bundle', return_value=Path(temporary) / 'Cell Editor.app') as publish, \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(package.main(['--offline', '--update', '--output', temporary]), 0)
                helper.assert_called_once_with(Path(temporary), 'debug', offline=True)
                self.assertEqual(build.call_args.kwargs['env']['CELL_FUNCTION_HELPER_SHA256'], 'b' * 64)
                self.assertIn('--locked', build.call_args.args[0])
                self.assertIn('--offline', build.call_args.args[0])
                self.assertIn('--locked', metadata_query.call_args_list[0].args[0])
                self.assertIn('--offline', metadata_query.call_args_list[0].args[0])
                self.assertTrue(publish.call_args.kwargs['update'])
                self.assertEqual(publish.call_args.kwargs['build']['source_head'], 'a' * 40)
                self.assertNotIn('ready', publish.call_args.kwargs['build'])

    def test_cell_options_have_no_author_startup_and_allow_bundle_override(self):
        self.assertEqual(package.validate_options(package.parser().parse_args(['cell'])),
                         ('dev.cell.cell', {}))
        self.assertEqual(package.validate_options(package.parser().parse_args([
            'cell', '--bundle-id', 'dev.cell.player.debug'])), ('dev.cell.player.debug', {}))
        with tempfile.TemporaryDirectory() as temporary:
            project = Path(temporary) / 'Author.cell'
            project.mkdir()
            for options in [['--project', str(project)], ['--access', 'read-only'],
                            ['--automation-write']]:
                with self.subTest(options=options), self.assertRaisesRegex(
                        package.PackagingError, 'only supported by Cell Editor'):
                    package.validate_options(package.parser().parse_args(['cell'] + options))
            self.assertEqual(list(project.iterdir()), [])

    def test_cell_cli_builds_debug_and_release_with_pinned_helper(self):
        for release in [False, True]:
            with self.subTest(release=release), tempfile.TemporaryDirectory() as temporary:
                target = Path(temporary)
                metadata = {'target_directory': temporary,
                            'packages': [{'name': 'cell', 'version': '0.1.0'}]}
                signed_helper = target / 'signed-helper'
                events = []

                def prepare(*args, **kwargs):
                    events.append('signed-helper')
                    return signed_helper, 'd' * 64

                def compile_app(*args, **kwargs):
                    events.append('app-build')

                with mock.patch.object(sys, 'platform', 'darwin'), \
                     mock.patch.dict(os.environ, {'CARGO_TARGET_DIR': temporary}, clear=True), \
                     mock.patch.object(package.subprocess, 'check_output', side_effect=[
                         json.dumps(metadata).encode(), 'e' * 40, b'']) as query, \
                     mock.patch.object(package.subprocess, 'run', side_effect=compile_app) as build, \
                     mock.patch.object(package, 'prepare_function_helper', side_effect=prepare) as helper, \
                     mock.patch.object(package, 'publish_bundle', return_value=target / 'Cell.app') as publish, \
                     contextlib.redirect_stdout(io.StringIO()):
                    arguments = ['cell', '--offline', '--output', temporary]
                    if release:
                        arguments.append('--release')
                    self.assertEqual(package.main(arguments), 0)
                    profile = 'release' if release else 'debug'
                    expected_command = ['cargo', 'build', '--locked', '-p', 'cell',
                                        '--bin', 'cell', '--offline']
                    if release:
                        expected_command.append('--release')
                    self.assertEqual(build.call_args.args[0], expected_command)
                    self.assertEqual(events, ['signed-helper', 'app-build'])
                    helper.assert_called_once_with(target, profile, offline=True)
                    environment = build.call_args.kwargs['env']
                    self.assertEqual(environment['CELL_FUNCTION_HELPER_SHA256'], 'd' * 64)
                    metadata_command = query.call_args_list[0].args[0]
                    self.assertIn('--locked', metadata_command)
                    self.assertIn('--offline', metadata_command)
                    self.assertEqual(query.call_args_list[0].kwargs['env'], {
                        key: value for key, value in environment.items()
                        if key != 'CELL_FUNCTION_HELPER_SHA256'})
                    self.assertEqual(publish.call_args.args[0], target / 'Cell.app')
                    output = publish.call_args.kwargs
                    self.assertEqual(output['binary_source'], target / profile / 'cell')
                    self.assertEqual(output['helper_source'], signed_helper)
                    self.assertEqual(output['helper_sha256'], 'd' * 64)
                    self.assertEqual(output['info']['CFBundleExecutable'], 'cell')
                    self.assertEqual(output['info']['CFBundleName'], 'Cell')
                    self.assertEqual(output['info']['CFBundleIdentifier'], 'dev.cell.cell')
                    self.assertNotIn('LSEnvironment', output['info'])
                    self.assertEqual(output['build']['profile'], profile)
                    self.assertEqual(output['build']['startup_environment'], {})
                    if release:
                        for key, value in package.RELEASE_PROFILE_DEFAULTS.items():
                            self.assertEqual(environment[key], value)
                        self.assertEqual(output['build']['cargo_release_overrides'],
                                         package.RELEASE_PROFILE_DEFAULTS)
                    else:
                        self.assertNotIn('cargo_release_overrides', output['build'])
                        for key in package.RELEASE_PROFILE_DEFAULTS:
                            self.assertNotIn(key, environment)


@unittest.skipUnless(sys.platform == 'darwin', 'publisher uses macOS atomic renameatx_np')
class PublisherTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix='cell-package-tests-')
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.bundle = self.root / 'Cell Editor.app'
        self.binary = self.root / 'binary'
        self.binary.write_bytes(b'first executable')
        self.binary.chmod(0o755)
        self.icon = self.root / 'icon.icns'
        self.icon.write_bytes(b'icon')
        self.info = {'CFBundleExecutable': 'cell_editor_desktop', 'CFBundleIdentifier': 'dev.cell.qa',
                     'CFBundlePackageType': 'APPL'}

    @staticmethod
    def fake_sign(bundle):
        directory = bundle / 'Contents/_CodeSignature'
        directory.mkdir(exist_ok=True)
        (directory / 'CodeResources').write_bytes(b'new signing data')

    def publish(self, **overrides):
        options = {'binary_source': self.binary, 'icon_source': self.icon, 'info': self.info,
                   'build': {'source_head': 'a' * 40, 'profile': 'debug'}, 'source_root': self.root,
                   'signer': self.fake_sign, 'verifier': lambda path: None,
                   'previous_verifier': lambda path: None}
        options.update(overrides)
        return package.publish_bundle(self.bundle, **options)

    def test_signed_helper_is_copied_unchanged_and_recorded_before_outer_sign(self):
        helper = self.root / 'signed-helper'
        helper.write_bytes(b'already signed helper')
        expected = package.digest(helper)
        def sign(stage):
            self.assertEqual((stage / package.FUNCTION_HELPER).read_bytes(), helper.read_bytes())
            self.assertEqual(json.loads((stage / package.FUNCTION_MANIFEST).read_text())['sha256'], expected)
            self.fake_sign(stage)
        self.publish(helper_source=helper, helper_sha256=expected, helper_verifier=lambda p: None, signer=sign)
        self.assertEqual(json.loads((self.bundle / package.BUILD_METADATA).read_text())['native_function_helper']['sha256'], expected)
        with self.assertRaisesRegex(package.PackagingError, 'helper changed'):
            self.publish(update=True, helper_source=helper, helper_sha256='0' * 64, helper_verifier=lambda p: None)
        self.assertEqual(package.digest(self.bundle / package.FUNCTION_HELPER), expected)

    def test_repeated_update_replaces_managed_files_and_preserves_user_inode(self):
        self.publish()
        user = self.bundle / 'Contents/Resources/user-notes.txt'
        user.write_text('keep this file')
        inode = user.stat().st_ino
        for content in [b'second executable', b'third executable']:
            self.binary.write_bytes(content)
            self.publish(update=True)
            self.assertEqual((self.bundle / 'Contents/MacOS/cell_editor_desktop').read_bytes(), content)
            self.assertEqual(user.read_text(), 'keep this file')
            self.assertEqual(user.stat().st_ino, inode)
            metadata = json.loads((self.bundle / package.BUILD_METADATA).read_text())
            self.assertEqual(metadata['source_binary_sha256'], package.digest(self.binary))
            self.assertEqual(metadata['binary_hash_scope'], 'cargo-artifact-before-bundle-signing')
            self.assertEqual(metadata['source_path'], str(self.root.resolve()))
        self.assertEqual(list(self.root.glob('.*.stage-*')), [])
        self.assertFalse((self.root / '.Cell Editor.app.package.lock').exists())

    def test_existing_bundle_requires_update_and_legacy_is_refused_with_new_output_hint(self):
        self.publish()
        with self.assertRaises(package.PackagingError):
            self.publish()
        (self.bundle / package.BUILD_METADATA).unlink()
        with self.assertRaisesRegex(package.PackagingError, 'target/dev-app-bundles'):
            self.publish(update=True)

    def test_update_refreshes_only_app_root_time_and_preserves_user_metadata(self):
        self.publish()
        user_directory = self.bundle / 'Contents/Resources/user-data'
        user_directory.mkdir()
        user = user_directory / 'notes.txt'
        user.write_text('keep user metadata')
        previous_time = 1_600_000_000_000_000_000
        for path in [user, user_directory, self.bundle]:
            os.utime(path, ns=(previous_time, previous_time))
        user_inode = user.stat().st_ino
        user_mode = user.stat().st_mode
        self.binary.write_bytes(b'a larger replacement executable')

        def verify(stage):
            self.assertGreater(stage.stat().st_mtime_ns, previous_time)
            staged_user = stage / 'Contents/Resources/user-data/notes.txt'
            self.assertEqual(staged_user.stat().st_ino, user_inode)
            self.assertEqual(staged_user.stat().st_mtime_ns, previous_time)
            self.assertEqual(staged_user.parent.stat().st_mtime_ns, previous_time)
            self.assertEqual(self.bundle.stat().st_mtime_ns, previous_time,
                             'refresh must not touch the old app before atomic publication')

        self.publish(update=True, verifier=verify)
        self.assertGreater(self.bundle.stat().st_mtime_ns, previous_time)
        self.assertEqual(user.stat().st_ino, user_inode)
        self.assertEqual(user.stat().st_mode, user_mode)
        self.assertEqual(user.stat().st_mtime_ns, previous_time)
        self.assertEqual(user_directory.stat().st_mtime_ns, previous_time)
        self.assertEqual(user.read_text(), 'keep user metadata')

    def test_failed_verification_after_root_refresh_preserves_old_tree(self):
        self.publish()
        previous_time = 1_600_000_000_000_000_000
        os.utime(self.bundle, ns=(previous_time, previous_time))
        before = package.fingerprint(self.bundle)
        self.binary.write_bytes(b'candidate that must not be published')

        def fail(stage):
            self.assertGreater(stage.stat().st_mtime_ns, previous_time)
            raise package.PackagingError('injected verification failure after root refresh')

        with self.assertRaisesRegex(package.PackagingError, 'after root refresh'):
            self.publish(update=True, verifier=fail)
        self.assertEqual(package.fingerprint(self.bundle), before)
        self.assertEqual(list(self.root.glob('.*.stage-*')), [])
        self.assertFalse((self.root / '.Cell Editor.app.package.lock').exists())

    def test_foreign_identity_or_source_checkout_is_refused(self):
        self.publish()
        for key, value in [('CFBundleIdentifier', 'foreign.app'), ('CFBundleExecutable', 'other')]:
            info = {**self.info, key: value}
            with self.assertRaises(package.PackagingError):
                self.publish(update=True, info=info)
        with self.assertRaises(package.PackagingError):
            self.publish(update=True, source_root=self.root / 'another-checkout')

    def test_rejects_bundle_and_nested_symlinks_without_following_them(self):
        foreign = self.root / 'Foreign.app'
        foreign.mkdir()
        self.bundle.symlink_to(foreign, target_is_directory=True)
        with self.assertRaises(package.PackagingError):
            self.publish(update=True)
        self.assertEqual(list(foreign.iterdir()), [])
        self.bundle.unlink()
        self.publish()
        link = self.bundle / 'Contents/Resources/user-link'
        link.symlink_to(self.binary)
        with self.assertRaises(package.PackagingError):
            self.publish(update=True)
        self.assertTrue(link.is_symlink())

    def test_failed_signing_does_not_mutate_old_binary_or_signature(self):
        self.publish()
        before = package.fingerprint(self.bundle)
        signature = self.bundle / 'Contents/_CodeSignature/CodeResources'
        old_inode = signature.stat().st_ino
        def fail_after_signing(stage):
            self.fake_sign(stage)
            (stage / 'Contents/MacOS/cell_editor_desktop').write_bytes(b'changed staging executable')
            raise package.PackagingError('injected signing failure')
        with self.assertRaisesRegex(package.PackagingError, 'injected'):
            self.publish(update=True, signer=fail_after_signing)
        self.assertEqual(package.fingerprint(self.bundle), before)
        self.assertEqual(signature.stat().st_ino, old_inode)

    def test_existing_packaging_lock_and_failed_swap_leave_old_bundle_intact(self):
        self.publish()
        before = package.fingerprint(self.bundle)
        lock = self.root / '.Cell Editor.app.package.lock'
        lock.mkdir()
        with self.assertRaisesRegex(package.PackagingError, 'lock already exists'):
            self.publish(update=True)
        self.assertTrue(lock.is_dir(), 'a second publisher must not remove the first lock')
        lock.rmdir()
        with mock.patch.object(package, 'rename_bundle', side_effect=OSError('injected swap failure')):
            with self.assertRaisesRegex(OSError, 'swap failure'):
                self.publish(update=True)
        self.assertEqual(package.fingerprint(self.bundle), before)
        self.assertFalse(lock.exists())

    def test_concurrent_user_change_is_preserved_and_aborts_update(self):
        self.publish()
        user = self.bundle / 'Contents/Resources/user-notes.txt'
        user.write_text('original')
        old_binary = (self.bundle / 'Contents/MacOS/cell_editor_desktop').read_bytes()
        def edit_user_file(stage):
            self.fake_sign(stage)
            user.write_text('concurrent user change')
        with self.assertRaisesRegex(package.PackagingError, 'changed during packaging'):
            self.publish(update=True, signer=edit_user_file)
        self.assertEqual(user.read_text(), 'concurrent user change')
        self.assertEqual((self.bundle / 'Contents/MacOS/cell_editor_desktop').read_bytes(), old_binary)

    def test_real_codesign_update_preserves_added_resource_and_records_cargo_hash(self):
        # A copied Mach-O exercises the actual signing envelope without launching a GUI.
        shutil.copyfile('/usr/bin/true', self.binary)
        self.binary.chmod(0o755)
        options = {'signer': package.sign_bundle, 'verifier': package.verify_signature,
                   'previous_verifier': package.verify_previous_signature}
        self.publish(**options)
        user = self.bundle / 'Contents/Resources/user-notes.txt'
        user.write_text('keep extra resource')
        self.publish(update=True, **options)
        subprocess.run(['codesign', '--verify', '--strict', str(self.bundle)], check=True)
        self.assertEqual(user.read_text(), 'keep extra resource')
        metadata = json.loads((self.bundle / package.BUILD_METADATA).read_text())
        self.assertEqual(metadata['source_binary_sha256'], package.digest(self.binary))
        self.assertNotIn('ready', metadata)


if __name__ == '__main__':
    unittest.main()
