#!/usr/bin/env python3
"""Standard-library regressions for the local development bundle publisher."""
import contextlib
import hashlib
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


def temporary_directory(**options):
    return tempfile.TemporaryDirectory(**options)


class OptionsTests(unittest.TestCase):
    def test_startup_uses_existing_cell_directory_and_explicit_access(self):
        with temporary_directory() as temporary:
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
        with temporary_directory() as temporary:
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
        with temporary_directory() as temporary:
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
        with temporary_directory() as temporary:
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
                self.assertNotIn('widget_features', receipt,
                                 'Cell-only requests must not misreport Editor fixed capabilities')
                self.assertEqual(receipt['cargo_release_overrides'], package.RELEASE_PROFILE_DEFAULTS)
                self.assertEqual(publish.call_args.kwargs['binary_source'],
                                 Path(temporary) / 'release/cell_editor_desktop')
                self.assertNotIn('CARGO_PROFILE_RELEASE_STRIP',
                                 publish.call_args.kwargs['info'].get('LSEnvironment', {}))

    def test_cli_build_and_metadata_keep_locked_and_offline(self):
        with temporary_directory() as temporary:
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
        with temporary_directory() as temporary:
            project = Path(temporary) / 'Author.cell'
            project.mkdir()
            for options in [['--project', str(project)], ['--access', 'read-only'],
                            ['--automation-write']]:
                with self.subTest(options=options), self.assertRaisesRegex(
                        package.PackagingError, 'only supported by Cell Editor'):
                    package.validate_options(package.parser().parse_args(['cell'] + options))
            self.assertEqual(list(project.iterdir()), [])

    def test_widget_features_normalize_without_enabling_unrequested_controls(self):
        """规范化只做空白、排序与去重，不猜测作品或扩展为全量控件。"""
        for value, expected in [
                (None, ()), ('', ()), ('  ', ()),
                ('color-picker', ('color-picker',)),
                (' math-formula, color-picker,color-picker ', ('color-picker', 'math-formula')),
                ('all-widgets', ('all-widgets',))]:
            with self.subTest(value=value):
                self.assertEqual(package.normalize_widget_features(value), expected)
        for feature in package.WIDGET_FEATURES:
            with self.subTest(feature=feature):
                self.assertEqual(package.normalize_widget_features(feature), (feature,))
        for value in ['unknown', 'ColorPicker', 'window', 'color-picker,,time-picker',
                      ',color-picker', 'color-picker,', 'color-picker --release',
                      'color-picker;touch /tmp/unwanted', '$(echo all-widgets)']:
            with self.subTest(value=value), self.assertRaises(package.PackagingError):
                package.normalize_widget_features(value)

    def test_widget_features_are_cell_only_and_option_validation_is_repeatable(self):
        """Editor 仍使用固定完整能力，不能借 Cell 专属开关冒充可裁剪。"""
        for value in ['', 'color-picker', 'all-widgets']:
            args = package.parser().parse_args(['cell_editor', '--widget-features', value])
            with self.subTest(value=value), self.assertRaisesRegex(
                    package.PackagingError, 'only supported by Cell'):
                package.validate_options(args)
        for options in [[], ['--widget-features', 'color-picker,math-formula']]:
            args = package.parser().parse_args(['cell'] + options)
            first = package.validate_options(args)
            features = args.requested_widget_features
            self.assertEqual(package.validate_options(args), first)
            self.assertEqual(args.requested_widget_features, features)

    def test_cell_cli_forwards_only_selected_widget_features_and_records_them(self):
        """Cargo 与包回执使用同一规范数组，参数保持 argv，不进入 shell。"""
        for value, expected in [
                (' math-formula, color-picker,color-picker ', ['color-picker', 'math-formula']),
                ('all-widgets', ['all-widgets']), ('', [])]:
            with self.subTest(value=value), temporary_directory() as temporary:
                target = Path(temporary)
                metadata = {'target_directory': temporary,
                            'packages': [{'name': 'cell', 'version': '0.1.0'}]}
                with mock.patch.object(sys, 'platform', 'darwin'), \
                     mock.patch.dict(os.environ, {'CARGO_TARGET_DIR': temporary}, clear=True), \
                     mock.patch.object(package.subprocess, 'check_output', side_effect=[
                         json.dumps(metadata).encode(), 'f' * 40, b'']), \
                     mock.patch.object(package.subprocess, 'run') as build, \
                     mock.patch.object(package, 'prepare_function_helper',
                                       return_value=(target / 'helper', 'a' * 64)) as helper, \
                     mock.patch.object(package, 'publish_bundle',
                                       return_value=target / 'Cell.app') as publish, \
                     contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(package.main([
                        'cell', '--widget-features', value, '--offline', '--release',
                        '--output', temporary]), 0)
                command = ['cargo', 'build', '--locked', '-p', 'cell', '--bin', 'cell']
                if expected:
                    command.extend(['--features', ','.join(expected)])
                command.extend(['--offline', '--release'])
                self.assertEqual(build.call_args.args[0], command)
                self.assertNotIn('shell', build.call_args.kwargs)
                self.assertEqual(publish.call_args.kwargs['build']['widget_features'], expected)
                helper.assert_called_once_with(target, 'release', offline=True)

    def test_invalid_widget_features_fail_before_query_build_or_publication(self):
        """无效选择应在构建与更新旧包之前失败，不留下半完成包。"""
        for options in [['cell', '--widget-features', 'color-picker,typo'],
                        ['cell_editor', '--widget-features', 'all-widgets']]:
            with self.subTest(options=options), \
                 mock.patch.object(sys, 'platform', 'darwin'), \
                 mock.patch.object(package.subprocess, 'check_output') as query, \
                 mock.patch.object(package.subprocess, 'run') as build, \
                 mock.patch.object(package, 'prepare_function_helper') as helper, \
                 mock.patch.object(package, 'publish_bundle') as publish, \
                 contextlib.redirect_stderr(io.StringIO()), \
                 self.assertRaises(SystemExit) as error:
                package.main(options)
            self.assertEqual(error.exception.code, 2)
            query.assert_not_called()
            build.assert_not_called()
            helper.assert_not_called()
            publish.assert_not_called()

    def test_cell_cli_builds_debug_and_release_with_pinned_helper(self):
        for release in [False, True]:
            with self.subTest(release=release), temporary_directory() as temporary:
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
                    self.assertEqual(output['build']['widget_features'], [])
                    if release:
                        for key, value in package.RELEASE_PROFILE_DEFAULTS.items():
                            self.assertEqual(environment[key], value)
                        self.assertEqual(output['build']['cargo_release_overrides'],
                                         package.RELEASE_PROFILE_DEFAULTS)
                    else:
                        self.assertNotIn('cargo_release_overrides', output['build'])
                        for key in package.RELEASE_PROFILE_DEFAULTS:
                            self.assertNotIn(key, environment)

    def test_embedded_options_default_name_content_identity_and_explicit_override(self):
        with temporary_directory() as temporary:
            source = Path(temporary) / 'EngineLesson.cellapp'
            content = b'exact published project bytes'
            source.write_bytes(content)
            args = package.parser().parse_args(['cell', '--cellapp', str(source)])
            identifier, environment = package.validate_options(args)
            expected = hashlib.sha256(content).hexdigest()
            self.assertEqual(args.app_name, 'EngineLesson')
            self.assertEqual(identifier, 'dev.cell.project.' + expected[:24])
            self.assertNotEqual(identifier, 'dev.cell.cell')
            self.assertEqual(environment, {})
            self.assertEqual(args.embedded_project.sha256, expected)
            self.assertEqual(args.embedded_project.bytes, len(content))
            renamed = Path(temporary) / 'Renamed.cellapp'
            renamed.write_bytes(content)
            self.assertEqual(package.validate_options(package.parser().parse_args([
                'cell', '--cellapp', str(renamed)]))[0], identifier)
            source.write_bytes(content + b'new revision')
            self.assertNotEqual(package.validate_options(package.parser().parse_args([
                'cell', '--cellapp', str(source)]))[0], identifier)
            explicit = package.parser().parse_args([
                'cell', '--cellapp', str(source), '--app-name', 'Engine Lesson 课件',
                '--bundle-id', 'dev.cell.project.enginelesson'])
            self.assertEqual(package.validate_options(explicit)[0], 'dev.cell.project.enginelesson')
            self.assertEqual(explicit.app_name, 'Engine Lesson 课件')

    def test_embedded_arguments_are_cell_only_and_name_requires_input(self):
        for options in [['--cellapp', 'missing.cellapp'], ['--app-name', 'Lesson'],
                        ['cell_editor', '--cellapp', 'missing.cellapp', '--app-name', 'Lesson']]:
            with self.subTest(options=options), self.assertRaisesRegex(
                    package.PackagingError, 'only supported by Cell'):
                package.validate_options(package.parser().parse_args(options))
        with self.assertRaisesRegex(package.PackagingError, 'requires --cellapp'):
            package.validate_options(package.parser().parse_args(['cell', '--app-name', 'Lesson']))

    def test_embedded_input_rejects_links_nonregular_empty_wrong_suffix_and_oversize(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            source = root / 'Good.cellapp'
            source.write_bytes(b'bounded bytes')
            link = root / 'Link.cellapp'
            link.symlink_to(source)
            directory = root / 'Directory.cellapp'
            directory.mkdir()
            empty = root / 'Empty.cellapp'
            empty.touch()
            ordinary = root / 'Wrong.bin'
            ordinary.write_bytes(b'ordinary')
            oversized = root / 'Oversized.cellapp'
            with oversized.open('wb') as output:
                output.truncate(package.MAX_CELLAPP_BYTES + 1)
            for invalid in [link, directory, empty, ordinary, oversized]:
                with self.subTest(path=invalid.name), self.assertRaises(package.PackagingError):
                    package.validate_options(package.parser().parse_args(['cell', '--cellapp', str(invalid)]))
            with self.assertRaises(FileNotFoundError):
                package.validate_options(package.parser().parse_args([
                    'cell', '--cellapp', str(root / 'Missing.cellapp')]))
            self.assertEqual(source.read_bytes(), b'bounded bytes')

    def test_embedded_name_rejects_unsafe_explicit_and_inferred_filenames(self):
        with temporary_directory() as temporary:
            source = Path(temporary) / 'Lesson.cellapp'
            source.write_bytes(b'project')
            for name in ['', ' ', ' leading', 'trailing ', '.', '..', '../Escape', 'part/name',
                         'part\\name', 'part:name', 'line\nname', 'line\rname', 'nul\0name',
                         'control\x1fname', 'del\x7fname', 'line\u2028name', '名' * 67]:
                with self.subTest(name=repr(name)), self.assertRaisesRegex(
                        package.PackagingError, 'safe, nonempty single filename'):
                    package.validate_options(package.parser().parse_args([
                        'cell', '--cellapp', str(source), '--app-name', name]))
            for filename in ['..cellapp', 'Bad\nName.cellapp']:
                inferred = Path(temporary) / filename
                inferred.write_bytes(b'project')
                with self.subTest(filename=repr(filename)), self.assertRaises(package.PackagingError):
                    package.validate_options(package.parser().parse_args(['cell', '--cellapp', str(inferred)]))

    def test_embedded_cli_pins_helper_before_main_build_and_selects_project_bundle(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            source = root / 'EngineLesson.cellapp'
            source.write_bytes(b'published lesson')
            metadata = {'target_directory': temporary, 'packages': [{'name': 'cell', 'version': '0.1.0'}]}
            events = []

            def prepare(*args, **kwargs):
                events.append('helper-signed-and-pinned')
                return root / 'helper', 'c' * 64

            def compile_app(*args, **kwargs):
                events.append('main-build')
                self.assertEqual(kwargs['env']['CELL_FUNCTION_HELPER_SHA256'], 'c' * 64)

            def publish_app(*args, **kwargs):
                events.append('publish')
                return args[0]

            with mock.patch.object(sys, 'platform', 'darwin'), \
                 mock.patch.dict(os.environ, {'CARGO_TARGET_DIR': temporary}, clear=True), \
                 mock.patch.object(package.subprocess, 'check_output', side_effect=[
                     json.dumps(metadata).encode(), 'a' * 40, b'']), \
                 mock.patch.object(package.subprocess, 'run', side_effect=compile_app), \
                 mock.patch.object(package, 'prepare_function_helper', side_effect=prepare), \
                 mock.patch.object(package, 'publish_bundle', side_effect=publish_app) as publish, \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(package.main(['cell', '--cellapp', str(source), '--app-name', 'Lesson',
                                               '--output', temporary]), 0)
            self.assertEqual(events, ['helper-signed-and-pinned', 'main-build', 'publish'])
            self.assertEqual(publish.call_args.args[0], root / 'Lesson.app')
            options = publish.call_args.kwargs
            self.assertEqual(options['info']['CFBundleName'], 'Lesson')
            self.assertEqual(options['info']['CFBundleDisplayName'], 'Lesson')
            self.assertEqual(options['info']['CFBundleIdentifier'],
                             'dev.cell.project.' + package.digest(source)[:24])
            self.assertEqual(options['embedded_project'], package.describe_cellapp(source))
            self.assertEqual(options['binary_source'], root / 'debug/cell')

    def test_failed_embedded_main_build_never_publishes(self):
        with temporary_directory() as temporary:
            source = Path(temporary) / 'Lesson.cellapp'
            source.write_bytes(b'project')
            metadata = {'target_directory': temporary, 'packages': [{'name': 'cell', 'version': '0.1.0'}]}
            with mock.patch.object(sys, 'platform', 'darwin'), \
                 mock.patch.object(package.subprocess, 'check_output', return_value=json.dumps(metadata).encode()), \
                 mock.patch.object(package, 'prepare_function_helper', return_value=(Path(temporary) / 'helper', 'c' * 64)), \
                 mock.patch.object(package.subprocess, 'run', side_effect=subprocess.CalledProcessError(1, ['cargo'])), \
                 mock.patch.object(package, 'publish_bundle') as publish, \
                 contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                package.main(['cell', '--cellapp', str(source), '--output', temporary])
            publish.assert_not_called()

    def test_project_verifier_invokes_the_actual_binary_read_only(self):
        with mock.patch.object(package.subprocess, 'run') as run:
            package.verify_cellapp(Path('/exact/staged/Contents/MacOS/cell'), Path('/exact/Project.cellapp'))
            run.assert_called_once_with(['/exact/staged/Contents/MacOS/cell', '--verify',
                                         '/exact/Project.cellapp'], check=True)
        with mock.patch.object(package.subprocess, 'run', side_effect=subprocess.CalledProcessError(1, ['cell'])), \
             self.assertRaises(subprocess.CalledProcessError):
            package.verify_cellapp(Path('/exact/cell'), Path('/exact/Project.cellapp'))

    def test_helper_is_signed_verified_then_hashed_before_main_can_pin_it(self):
        with temporary_directory() as temporary:
            target = Path(temporary)
            (target / 'debug').mkdir()
            (target / 'debug/cell-function-runner').write_bytes(b'unsigned helper')
            events = []

            def run(command, **kwargs):
                if command[0] == 'cargo':
                    events.append('helper-build')
                    self.assertIn('--locked', command)
                else:
                    events.append('helper-sign')
                    Path(command[-1]).write_bytes(b'signed helper')

            def verify(path):
                events.append('helper-verify')
                self.assertEqual(path.read_bytes(), b'signed helper')

            with mock.patch.object(package.subprocess, 'run', side_effect=run), \
                 mock.patch.object(package, 'verify_signature', side_effect=verify):
                helper, sha256 = package.prepare_function_helper(target, 'debug', offline=True)
            self.assertEqual(events, ['helper-build', 'helper-sign', 'helper-verify'])
            self.assertEqual(sha256, hashlib.sha256(b'signed helper').hexdigest())
            self.assertEqual(helper.read_bytes(), b'signed helper')


    def test_managed_path_covers_bundled_content_tree(self):
        self.assertTrue(
            package.managed_path(Path('Contents/Resources/cell_content/manifest.json'), 'CellEditor')
        )
        self.assertTrue(
            package.managed_path(
                Path('Contents/Resources/cell_content/runtime/fonts/simsun.ttf'), 'CellEditor'
            )
        )

@unittest.skipUnless(sys.platform == 'darwin', 'publisher uses macOS atomic renameatx_np')
class PublisherTests(unittest.TestCase):
    def setUp(self):
        self.temporary = temporary_directory(prefix='cell-package-tests-')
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
        self.cell_info = {**self.info, 'CFBundleExecutable': 'cell'}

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

    def embedded(self, content=b'exact published lesson\x00\xff'):
        source = self.root / 'EngineLesson.cellapp'
        source.write_bytes(content)
        return package.describe_cellapp(source)

    def publish_embedded(self, project, **overrides):
        options = {'info': self.cell_info, 'embedded_project': project,
                   'project_validator': lambda binary, source: None}
        options.update(overrides)
        return self.publish(**options)

    @staticmethod
    def resource_sign(bundle):
        directory = bundle / 'Contents/_CodeSignature'
        directory.mkdir(exist_ok=True)
        records = {str(path.relative_to(bundle / 'Contents')):
                   {'hash2': bytes.fromhex(package.digest(path))}
                   for path in (bundle / 'Contents/Resources').rglob('*') if path.is_file()}
        (directory / 'CodeResources').write_bytes(plistlib.dumps({'files2': records}))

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

    def test_embedded_cell_update_records_new_widget_selection_and_keeps_verification(self):
        """更新回执记录本次选择，不沿用旧选择，也不跳过内嵌作品两次验证。"""
        project = self.embedded()
        for index, features in enumerate([['color-picker'], [], ['all-widgets']]):
            validator = mock.Mock()
            self.publish_embedded(
                project, update=index > 0, project_validator=validator,
                build={'source_head': 'a' * 40, 'profile': 'debug',
                       'widget_features': features})
            receipt = json.loads((self.bundle / package.BUILD_METADATA).read_text())
            self.assertEqual(receipt['widget_features'], features)
            self.assertEqual(receipt['embedded_project'], project.receipt())
            self.assertEqual((self.bundle / package.EMBEDDED_PROJECT).read_bytes(),
                             project.source.read_bytes())
            self.assertEqual(validator.call_count, 2)
            self.assertEqual(validator.call_args_list[0], mock.call(self.binary, project.source))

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

    def test_embedded_bytes_and_pinned_helper_are_verified_before_outer_sign(self):
        project = self.embedded()
        helper = self.root / 'signed-helper'
        helper.write_bytes(b'signed helper')
        events = []

        def validate(binary, source):
            if source == project.source:
                events.append('source-verify')
                self.assertEqual(binary, self.binary)
            else:
                events.append('staged-verify')
                stage = source.parents[2]
                self.assertEqual(source, stage / package.EMBEDDED_PROJECT)
                self.assertEqual(binary, stage / 'Contents/MacOS/cell')
                self.assertNotEqual(source.stat().st_ino, project.source.stat().st_ino)
            self.assertEqual(binary.read_bytes(), self.binary.read_bytes())
            self.assertEqual(source.read_bytes(), project.source.read_bytes())

        def validate_helper(path):
            events.append('helper-verify')
            self.assertEqual(path.read_bytes(), helper.read_bytes())

        def sign(stage):
            events.append('outer-sign')
            self.assertEqual(events, ['source-verify', 'helper-verify', 'staged-verify', 'outer-sign'])
            self.assertEqual((stage / package.EMBEDDED_PROJECT).read_bytes(), project.source.read_bytes())
            receipt = json.loads((stage / package.BUILD_METADATA).read_text())
            self.assertEqual(receipt['embedded_project'], {
                'relative_path': 'Contents/Resources/Project.cellapp',
                'sha256': project.sha256, 'bytes': project.bytes})
            self.assertNotIn(str(project.source), json.dumps(receipt))
            self.assertEqual(receipt['native_function_helper']['sha256'], package.digest(helper))
            self.fake_sign(stage)

        self.publish_embedded(project, project_validator=validate, signer=sign,
                              helper_source=helper, helper_sha256=package.digest(helper),
                              helper_verifier=validate_helper,
                              verifier=lambda path: events.append('outer-verify'))
        self.assertEqual(events[-2:], ['outer-sign', 'outer-verify'])
        project.source.unlink()
        copied = self.bundle / package.EMBEDDED_PROJECT
        self.assertEqual(copied.read_bytes(), b'exact published lesson\x00\xff')
        self.assertEqual(copied.stat().st_size, project.bytes)
        self.assertEqual(package.digest(copied), project.sha256)

    def test_source_or_staged_verification_failure_never_replaces_old_app(self):
        project = self.embedded()
        self.publish_embedded(project)
        before = package.fingerprint(self.bundle)
        self.binary.write_bytes(b'candidate binary')
        for failure in ['source', 'stage']:
            def validate(binary, source):
                if (source == project.source) == (failure == 'source'):
                    raise package.PackagingError('injected project verification failure')

            with self.subTest(failure=failure):
                signer = mock.Mock()
                with self.assertRaisesRegex(package.PackagingError, 'project verification failure'):
                    self.publish_embedded(project, update=True, project_validator=validate, signer=signer)
                signer.assert_not_called()
                self.assertEqual(package.fingerprint(self.bundle), before)
                self.assertEqual(list(self.root.glob('.*.stage-*')), [])

    def test_failed_embedded_signing_cannot_change_old_project_inode_or_bytes(self):
        project = self.embedded()
        self.publish_embedded(project)
        previous = self.bundle / package.EMBEDDED_PROJECT
        inode, content = previous.stat().st_ino, previous.read_bytes()
        before = package.fingerprint(self.bundle)
        candidate = self.embedded(b'new verified project bytes')

        def fail(stage):
            staged = stage / package.EMBEDDED_PROJECT
            self.assertNotEqual(staged.stat().st_ino, inode)
            staged.write_bytes(b'failure during final signing')
            raise package.PackagingError('injected outer signing failure')

        with self.assertRaisesRegex(package.PackagingError, 'outer signing failure'):
            self.publish_embedded(candidate, update=True, signer=fail)
        self.assertEqual(previous.stat().st_ino, inode)
        self.assertEqual(previous.read_bytes(), content)
        self.assertEqual(package.fingerprint(self.bundle), before)

    def test_input_change_after_preflight_or_during_source_verify_is_refused(self):
        self.publish_embedded(self.embedded())
        before = package.fingerprint(self.bundle)
        for phase in ['after-preflight', 'during-verify']:
            project = self.embedded(b'A' * 24)
            validator = mock.Mock()
            if phase == 'after-preflight':
                project.source.write_bytes(b'B' * 24)
            else:
                validator.side_effect = lambda binary, source: source.write_bytes(b'C' * 24)
            with self.subTest(phase=phase), self.assertRaisesRegex(package.PackagingError, 'changed'):
                self.publish_embedded(project, update=True, project_validator=validator)
            if phase == 'after-preflight':
                validator.assert_not_called()
            self.assertEqual(package.fingerprint(self.bundle), before)

    def test_input_change_during_copy_is_refused_and_preserves_old_app(self):
        self.publish_embedded(self.embedded())
        before = package.fingerprint(self.bundle)
        candidate = self.embedded(b'candidate copy bytes')
        original = package.stream_cellapp

        def mutate_during_copy(source, destination=None):
            result = original(source, destination)
            if destination is not None:
                candidate.source.write_bytes(b'concurrent replacement of source bytes')
            return result

        with mock.patch.object(package, 'stream_cellapp', side_effect=mutate_during_copy), \
             self.assertRaisesRegex(package.PackagingError, 'changed'):
            self.publish_embedded(candidate, update=True)
        self.assertEqual(package.fingerprint(self.bundle), before)
        self.assertEqual(list(self.root.glob('.*.stage-*')), [])

    def test_source_symlink_swap_before_copy_is_refused(self):
        self.publish_embedded(self.embedded())
        before = package.fingerprint(self.bundle)
        candidate = self.embedded(b'candidate')
        other = self.root / 'Other.cellapp'
        other.write_bytes(b'candidate')
        original = package.copy_cellapp

        def swap_source(project, destination):
            project.source.unlink()
            project.source.symlink_to(other)
            original(project, destination)

        with mock.patch.object(package, 'copy_cellapp', side_effect=swap_source), \
             self.assertRaisesRegex(package.PackagingError, 'non-symlink'):
            self.publish_embedded(candidate, update=True)
        self.assertEqual(other.read_bytes(), b'candidate')
        self.assertEqual(package.fingerprint(self.bundle), before)

    def test_staged_project_change_during_verify_cannot_be_signed(self):
        project = self.embedded()
        self.publish_embedded(project)
        before = package.fingerprint(self.bundle)
        signer = mock.Mock()

        def change_staged(binary, source):
            if source != project.source:
                source.write_bytes(b'X' * project.bytes)

        with self.assertRaisesRegex(package.PackagingError, 'staged embedded project changed'):
            self.publish_embedded(project, update=True, project_validator=change_staged, signer=signer)
        signer.assert_not_called()
        self.assertEqual(package.fingerprint(self.bundle), before)

    def test_embedded_update_then_generic_conversion_preserves_unrelated_user_inode(self):
        project = self.embedded()
        self.publish_embedded(project)
        old_project = self.bundle / package.EMBEDDED_PROJECT
        old_inode, old_bytes = old_project.stat().st_ino, old_project.read_bytes()
        user = self.bundle / 'Contents/Resources/user-notes.txt'
        user.write_text('keep user file')
        user_inode = user.stat().st_ino
        candidate = self.embedded(b'new embedded version')

        def sign(stage):
            self.assertEqual(old_project.stat().st_ino, old_inode)
            self.assertEqual(old_project.read_bytes(), old_bytes)
            self.assertNotEqual((stage / package.EMBEDDED_PROJECT).stat().st_ino, old_inode)
            self.fake_sign(stage)

        self.publish_embedded(candidate, update=True, signer=sign)
        self.assertEqual(old_project.read_bytes(), b'new embedded version')
        self.assertEqual(user.stat().st_ino, user_inode)
        previous_receipt = json.loads((self.bundle / package.BUILD_METADATA).read_text())
        self.publish(update=True, info=self.cell_info, build=previous_receipt)
        self.assertFalse(old_project.exists(), 'generic app must not auto-load a stale managed project')
        self.assertNotIn('embedded_project', json.loads((self.bundle / package.BUILD_METADATA).read_text()))
        self.assertEqual(user.read_text(), 'keep user file')
        self.assertEqual(user.stat().st_ino, user_inode)

    def test_missing_or_tampered_project_cannot_bypass_update_by_becoming_generic(self):
        project = self.embedded()
        options = {'signer': self.resource_sign, 'previous_verifier': package.verify_previous_signature}
        with mock.patch.object(package.subprocess, 'run'):
            for mutation in ['missing', 'tampered']:
                self.publish_embedded(project, **options)
                previous = self.bundle / package.EMBEDDED_PROJECT
                if mutation == 'missing':
                    previous.unlink()
                else:
                    previous.write_bytes(b'tampered project bytes')
                before = package.fingerprint(self.bundle)
                for generic in [False, True]:
                    with self.subTest(mutation=mutation, generic=generic), self.assertRaisesRegex(
                            package.PackagingError, 'managed embedded project'):
                        if generic:
                            self.publish(update=True, info=self.cell_info, **options)
                        else:
                            self.publish_embedded(project, update=True, **options)
                    self.assertEqual(package.fingerprint(self.bundle), before)
                shutil.rmtree(self.bundle)

    def test_forged_project_receipt_still_fails_the_old_signature_envelope(self):
        project = self.embedded()
        options = {'signer': self.resource_sign, 'previous_verifier': package.verify_previous_signature}
        with mock.patch.object(package.subprocess, 'run'):
            self.publish_embedded(project, **options)
            previous = self.bundle / package.EMBEDDED_PROJECT
            previous.write_bytes(b'forged project and receipt')
            metadata = self.bundle / package.BUILD_METADATA
            build = json.loads(metadata.read_text())
            build['embedded_project'] = package.describe_cellapp(previous).receipt()
            metadata.write_text(json.dumps(build))
            before = package.fingerprint(self.bundle)
            with self.assertRaisesRegex(package.PackagingError, 'managed resource differs from its signature'):
                self.publish(update=True, info=self.cell_info, **options)
            self.assertEqual(package.fingerprint(self.bundle), before)

    def test_unrecorded_project_is_refused_instead_of_preserved_as_a_user_resource(self):
        options = {'signer': self.resource_sign, 'previous_verifier': package.verify_previous_signature}
        self.publish(info=self.cell_info, **options)
        (self.bundle / package.EMBEDDED_PROJECT).write_bytes(b'unrecorded automatic startup project')
        before = package.fingerprint(self.bundle)
        with mock.patch.object(package.subprocess, 'run'), self.assertRaisesRegex(
                package.PackagingError, 'managed embedded project'):
            self.publish(update=True, info=self.cell_info, **options)
        self.assertEqual(package.fingerprint(self.bundle), before)

    def test_embedded_publisher_refuses_editor_even_with_an_injected_validator(self):
        validator = mock.Mock()
        with self.assertRaisesRegex(package.PackagingError, 'require the Cell executable'):
            self.publish(embedded_project=self.embedded(), project_validator=validator)
        validator.assert_not_called()
        self.assertFalse(self.bundle.exists())

    def test_real_codesign_envelope_covers_embedded_project_and_generic_removal(self):
        # Actual signing/old-envelope verification; codec validation is injected
        # here because /usr/bin/true is only the Mach-O signing fixture.
        shutil.copyfile('/usr/bin/true', self.binary)
        self.binary.chmod(0o755)
        project = self.embedded()
        options = {'signer': package.sign_bundle, 'verifier': package.verify_signature,
                   'previous_verifier': package.verify_previous_signature}
        self.publish_embedded(project, **options)
        previous = self.bundle / package.EMBEDDED_PROJECT
        content = previous.read_bytes()
        previous.write_bytes(b'tampered actual signed resource')
        with self.assertRaises(package.PackagingError):
            self.publish(update=True, info=self.cell_info, **options)
        previous.write_bytes(content)
        user = self.bundle / 'Contents/Resources/user-notes.txt'
        user.write_text('keep extra resource')
        self.publish(update=True, info=self.cell_info, **options)
        self.assertFalse(previous.exists())
        self.assertEqual(user.read_text(), 'keep extra resource')
        subprocess.run(['codesign', '--verify', '--strict', str(self.bundle)], check=True)


    def test_bundled_content_is_staged_recorded_and_tamper_checked(self):
        content_src = self.root / 'cell_content_fixture'
        (content_src / 'runtime/fonts').mkdir(parents=True)
        (content_src / 'manifest.json').write_text('{"schema":1}\n', encoding='utf-8')
        (content_src / 'runtime/fonts/demo.ttf').write_bytes(b'\x00\x01\x00\x00demo')

        options = {
            'signer': self.resource_sign,
            'previous_verifier': package.verify_previous_signature,
            'content_source': content_src,
        }
        self.publish(**options)

        staged_manifest = self.bundle / package.CONTENT_MANIFEST
        self.assertTrue(staged_manifest.is_file())
        build = json.loads((self.bundle / package.BUILD_METADATA).read_text(encoding='utf-8'))
        self.assertEqual(build['bundled_content']['relative_path'], str(package.CONTENT_ROOT))
        self.assertEqual(build['bundled_content']['file_count'], 2)
        self.assertEqual(
            build['bundled_content']['manifest_sha256'],
            package.digest(staged_manifest),
        )

        # 篡改包内 cell_content 文件数量必须被 previous_verifier 拒绝
        (self.bundle / package.CONTENT_ROOT / 'extra.txt').write_text('tamper', encoding='utf-8')
        with self.assertRaisesRegex(package.PackagingError, 'managed bundled content'):
            self.publish(update=True, **options)

    def test_bundled_content_rejects_unresolved_git_lfs_pointer(self):
        content_src = self.root / 'cell_content_lfs'
        content_src.mkdir(parents=True)
        (content_src / 'manifest.json').write_text('{"schema":1}\n', encoding='utf-8')
        (content_src / 'font.ttf').write_text(
            'version https://git-lfs.github.com/spec/v1\noid sha256:00\nsize 123\n',
            encoding='utf-8',
        )
        with self.assertRaisesRegex(package.PackagingError, 'unresolved Git LFS pointer'):
            self.publish(content_source=content_src)

if __name__ == '__main__':
    unittest.main()
