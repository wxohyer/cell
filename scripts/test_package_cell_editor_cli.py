#!/usr/bin/env python3
"""Pure CLI deployment orchestration tests: no Cargo, codesign or OS atomic-swap proof.

File-operation/signature doubles below exercise ordering, rejection and rollback.
Actual target-OS publication and C6 helper execution remain separate C7 gates.
"""
import hashlib
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest import mock

import package_cell_editor_cli as package


def temporary_directory():
    # The publisher requires real parent paths even when the system temp root is a symlink.
    return tempfile.TemporaryDirectory(
        prefix='pure-deployment-', dir=Path(tempfile.gettempdir()).resolve())


def code(path, value):
    path.write_bytes(value)
    path.chmod(0o755)
    return path


def receipt(platform):
    return {'source_head': 'a' * 40, 'source_dirty': True,
            'source_inputs_sha256': 'b' * 64, 'source_input_files': 1,
            'source_input_bytes': 32, 'source_status_sha256': 'c' * 64,
            'source_root': '/explicit/test-source', 'platform': platform,
            'features': {'requested': [], 'default_features': True,
                         'declared_features_sha256': 'd' * 64},
            'toolchain': {'rustc': 'test-only rustc', 'cargo': 'test-only cargo',
                          'rust_toolchain_toml_sha256': 'e' * 64},
            'cargo_profile': 'release', 'package_version': '0.1.0'}


def tree_bytes(root):
    return {str(path.relative_to(root)): path.read_bytes()
            for path in root.rglob('*') if path.is_file()}


def state_mover(source, destination, *, swap=False, platform=None):
    """Test double of final directory states, deliberately NOT an atomicity test."""
    if swap:
        temporary = source.with_name(source.name + '.test-exchange')
        source.rename(temporary)
        destination.rename(source)
        temporary.rename(destination)
    else:
        if destination.exists() or destination.is_symlink():
            raise FileExistsError(destination)
        source.rename(destination)


class DeploymentTests(unittest.TestCase):
    def sources(self, root, suffix=b''):
        return (code(root / 'cargo-cli', b'test-cli' + suffix),
                code(root / 'signed-helper', b'test-helper-signed' + suffix))

    def publish(self, output, cli, helper, *, platform='darwin', **options):
        return package.publish_install(output, binary_source=cli, helper_source=helper,
            helper_sha256=package.digest(helper), build=receipt(platform), platform=platform,
            signer=options.pop('signer', lambda _: None),
            verifier=options.pop('verifier', lambda _: None),
            mover=options.pop('mover', state_mover), sync=lambda _: None, **options)

    def test_fixed_layout_and_manifest_use_delivered_code_and_do_not_resign_helper(self):
        for platform, helper_relative in [('darwin', 'Helpers/cell-function-runner'),
                                          ('linux', 'libexec/cell-function-runner')]:
            with self.subTest(platform=platform), temporary_directory() as temporary:
                root = Path(temporary)
                cli, helper = self.sources(root)
                output = root / 'Installed'
                signed = []
                self.publish(output, cli, helper, platform=platform,
                             signer=lambda path: signed.append(str(path.relative_to(path.parents[1]))))
                self.assertEqual(signed, ['bin/cell_editor_cli'] if platform == 'darwin' else [])
                manifest = json.loads((output / package.MANIFEST).read_text())
                self.assertEqual(set(manifest['files']), {'bin/cell_editor_cli', helper_relative})
                self.assertEqual(manifest['native_function_helper']['relative_path'], '../' + helper_relative)
                self.assertEqual(manifest['native_function_helper']['sha256'], package.digest(helper))
                self.assertEqual(manifest['files'][helper_relative]['sha256'], package.digest(output / helper_relative))
                self.assertEqual((output / helper_relative).read_bytes(), helper.read_bytes())
                self.assertEqual(manifest['source_head'], 'a' * 40)
                self.assertTrue(manifest['source_dirty'])
                self.assertIn('not this deployment manifest', manifest['native_function_helper']['authority'])

    def test_manifest_schema_version_rejects_bool_and_float_before_update(self):
        for version in (True, 1.0):
            with self.subTest(version=version), temporary_directory() as temporary:
                root = Path(temporary)
                cli, helper = self.sources(root)
                output = self.publish(root / 'Installed', cli, helper)
                path = output / package.MANIFEST
                manifest = json.loads(path.read_text())
                manifest['schema_version'] = version
                path.write_text(json.dumps(manifest), encoding='utf-8')
                before = tree_bytes(output)
                with self.assertRaisesRegex(package.DeploymentError, 'incompatible'):
                    self.publish(output, cli, helper, update=True,
                                 signer=lambda _: self.fail('ambiguous version reached staging/signing'))
                self.assertEqual(tree_bytes(output), before)

    def test_helper_policy_version_rejects_bool_and_float_before_update(self):
        for version in (True, 1.0):
            with self.subTest(version=version), temporary_directory() as temporary:
                root = Path(temporary)
                cli, helper = self.sources(root)
                output = self.publish(root / 'Installed', cli, helper)
                path = output / package.MANIFEST
                manifest = json.loads(path.read_text())
                manifest['native_function_helper']['version'] = version
                path.write_text(json.dumps(manifest), encoding='utf-8')
                before = tree_bytes(output)
                with self.assertRaisesRegex(package.DeploymentError, 'layout/policy/hash'):
                    self.publish(output, cli, helper, update=True,
                                 signer=lambda _: self.fail('ambiguous helper policy reached staging/signing'))
                self.assertEqual(tree_bytes(output), before)

    def test_manifest_strict_json_rejects_duplicates_nonfinite_and_oversized_reads(self):
        def duplicate_header(text):
            return text.replace('"schema_version": 1', '"schema_version": 0, "schema_version": 1', 1)
        def duplicate_policy(text):
            # Same-value duplicates are ambiguous too; the old last-wins loader
            # would accept both this and the top-level conflicting version.
            return text.replace('"version": 1', '"version": 1, "version": 1', 1)
        def duplicate_hash(text):
            key = '"sha256": '
            start = text.index(key) + len(key)
            end = text.index('"', start + 1) + 1
            return text[:end] + ', ' + key + text[start:end] + text[end:]
        for label, mutate, message in (
                ('top-level duplicate', duplicate_header, 'duplicate'),
                ('nested policy duplicate', duplicate_policy, 'duplicate'),
                ('nested file hash duplicate', duplicate_hash, 'duplicate'),
                ('nonfinite constant', lambda text: text[:-1] + ', "extra": NaN}', 'non-finite'),
                ('overflowing JSON float', lambda text: text[:-1] + ', "extra": 1e999}', 'non-finite'),
                ('oversized', lambda text: text + ' ' * package.MAX_MANIFEST_BYTES, 'budget'),
                ('invalid UTF-8', lambda text: text.encode('utf-8') + b'\xff', 'invalid deployment manifest JSON')):
            with self.subTest(label=label), temporary_directory() as temporary:
                root = Path(temporary)
                cli, helper = self.sources(root)
                output = self.publish(root / 'Installed', cli, helper)
                path = output / package.MANIFEST
                corrupted = mutate(json.dumps(json.loads(path.read_text())))
                path.write_bytes(corrupted if isinstance(corrupted, bytes) else corrupted.encode('utf-8'))
                before = tree_bytes(output)
                with self.assertRaisesRegex(package.DeploymentError, message):
                    self.publish(output, cli, helper, update=True,
                                 signer=lambda _: self.fail('invalid manifest reached staging/signing'))
                self.assertEqual(tree_bytes(output), before)
        # A file growing after stat must still be bounded by the actual read.
        with temporary_directory() as temporary:
            path = Path(temporary) / 'manifest.json'
            path.write_bytes(b'{}')
            with mock.patch.object(Path, 'open', mock.mock_open(read_data=b' ' * (package.MAX_MANIFEST_BYTES + 1))) as opened:
                with self.assertRaisesRegex(package.DeploymentError, 'budget'):
                    package.read_deployment_manifest(path)
                opened().read.assert_called_once_with(package.MAX_MANIFEST_BYTES + 1)

    def test_no_clobber_and_prepublication_update_failure_preserve_every_old_file(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            cli, helper = self.sources(root)
            output = self.publish(root / 'Installed', cli, helper)
            before = tree_bytes(output)
            with self.assertRaises(package.DeploymentError):
                self.publish(output, cli, helper)
            self.assertEqual(tree_bytes(output), before)
            def failing_signer(_):
                raise ValueError('test-only signing refusal')
            with self.assertRaisesRegex(ValueError, 'signing refusal'):
                self.publish(output, cli, helper, update=True, signer=failing_signer)
            self.assertEqual(tree_bytes(output), before)
            self.assertEqual(set(p.name for p in root.iterdir()), {'cargo-cli', 'signed-helper', 'Installed'})

    def test_managed_hash_signature_and_unmanaged_entries_are_checked_before_update(self):
        for failure in ('hash', 'signature', 'foreign-file'):
            with self.subTest(failure=failure), temporary_directory() as temporary:
                root = Path(temporary)
                cli, helper = self.sources(root)
                output = self.publish(root / 'Installed', cli, helper)
                if failure == 'hash':
                    (output / 'Helpers/cell-function-runner').write_bytes(b'changed helper')
                if failure == 'foreign-file':
                    (output / 'user-file').write_bytes(b'do not remove')
                before = tree_bytes(output)
                def verifier(path):
                    if failure == 'signature' and output in path.parents:
                        raise ValueError('test-only old signature refusal')
                with self.assertRaises((package.DeploymentError, ValueError)):
                    self.publish(output, cli, helper, update=True, verifier=verifier)
                self.assertEqual(tree_bytes(output), before)

    def test_foreign_subtree_is_refused_without_recursive_enumeration(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            cli, helper = self.sources(root)
            output = self.publish(root / 'Installed', cli, helper)
            foreign = output / 'UnmanagedHugeTree'
            foreign.mkdir()
            actual_scandir = os.scandir
            visited = []
            def finite_scandir(path):
                path = Path(path)
                self.assertFalse(path == foreign or foreign in path.parents,
                                 'a foreign user subtree must never be enumerated')
                visited.append(path)
                return actual_scandir(path)
            with mock.patch.object(package.os, 'scandir', side_effect=finite_scandir):
                with self.assertRaisesRegex(package.DeploymentError, 'unmanaged entries'):
                    package.validate_install(output, 'darwin', verifier=lambda _: None)
            self.assertEqual(visited, [output])

    def test_postsign_helper_mutation_is_rejected_before_any_publication(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            cli, helper = self.sources(root)
            output = root / 'Installed'
            def bad_signer(binary):
                (binary.parents[1] / 'Helpers/cell-function-runner').write_bytes(b'resigned helper')
            with self.assertRaisesRegex(package.DeploymentError, 'helper changed after signing'):
                self.publish(output, cli, helper, signer=bad_signer)
            self.assertFalse(output.exists())
            self.assertEqual(helper.read_bytes(), b'test-helper-signed')
            self.assertEqual(set(p.name for p in root.iterdir()), {'cargo-cli', 'signed-helper'})

    def test_postpublication_verification_failure_rolls_back_original_update(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            cli, helper = self.sources(root)
            output = self.publish(root / 'Installed', cli, helper)
            before = tree_bytes(output)
            cli.write_bytes(b'updated-cli')
            calls = []
            def mover(source, destination, **options):
                calls.append(options['swap'])
                state_mover(source, destination, **options)
            def verifier(path):
                if path == output / package.BINARY and len(calls) == 1:
                    raise ValueError('test-only post-install refusal')
            with self.assertRaisesRegex(package.DeploymentError, 'previous installation restored'):
                self.publish(output, cli, helper, update=True, mover=mover, verifier=verifier)
            self.assertEqual(calls, [True, True])
            self.assertEqual(tree_bytes(output), before)
            self.assertEqual(set(p.name for p in root.iterdir()), {'cargo-cli', 'signed-helper', 'Installed'})

    def test_atomic_publication_refusal_does_not_remove_previous_installation(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            cli, helper = self.sources(root)
            output = self.publish(root / 'Installed', cli, helper)
            before = tree_bytes(output)
            def refuse(*_, **__):
                raise OSError('test-only exchange refusal before mutation')
            with self.assertRaisesRegex(OSError, 'exchange refusal'):
                self.publish(output, cli, helper, update=True, mover=refuse)
            self.assertEqual(tree_bytes(output), before)

    def test_successful_update_replaces_complete_managed_tree(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            cli, helper = self.sources(root)
            output = self.publish(root / 'Installed', cli, helper, platform='linux')
            cli.write_bytes(b'new cli')
            helper.write_bytes(b'new pinned helper')
            self.publish(output, cli, helper, platform='linux', update=True)
            self.assertEqual((output / package.BINARY).read_bytes(), b'new cli')
            self.assertEqual((output / 'libexec/cell-function-runner').read_bytes(), b'new pinned helper')
            package.validate_install(output, 'linux', verifier=lambda _: self.fail('Linux must not pretend to codesign'))


class BuildOrchestrationTests(unittest.TestCase):
    def test_features_are_bounded_declared_cli_names_not_dependency_or_runtime_profiles(self):
        metadata = {'packages': [{'name': 'cell_editor_cli', 'features': {'author': [], 'run': []}}]}
        features = package.selected_features(metadata, ['run, author', 'run'])
        self.assertEqual(features['requested'], ['author', 'run'])
        for names in (['not-declared'], ['cell_editor/pathtrace'], ['--all-features'], ['*'], ['x' * 65]):
            with self.subTest(names=names), self.assertRaises(package.DeploymentError):
                package.selected_features(metadata, names)
        self.assertEqual(package.selected_features({'packages': [{'name': 'cell_editor_cli', 'features': {}}]}, [])['requested'], [])

    def test_helper_signed_hash_is_injected_before_cli_build_with_locked_commands(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            target = root / 'cache'
            artifacts = target / 'aarch64-apple-darwin'
            (artifacts / 'release').mkdir(parents=True)
            helper = code(root / 'signed-helper', b'test-signed-before-hash')
            events = []
            metadata = {'target_directory': str(target), 'packages': [{'name': 'cell_editor_cli', 'version': '0.1.0', 'features': {'run': []}}]}
            def prepare(target_value, profile, *, offline):
                self.assertEqual(target_value, artifacts)
                self.assertEqual(profile, 'release')
                self.assertTrue(offline)
                events.append('helper-signed-and-verified-test-double')
                return helper, package.digest(helper)
            def command(arguments, *, env=None, capture=False):
                if arguments[:2] == ['cargo', 'metadata']:
                    self.assertIn('--locked', arguments)
                    return json.dumps(metadata)
                if arguments[:2] == ['git', 'rev-parse']:
                    return 'a' * 40 + '\n'
                if arguments[:2] in (['git', 'status'], ['git', 'diff'], ['git', 'ls-files']):
                    return ''
                if arguments == ['rustc', '-Vv']:
                    return 'test-only rustc\nhost: aarch64-apple-darwin\n'
                if arguments == ['cargo', '--version']:
                    return 'test-only cargo\n'
                self.assertEqual(arguments[:3], ['cargo', 'build', '--locked'])
                self.assertEqual(events, ['helper-signed-and-verified-test-double'])
                self.assertEqual(env['CELL_FUNCTION_HELPER_SHA256'], package.digest(helper))
                self.assertEqual(env['CARGO_BUILD_TARGET'], 'aarch64-apple-darwin')
                self.assertEqual(arguments[arguments.index('--features') + 1], 'run')
                self.assertIn('--offline', arguments)
                events.append('cli-built-with-original-helper-pin-test-double')
                code(artifacts / 'release/cell_editor_cli', b'test-cli-artifact')
            args = package.parser().parse_args(['--output', str(root / 'Installed'), '--release', '--offline', '--features', 'run', '--target-dir', str(target)])
            binary, original_helper, pin, build = package.build_artifacts(args, 'darwin', command=command, helper_preparer=prepare)
            self.assertEqual(binary, artifacts / 'release/cell_editor_cli')
            self.assertEqual(original_helper, helper)
            self.assertEqual(pin, hashlib.sha256(b'test-signed-before-hash').hexdigest())
            self.assertEqual(build['features']['requested'], ['run'])
            self.assertEqual(events[-1], 'cli-built-with-original-helper-pin-test-double')

    def test_untracked_same_path_content_change_during_build_refuses_deployment(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            target = root / 'cache'
            artifact = target / 'aarch64-apple-darwin/release'
            artifact.mkdir(parents=True)
            source = root / 'new_module.rs'
            source.write_bytes(b'original untracked module')
            helper = code(root / 'signed-helper', b'test-signed-helper')
            metadata = {'target_directory': str(target), 'packages': [{'name': 'cell_editor_cli', 'version': '0.1.0', 'features': {}}]}
            def command(arguments, *, env=None, capture=False):
                if arguments[:2] == ['cargo', 'metadata']:
                    return json.dumps(metadata)
                if arguments[:2] == ['git', 'rev-parse']:
                    return 'a' * 40 + '\n'
                if arguments[:2] == ['git', 'status']:
                    return '?? new_module.rs\n'
                if arguments[:2] == ['git', 'ls-files']:
                    return 'new_module.rs\0'
                if arguments == ['rustc', '-Vv']:
                    return 'test-only rustc\nhost: aarch64-apple-darwin\n'
                if arguments == ['cargo', '--version']:
                    return 'test-only cargo\n'
                self.assertEqual(arguments[:3], ['cargo', 'build', '--locked'])
                source.write_bytes(b'changed untracked module at the same path')
                code(artifact / 'cell_editor_cli', b'test-cli-artifact')
            args = package.parser().parse_args(['--output', str(root / 'Installed'), '--release', '--target-dir', str(target)])
            with self.assertRaisesRegex(package.DeploymentError, 'source HEAD, worktree status or declared input contents changed'):
                package.build_artifacts(args, 'darwin', command=command,
                    helper_preparer=lambda *_, **__: (helper, package.digest(helper)), source_root=root)
            self.assertFalse(args.output.exists())

    def test_source_inventory_hashes_symlink_declaration_without_following_target(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            (root / 'module.rs').write_bytes(b'static source')
            (root / 'link').symlink_to('/unavailable/external/source')
            command = lambda *_, **__: 'module.rs\0link\0'
            first = package.source_inputs(command, source_root=root)
            (root / 'link').unlink()
            (root / 'link').symlink_to('/different/external/source')
            second = package.source_inputs(command, source_root=root)
            self.assertNotEqual(first['source_inputs_sha256'], second['source_inputs_sha256'])
            self.assertEqual(first['source_input_files'], 2)

    def test_cargo_target_cannot_modify_a_previous_installation_before_update_validation(self):
        with temporary_directory() as temporary:
            root = Path(temporary)
            output = root / 'Installed'
            for target in (output, output / 'cache', root):
                with self.subTest(target=target), self.assertRaises(package.DeploymentError):
                    package.independent_build_target(output, target)
            package.independent_build_target(output, root / 'separate-cache')

    def test_unsupported_platform_refuses_without_tool_execution(self):
        for platform in ('win32', 'freebsd', 'wasm32'):
            with self.subTest(platform=platform), self.assertRaises(package.DeploymentError):
                package.platform_name(platform)


if __name__ == '__main__':
    unittest.main()
