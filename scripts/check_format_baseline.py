#!/usr/bin/env python3
"""Check the current Cell envelope registry against its declared owners and generated Rust inventory.

This checks declarations, required headers, validators/constants, and coverage. Explicit Python
fixed-role owners have a narrow producer-literal check, not general Python discovery. The Rust codec
regressions prove rejection/roundtrip behavior; source inspection alone is not runtime evidence.
"""
from __future__ import annotations
import argparse
import ast
import json
import re
import subprocess
import tempfile
from functools import lru_cache
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REGISTRY = ROOT / 'docs/architecture/format-baseline-registry.json'
STRUCT = re.compile(r'\bstruct\s+(\w+)[^{;]*\{([^}]+)', re.S)
VERSION_FIELD = re.compile(r'\b(?:schema_version|schema|format_version|version|protocol)\s*:\s*u(?:8|16|32|64)\b')

P3_WAL_FAMILY = "cell.project.history.wal_frame"
P3_CODEC_OWNER = "project/src/history_objects.rs"
REFERENCE_HEAD_FAMILY = 'cell.project.reference.head'
REFERENCE_HEAD_SOURCE = 'project/src/reference_format/schema.rs'
REFERENCE_HEAD_CREATION = 'project/src/reference_format/runtime.rs'
REFERENCE_HEAD_PUBLICATION = 'project/src/reference_format/publication.rs'
REFERENCE_HEAD_RETENTION = 'project/src/reference_format/retention.rs'

# Initial 1.0 has no previous Cell document schema to negotiate or migrate.
# Match syntax identifiers, never historical comments, test fixtures or strings.
INITIAL_BASELINE_FORBIDDEN_IDENTIFIERS = frozenset({
    'PROJECT_CAPABILITY_FORMAT_VERSION', 'UI_AUTHOR_DELTA_CAPABILITY',
    'FUTURE_HISTORY_CAPABILITY', 'FUTURE_WAL_CAPABILITY',
    'validate_envelope_capabilities',
    'ProjectMigrationDomainRegistry', 'MigrationJournalV2',
    'MigrationJournalAdmission', 'FormatMigrationInput', 'FormatMigrationAction',
    'FORMAT_MIGRATION_RESULT_SCHEMA', 'ProjectFormat',
    'MigrateFormat', 'RecoverFormat', 'Migrated',
    'required_capabilities_for_delta', 'format_closed', 'format_closed_inner',
    'migrate_envelope_session', 'migration_domain_validation',
    'configure_product_migration_provider', 'apply_format_agent_evidence',
})


@lru_cache(maxsize=4096)
def initial_baseline_source_errors(source, owner):
    """Reject known removed compatibility entrypoints; not a data-flow proof."""
    errors = []
    try:
        identifiers = {value.removeprefix('r#') for kind, value, *_ in
                       _rust_tokens(production_rust_source(source)) if kind == 'identifier'}
    except ValueError as error:
        return [f'{owner}: initial baseline source scan failed closed: {error}']
    forbidden = {name for name in identifiers if name in INITIAL_BASELINE_FORBIDDEN_IDENTIFIERS
                 or name.startswith('ProjectFormatMigration')
                 or 'format_migration' in name or 'migration_admission' in name}
    # Runtime-package Host requirements are an independent execution contract.
    # Only the removed project-envelope field is forbidden by this baseline.
    if owner.startswith('project/src/') or owner in {
            'db/src/project_layout.rs', 'db/src/resource_repository.rs'}:
        forbidden |= identifiers.intersection({'required_capabilities'})
    for name in sorted(forbidden):
        errors.append(f'{owner}: initial 1.0 baseline forbids compatibility entrypoint {name}')
    return errors


def registry_version_policy(row):
    """The reset 1.0 baseline has one reviewed HEAD-only reader protocol exception."""
    version = row.get('schema_version')
    if row['schema_id'] == REFERENCE_HEAD_FAMILY:
        profiles = row.get('reader_profiles')
        return (type(version) is int and version == 1
                and isinstance(profiles, list)
                and all(isinstance(profile, dict) and type(profile.get('version')) is int for profile in profiles)
                and profiles == [{'version': 1, 'reader_protocol': 'packed_v1'}]
                and all(row.get(key) == value for key, value in {
                    'owner': REFERENCE_HEAD_SOURCE, 'type': 'Head', 'version_field': 'version',
                    'identity_field': None, 'identity_mode': 'fixed_role',
                    'version_constant': 'HEAD_COLLECTION_VERSION', 'constant_source': REFERENCE_HEAD_SOURCE,
                    'codec_sources': [REFERENCE_HEAD_CREATION, REFERENCE_HEAD_PUBLICATION, REFERENCE_HEAD_RETENTION],
                }.items())
                and row.get('status') != 'retired'
                and not any(key in row for key in ('supported_versions', 'capability_sets', 'default_write_version')))
    document_envelopes = {
        'cell-document-project': 'db/src/project_layout.rs',
        'cell.document-project.head': 'project/src/document_storage_control.rs',
    }
    if row['schema_id'] in document_envelopes:
        if (row.get('owner') != document_envelopes[row['schema_id']]
                or row.get('version_constant') != 'DOCUMENT_STORAGE_VERSION'
                or row.get('constant_source') != 'db/src/document_storage.rs'):
            return False
        expected_version = 2
    else:
        expected_version = 1
    if type(version) is not int or version != expected_version:
        return False
    if 'reader_profiles' in row:
        return False
    if row.get('status') == 'retired' or any(marker in row['schema_id'] for marker in
                                           ('format_migration', 'ui_author_delta_migration')):
        return False
    if row['schema_id'] == 'cell-packed-project' and any(row.get(k) != v for k, v in {
            'owner': 'db/src/project_layout.rs', 'type': 'ProjectBootstrap',
            'version_constant': 'PROJECT_FORMAT_VERSION', 'constant_source': 'db/src/project_layout.rs'}.items()):
        return False
    if row['schema_id'] == P3_WAL_FAMILY:
        if (row.get('owner') != P3_CODEC_OWNER or row.get('type') != 'WalFrameV2'
                or row.get('version_constant') != 'WAL_SCHEMA_VERSION'
                or row.get('constant_source') != P3_CODEC_OWNER
                or row.get('wire_role') != 'wal_frame' or not row.get('nested_header')):
            return False
    if row['schema_id'] == 'cell.semantic_diff':
        if (row.get('owner') != 'semantics/src/action.rs' or row.get('type') is not None
                or row.get('version_constant') != 'SEMANTIC_DIFF_SCHEMA_VERSION'
                or row.get('constant_source') != 'semantics/src/lib.rs'
                or row.get('identity_source') != 'semantics/src/lib.rs'):
            return False
    return not any(key in row for key in ('supported_versions', 'capability_sets', 'default_write_version'))


def _rust_tokens(text):
    """Small lexical scanner; comments/literals cannot change item delimiters."""
    raw_string = re.compile(r'(?:br|cr|r)(#{0,255})"')
    character = re.compile(r"'(?:\\(?:u\{[0-9A-Fa-f_]+\}|x[0-9A-Fa-f]{2}|.)|[^'\\\n])'")
    tokens = []
    i = 0
    while i < len(text):
        start = i
        if text[i].isspace():
            i += 1
            continue
        if text.startswith('//', i):
            end = text.find('\n', i)
            i = len(text) if end < 0 else end
            continue
        if text.startswith('/*', i):
            depth = 1
            i += 2
            while i < len(text) and depth:
                if text.startswith('/*', i):
                    depth += 1
                    i += 2
                elif text.startswith('*/', i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
            if depth:
                raise ValueError('unterminated Rust block comment')
            continue
        raw = raw_string.match(text, i) if text[i] in 'rbc' else None
        if raw:
            close = '"' + raw[1]
            end = text.find(close, raw.end())
            if end < 0:
                raise ValueError('unterminated Rust raw string')
            i = end + len(close)
            tokens.append(('literal', text[start:i], start, i))
            continue
        if text[i] == '"':
            i += 1
            while i < len(text):
                if text[i] == '\\':
                    i += 2
                elif text[i] == '"':
                    i += 1
                    break
                else:
                    i += 1
            else:
                raise ValueError('unterminated Rust string')
            tokens.append(('literal', text[start:i], start, i))
            continue
        if text[i] == "'":
            char = character.match(text, i)
            if char:
                i = char.end()
                tokens.append(('literal', text[start:i], start, i))
                continue
            # A lifetime retains its apostrophe and identifier, never a quoted body.
            i += 1
            while i < len(text) and (text[i].isalnum() or text[i] == '_'):
                i += 1
            tokens.append(('lifetime', text[start:i], start, i))
            continue
        if text[i].isalpha() or text[i] == '_':
            i += 1
            if text[start:i] == 'r' and text[i:i + 1] == '#':
                i += 1
            while i < len(text) and (text[i].isalnum() or text[i] == '_'):
                i += 1
            tokens.append(('identifier', text[start:i], start, i))
            continue
        i += 1
        tokens.append(('punctuation', text[start:i], start, i))
    return tokens


def _rust_groups(tokens):
    """Pair only syntax delimiters, not delimiter characters inside literals."""
    pairs, stack = {}, []
    closing = {')': '(', ']': '[', '}': '{'}
    for i, token in enumerate(tokens):
        if token[0] != 'punctuation':
            continue
        value = token[1]
        if value in ('(', '[', '{'):
            stack.append(i)
        elif value in closing:
            if not stack or tokens[stack[-1]][1] != closing[value]:
                raise ValueError('mismatched Rust item delimiter')
            opening = stack.pop()
            pairs[opening] = i
            pairs[i] = opening
    if stack:
        raise ValueError('unclosed Rust item delimiter')
    return pairs


def _cfg_can_match_without_test(tokens):
    """Unknown cfgs stay visible; false is proof of a test-only condition."""
    at = 0
    def parse():
        nonlocal at
        if at >= len(tokens) or tokens[at][0] != 'identifier':
            raise ValueError('unsupported cfg predicate')
        name = tokens[at][1]
        at += 1
        if at < len(tokens) and tokens[at][1] == '=':
            at += 1
            if at >= len(tokens) or tokens[at][0] != 'literal':
                raise ValueError('unsupported cfg value')
            at += 1
            return (True, True)
        if at < len(tokens) and tokens[at][1] == '(':
            at += 1
            values = []
            while at < len(tokens) and tokens[at][1] != ')':
                values.append(parse())
                if at < len(tokens) and tokens[at][1] == ',':
                    at += 1
                elif at >= len(tokens) or tokens[at][1] != ')':
                    raise ValueError('unsupported cfg arguments')
            if at >= len(tokens):
                raise ValueError('unclosed cfg predicate')
            at += 1
            if name == 'all':
                return (any(v[0] for v in values), all(v[1] for v in values))
            if name == 'any':
                return (all(v[0] for v in values), any(v[1] for v in values))
            if name == 'not' and len(values) == 1:
                return (values[0][1], values[0][0])
            return (True, True)
        return (True, False) if name == 'test' else (True, True)
    try:
        possible = parse()
        return possible[1] if at == len(tokens) else True
    except ValueError:
        return True


def _test_only_attribute(tokens):
    if len(tokens) < 3 or tokens[0][1] != 'cfg' or tokens[1][1] != '(' or tokens[-1][1] != ')':
        return False  # cfg_attr/custom attributes are not a test-only proof.
    return not _cfg_can_match_without_test(tokens[2:-1])


def _rust_angle_end(tokens, start, groups):
    """Const-generic braces are header groups, not the following function body."""
    depth, at = 1, start + 1
    while at < len(tokens):
        value = tokens[at][1]
        if tokens[at][0] == 'punctuation' and value in ('(', '[', '{'):
            at = groups[at] + 1
            continue
        if tokens[at][0] == 'punctuation' and value == '<':
            depth += 1
        elif tokens[at][0] == 'punctuation' and value == '>' and tokens[at - 1][1] != '-':
            depth -= 1
            if depth == 0:
                return at
        at += 1
    raise ValueError('unclosed Rust generic header')


def _rust_item_end(tokens, start, groups):
    at = start
    if at >= len(tokens):
        return None
    if tokens[at][1] == 'pub':
        at += 1
        if at < len(tokens) and tokens[at][1] == '(':
            at = groups[at] + 1
    while at < len(tokens) and tokens[at][1] in ('async', 'unsafe', 'default'):
        at += 1
    if at < len(tokens) and tokens[at][1] == 'const' and tokens[at + 1:at + 2] and tokens[at + 1][1] in ('fn', 'unsafe'):
        at += 1
        if tokens[at][1] == 'unsafe':
            at += 1
    if at < len(tokens) and tokens[at][1] == 'extern':
        at += 1
        if at < len(tokens) and tokens[at][0] == 'literal':
            at += 1
        if at < len(tokens) and tokens[at][1] == '{':
            return groups[at]
    if at >= len(tokens):
        return None
    kind = tokens[at][1]
    braced = {'fn', 'mod', 'impl', 'trait', 'struct', 'enum', 'union', 'macro_rules'}
    semicolon = {'static', 'const', 'type', 'use'}
    if kind not in braced | semicolon:
        # A field/parameter/expression is not an item. Leave it visible rather
        # than guessing a span that might swallow its production siblings.
        return None
    while at < len(tokens):
        token = tokens[at]
        value = token[1]
        if token[0] != 'punctuation':
            at += 1
            continue
        if value == '<' and kind in braced:
            at = _rust_angle_end(tokens, at, groups) + 1
        elif value in ('(', '['):
            at = groups[at] + 1
        elif value == '{':
            end = groups[at]
            if kind in braced:
                return end + 1 if tokens[end + 1:end + 2] and tokens[end + 1][1] == ';' else end
            at = end + 1  # static/const initializer or use tree still needs ';'.
        elif value == ';':
            return at
        elif value in (')', ']', '}'):
            return None
        else:
            at += 1
    return None


@lru_cache(maxsize=1024)
def production_rust_source(text):
    """Erase only proven test-only item/scope ranges; preserve source positions."""
    tokens = _rust_tokens(text)
    groups = _rust_groups(tokens)
    output = list(text)
    stack = []
    def erase(start, end):
        for at in range(start, end):
            if text[at] != '\n':
                output[at] = ' '
    def inner_prefix(start, end):
        at = start
        while at < end:
            if [t[1] for t in tokens[at:at + 3]] != ['#', '!', '[']:
                return False
            at = groups[at + 2] + 1
        return at == end
    at = 0
    while at < len(tokens):
        if tokens[at][1] == '#' and tokens[at + 1:at + 2]:
            inner = tokens[at + 1][1] == '!'
            bracket = at + (2 if inner else 1)
            if tokens[bracket:bracket + 1] and tokens[bracket][1] == '[':
                end = groups[bracket]
                test_only = _test_only_attribute(tokens[bracket + 1:end])
                if inner:
                    scope = stack[-1] if stack else None
                    beginning = scope + 1 if scope is not None else 0
                    if test_only and (scope is None or tokens[scope][1] == '{') and inner_prefix(beginning, at):
                        if scope is None:
                            erase(0, len(text))
                            break
                        finish = groups[scope]
                        erase(tokens[scope][2], tokens[finish][3])
                        stack.pop()
                        at = finish + 1
                        continue
                    at = end + 1
                    continue
                beginning = at
                after = end + 1
                while [t[1] for t in tokens[after:after + 2]] == ['#', '[']:
                    finish = groups[after + 1]
                    test_only |= _test_only_attribute(tokens[after + 2:finish])
                    after = finish + 1
                # Attributes within ()/[] can decorate typed parameters/fields.
                # Their comma boundaries are not standalone Rust item boundaries.
                item_end = _rust_item_end(tokens, after, groups) if test_only and (not stack or tokens[stack[-1]][1] == '{') else None
                if item_end is not None:
                    erase(tokens[beginning][2], tokens[item_end][3])
                    at = item_end + 1
                else:
                    at = after
                continue
        if tokens[at][0] == 'punctuation':
            if tokens[at][1] in ('(', '[', '{'):
                stack.append(at)
            elif tokens[at][1] in (')', ']', '}'):
                if stack:
                    stack.pop()
        at += 1
    return ''.join(output)


def _rust_function_spans(text):
    """Actual named-function bodies; nested item headers are not body scopes."""
    tokens = _rust_tokens(text)
    groups = _rust_groups(tokens)
    spans = []
    for start, token in enumerate(tokens):
        if (token[:2] != ('identifier', 'fn') or start + 1 >= len(tokens)
                or tokens[start + 1][0] != 'identifier'):
            continue  # fn pointers have no name and cannot acquire a body.
        name = tokens[start + 1][1]
        at = start + 2
        if at < len(tokens) and tokens[at][1] == '<':
            at = _rust_angle_end(tokens, at, groups) + 1
        if at >= len(tokens) or tokens[at][1] != '(':
            continue
        at = groups[at] + 1
        while at < len(tokens):
            kind, value, beginning, _ = tokens[at]
            if kind != 'punctuation':
                at += 1
            elif value == '<':
                at = _rust_angle_end(tokens, at, groups) + 1
            elif value in ('(', '['):
                at = groups[at] + 1
            elif value == '{':
                spans.append((beginning, tokens[groups[at]][3], name))
                break
            elif value in (';', ')', ']', '}'):
                break  # Trait/extern declarations have no function body.
            else:
                at += 1
    return spans


def serialization_calls(text):
    if not re.search(r'\b(?:serde_json|ron)::', text):
        return {}
    text = production_rust_source(text)
    functions = _rust_function_spans(text)
    observed = {}
    for match in re.finditer(r'\b(serde_json|ron)::(from_slice|from_str|from_value|to_vec|to_vec_pretty|to_string|to_string_pretty|to_value|to_writer|to_writer_pretty)\b', text):
        containing = [span for span in functions if span[0] < match.start() < span[1]]
        function = max(containing, key=lambda span: span[0])[2] if containing else '<module>'
        key = (function, match[1] + '::' + match[2])
        observed[key] = observed.get(key, 0) + 1
    return observed

def versioned_structs(source):
    """Inventory all production version headers, including fixed-role envelopes and DTOs.

    A wire identity without a version remains a candidate, so dropping a version field
    cannot make an envelope disappear from coverage. Internal versioned DTOs require an
    explicit non-envelope review rather than a marker field to classify them.
    """
    source = production_rust_source(source)
    return {
        match[1]: match[2] for match in STRUCT.finditer(source)
        if VERSION_FIELD.search(match[2]) or re.search(r'\bschema_id\s*:\s*String\b', match[2])
    }


def current_structs(path: Path):
    return versioned_structs(path.read_text())


def all_production_types(source):
    """Named production struct/enum declarations, including unversioned wrappers.

    This complements (and does not replace) the existing direct-header inventory.
    Token delimiter pairs avoid stopping at a variant/field's inner braces.
    """
    source = production_rust_source(source)
    tokens = _rust_tokens(source)
    groups = _rust_groups(tokens)
    found = {}
    for at, token in enumerate(tokens):
        if token[0] != 'identifier' or token[1] not in ('struct', 'enum'):
            continue
        if at + 1 >= len(tokens) or tokens[at + 1][0] != 'identifier':
            continue  # e.g. a macro metavariable, not a concrete declaration
        name = tokens[at + 1][1]
        body_at = at + 2
        while body_at < len(tokens):
            value = tokens[body_at][1]
            if value == '<':
                body_at = _rust_angle_end(tokens, body_at, groups) + 1
            elif value == '{':
                break
            elif value in ('(', ';', '='):
                body_at = len(tokens)  # tuple/unit declaration, not a header
            else:
                body_at += 1
        if body_at >= len(tokens):
            continue
        first = at
        before = at - 1
        if before >= 0 and tokens[before][1] == ')':
            before = groups[before] - 1  # restricted pub visibility
        if before >= 0 and tokens[before][1] == 'pub':
            first = before
            before -= 1
        while before >= 0 and tokens[before][1] == ']':
            opening = groups[before]
            if opening == 0 or tokens[opening - 1][1] != '#':
                break
            first = opening - 1
            before = first - 1
        record = dict(kind=token[1], body=source[tokens[body_at][3]:tokens[groups[body_at]][2]],
                      attributes=source[tokens[first][2]:token[2]])
        # Duplicate concrete names need manual disambiguation; never silently
        # choose one for this narrow nested-header declaration check.
        if name in found:
            found[name] = None
        else:
            found[name] = record
    return found


def _syntax_words(source):
    """Comments/literals cannot fabricate macro/role binding presence."""
    words = ' '.join(value if kind != 'literal' else '__literal__'
                     for kind, value, _, _ in _rust_tokens(production_rust_source(source)))
    return words.replace(': :', '::').replace('- >', '->').replace('= >', '=>')


def exact_serde_attribute(attributes, name, literal):
    """One actual attribute with an exact string literal; comments/strings cannot substitute."""
    tokens = _rust_tokens(attributes)
    groups = _rust_groups(tokens)
    matches = []
    at = 0
    while at + 1 < len(tokens):
        if tokens[at][1] == '#' and tokens[at + 1][1] == '[':
            end = groups[at + 1]
            content = tokens[at + 2:end]
            if content and content[0][1] == 'serde' and any(
                    token[0] == 'identifier' and token[1] == name for token in content):
                matches.append(content)
            at = end + 1
        else:
            at += 1
    expected = ['serde', '(', name, '=', json.dumps(literal), ')']
    return (len(matches) == 1 and [token[1] for token in matches[0]] == expected
            and matches[0][4][0] == 'literal')


def nested_header_errors(source, row):
    """Conservative declaration presence checks, not Rust type/data-flow proof."""
    errors = []
    def require(condition, message):
        if not condition: errors.append(message)
    nested = row.get('nested_header')
    fields = {'field', 'type', 'version_field', 'role_field', 'role_type', 'role_variant', 'binding_macro'}
    if not isinstance(nested, dict) or set(nested) != fields or not all(
            isinstance(v, str) and re.fullmatch(r'[A-Za-z_]\w*', v) for v in nested.values()):
        return ['invalid nested_header declaration']
    require(isinstance(row.get('type'), str) and bool(row.get('type')), 'nested envelope requires actual top-level type')
    require(row.get('identity_mode') == 'fixed_role' and row.get('identity_field') is None,
            'nested role family must use fixed_role without a fabricated wire identity')
    require(row.get('version_field') == nested['field'] + '.' + nested['version_field'], 'nested version path drift')
    types = all_production_types(source)
    top = types.get(row.get('type'))
    header = types.get(nested['type'])
    role = types.get(nested['role_type'])
    def mandatory(record, name, wire_type):
        if record is None or record['kind'] != 'struct':
            return False
        forbidden = r'\b(?:default|skip|skip_deserializing|flatten|rename|rename_all|alias)\b'
        if re.search(r'#\[\s*serde\([^]]*' + forbidden, record['attributes']):
            return False
        # Inspect an actual field token, not a comment/string containing its name.
        tokens = _rust_tokens(record['body'])
        groups = _rust_groups(tokens)
        at = 0
        while at < len(tokens):
            attrs = []
            while at + 1 < len(tokens) and tokens[at][1] == '#' and tokens[at + 1][1] == '[':
                end = groups[at + 1]
                attrs.extend(tokens[at:end + 1])
                at = end + 1
            if at < len(tokens) and tokens[at][1] == 'pub':
                at += 1
                if at < len(tokens) and tokens[at][1] == '(':
                    at = groups[at] + 1
            if at + 2 < len(tokens) and tokens[at][0] == 'identifier' and tokens[at + 1][1] == ':':
                if tokens[at][1] == name:
                    attr_words = ' '.join(t[1] for t in attrs)
                    return (tokens[at + 2][1] == wire_type
                            and tokens[at + 2][0] == 'identifier'
                            and (at + 3 == len(tokens) or tokens[at + 3][1] == ',')
                            and re.search(forbidden, attr_words) is None)
            # Skip the rest of this field, with attributes/type groups intact.
            while at < len(tokens) and tokens[at][1] != ',':
                if tokens[at][1] in ('(', '[', '{'):
                    at = groups[at] + 1
                else:
                    at += 1
            at += 1
        return False
    require(mandatory(top, nested['field'], nested['type']), 'missing mandatory top-level nested header/type or Serde default/skip')
    require(mandatory(header, nested['version_field'], 'u32'), 'nested version must be mandatory u32 without Serde default/skip')
    require(mandatory(header, nested['role_field'], nested['role_type']), 'nested role must be mandatory typed role without Serde default/skip')
    variant = nested['role_variant']
    wire_role = re.sub(r'(?<!^)(?=[A-Z])', '_', variant).lower()
    require(row.get('wire_role') == wire_role, 'nested wire role spelling drift')
    require(role is not None and role['kind'] == 'enum'
            and re.search(r'\b' + re.escape(variant) + r'\s*,', _syntax_words(role['body'])) is not None
            and exact_serde_attribute(role['attributes'], 'rename_all', 'snake_case')
            and re.search(r'\bserde\s*\([^)]*\b(?:rename|rename_all|alias)\b', role['body']) is None,
            'nested typed role enum/variant/snake_case mapping missing')
    words = _syntax_words(source)
    binding = (r'\b' + re.escape(nested['binding_macro']) + r'\s*!\s*\(\s*'
               + re.escape(str(row.get('type'))) + r'\s*,\s*' + re.escape(variant) + r'\s*,')
    require(len(re.findall(binding, words)) == 1, 'missing or duplicate exact top-level role macro binding')
    # The actual macro must bind the trait role and validate that role. This is
    # deliberately presence-only; the independent codec cases prove behavior.
    macro = re.escape(nested['binding_macro'])
    require(re.search(r'\bmacro_rules\s*!\s*' + macro + r'\b', words) is not None
            and re.search(r'const\s+ROLE\s*:\s*' + re.escape(nested['role_type'])
                          + r'\s*=\s*' + re.escape(nested['role_type']) + r'\s*::\s*\$\s*role\s*;', words) is not None
            and re.search(r'self\s*\.\s*' + re.escape(nested['field'])
                          + r'\s*\.\s*validate\s*\(\s*Self\s*::\s*ROLE\s*\)', words) is not None,
            'nested role trait/validation macro presence missing')
    if row.get('owner') == P3_CODEC_OWNER:
        require(re.search(r'pub\s+const\s+fn\s+schema_version\s*\(\s*self\s*\)\s*->\s*u32\s*\{\s*match\s+self\s*\{\s*Self\s*::\s*WalFrame\s*=>\s*WAL_SCHEMA_VERSION\s*,\s*_\s*=>\s*OBJECT_SCHEMA_VERSION\s*,?\s*\}', words) is not None,
                'P3 role version dispatch drift')
        require(row.get('version_constant') == ('WAL_SCHEMA_VERSION' if variant == 'WalFrame' else 'OBJECT_SCHEMA_VERSION'),
                'P3 role version constant drift')
    return errors



# Explicit new family opt-in only; old rows cannot change scanner policy by
# relabeling themselves or naming their sources in a new row's codec closure.
EXPLICIT_PAYLOAD_BINDINGS = {
    'cell.project.history.entry_with_origin': ('project/src/history_payloads/origin.rs', 'EntryWithOriginV1', 'EntryWithOrigin'),
    'cell.project.history.sequence_node': ('project/src/history_payloads/sequence.rs', 'HistorySequenceNodeV1', 'HistorySequenceNode'),
    'cell.project.history.sequence_root': ('project/src/history_payloads/sequence.rs', 'HistorySequenceRootV1', 'HistorySequenceRoot'),
    'cell.project.history.authorization_requirements': ('project/src/history_payloads/auth.rs', 'AuthorizationRequirementsPayloadV1', 'AuthorizationRequirements'),
}


def _explicit_production_source(text):
    """New-mode only: erase the prefix of an already-proven inner-test module.

    The unchanged legacy filter erases an inner cfg(test) module's complete
    brace range, leaving `mod name` tokens. Use that existing positional proof
    to erase the residual item prefix too; never infer test-only from cfg text.
    """
    source=production_rust_source(text);output=list(source)
    tokens=_rust_tokens(text);groups=_rust_groups(tokens)
    for at,token in enumerate(tokens):
        if token[0]!='identifier' or token[1]!='mod' or at+2>=len(tokens):continue
        opening=at+2
        if tokens[opening][1]!='{' or source[tokens[opening][2]:tokens[groups[opening]][3]].strip():continue
        start=at
        if at and tokens[at-1][1]=='pub':start=at-1
        elif at and tokens[at-1][1]==')':
            before=groups[at-1]-1
            if before>=0 and tokens[before][1]=='pub':start=before
        while start>=3 and tokens[start-1][1]==']':
            bracket=groups[start-1]
            if bracket>0 and tokens[bracket-1][1]=='#':start=bracket-1
            else:break
        for pos in range(tokens[start][2],tokens[groups[opening]][3]):
            if source[pos]!='\n':output[pos]=' '
    return ''.join(output)


def _direct_rust_items(text):
    """Concrete items at THIS scope only; never descend into mod/fn/macro bodies."""
    source = _explicit_production_source(text)
    tokens = _rust_tokens(source)
    groups = _rust_groups(tokens)
    items = []
    at = 0
    braced = {'struct', 'enum', 'trait', 'impl', 'fn', 'mod', 'union', 'macro_rules'}
    while at < len(tokens):
        beginning = at
        while tokens[at:at + 2] and [t[1] for t in tokens[at:at + 2]] == ['#', '[']:
            at = groups[at + 1] + 1
        if [t[1] for t in tokens[at:at + 3]] == ['#', '!', '[']:
            at = groups[at + 2] + 1
            continue
        if at >= len(tokens):
            break
        core = at
        if tokens[core][1] == 'pub':
            core += 1
            if tokens[core:core + 1] and tokens[core][1] == '(':
                core = groups[core] + 1
        if tokens[core:core + 1] and tokens[core][1] in ('async', 'unsafe'):
            core += 1
        # Known invocation is opaque: tokens INSIDE it cannot declare a binding.
        if ([t[1] for t in tokens[core + 1:core + 2]] == ['!']
                and tokens[core][1] != 'macro_rules'):
            opening = core + 2
            if opening not in groups:
                raise ValueError('unsupported top-level macro invocation')
            at = groups[opening] + 1
            if tokens[at:at + 1] and tokens[at][1] == ';':
                at += 1
            continue
        end = _rust_item_end(tokens, at, groups)
        if end is None:
            raise ValueError('unsupported direct Rust item: ' + tokens[core][1])
        kind = tokens[core][1]
        body_at = None
        pos = core + 1
        while kind in braced and pos <= end:
            value = tokens[pos][1]
            if value == '<':
                pos = _rust_angle_end(tokens, pos, groups) + 1
            elif value in ('(', '['):
                pos = groups[pos] + 1
            elif value == '{':
                body_at = pos
                break
            else:
                pos += 1
        stop = body_at if body_at is not None else end + 1
        head = tokens[core:stop]
        body = '' if body_at is None else source[tokens[body_at][3]:tokens[groups[body_at]][2]]
        items.append(dict(kind=kind, head=head, body=body, braced=body_at is not None,
                          attributes=source[tokens[beginning][2]:tokens[at][2]],
                          name=(head[1][1] if kind in {'struct','enum','trait','fn','const','mod'} and len(head) > 1 else None)))
        at = end + 1
    return items


def _token_values(tokens):
    return [t[1] for t in tokens]


def _marker_attribute(attributes, marker):
    tokens = _rust_tokens(attributes)
    groups = _rust_groups(tokens)
    count = 0
    at = 0
    while at < len(tokens):
        if _token_values(tokens[at:at + 2]) == ['#', '[']:
            end = groups[at + 1]
            if _token_values(tokens[at + 2:end]) == ['serde', '(', marker, ')']:
                count += 1
            at = end + 1
        else:
            at += 1
    return count == 1



def _strict_serde_declaration(attributes, expected_serde):
    """Actual derives and the one reviewed Serde container shape, not doc text."""
    tokens=_rust_tokens(attributes);groups=_rust_groups(tokens);at=0;serdes=[];derived=set()
    while at<len(tokens):
        if _token_values(tokens[at:at+2])==['#','[']:
            end=groups[at+1];content=tokens[at+2:end]
            if content and content[0][1]=='serde':serdes.append(_token_values(content))
            if content and content[0][1]=='derive':
                derived.update(t[1] for t in content[1:] if t[0]=='identifier')
            at=end+1
        else:at+=1
    return serdes==[expected_serde] and {'Serialize','Deserialize'}<=derived

def _mandatory_direct_field(record, name, wire_type):
    if record is None or record['kind'] != 'struct':
        return False
    forbidden_container = {'default','skip','skip_serializing','skip_deserializing','flatten','rename','rename_all','alias','with','serialize_with','deserialize_with'}
    attrs_tokens = _rust_tokens(record['attributes'])
    attrs_groups = _rust_groups(attrs_tokens)
    ai = 0
    while ai < len(attrs_tokens):
        if _token_values(attrs_tokens[ai:ai+3]) == ['#','[','serde']:
            end = attrs_groups[ai+1]
            if any(t[0]=='identifier' and t[1] in forbidden_container for t in attrs_tokens[ai+3:end]):
                return False
            ai = end+1
        else: ai += 1
    tokens = _rust_tokens(record['body'])
    groups = _rust_groups(tokens)
    matches = []
    at = 0
    while at < len(tokens):
        attrs = []
        while _token_values(tokens[at:at + 2]) == ['#', '[']:
            end = groups[at + 1]
            attrs += tokens[at:end + 1]
            at = end + 1
        if tokens[at:at + 1] and tokens[at][1] == 'pub':
            at += 1
            if tokens[at:at + 1] and tokens[at][1] == '(':
                at = groups[at] + 1
        start = at
        while at < len(tokens) and tokens[at][1] != ',':
            if tokens[at][1] in ('(', '[', '{'):
                at = groups[at] + 1
            elif tokens[at][1] == '<':
                at = _rust_angle_end(tokens, at, groups) + 1
            else:
                at += 1
        field = tokens[start:at]
        if _token_values(field[:2]) == [name, ':']:
            forbidden = {'default','skip','skip_serializing','skip_serializing_if','skip_deserializing',
                         'flatten','rename','rename_all','alias','with','serialize_with','deserialize_with','cfg','cfg_attr'}
            matches.append(_token_values(field) == [name, ':', wire_type]
                           and not any(t[0] == 'identifier' and t[1] in forbidden for t in attrs))
        at += 1
    return matches == [True]


def _direct_calls(body, name):
    """Calls at statement scope, not in a closure/function/macro/conditional body."""
    tokens = _rust_tokens(body)
    groups = _rust_groups(tokens)
    found = []
    at = 0
    while at < len(tokens):
        if tokens[at][1] in ('{','(','['):
            at = groups[at] + 1
            continue
        if (tokens[at][0] == 'identifier' and tokens[at][1] == name
                and tokens[at + 1:at + 2] and tokens[at + 1][1] == '('):
            stop = groups[at + 1]
            found.append((tokens[at + 2:stop], tokens[stop + 1:]))
            at = stop + 1
        else:
            at += 1
    return found


def explicit_header_binding_errors(root, row):
    """Narrow cross-file declaration binding, NOT Rust name/type/data-flow proof."""
    b = row.get('explicit_header_binding')
    fields = {'mode','field','type','header_source','version_field','role_field','role_type','role_source',
              'role_variant','trait','trait_source','impl_source','validate_method'}
    if not isinstance(b, dict) or set(b) != fields or b.get('mode') != 'explicit_trait':
        return ['invalid explicit_header_binding shape/mode']
    paths = ['header_source','role_source','trait_source','impl_source']
    names = fields - set(paths) - {'mode'}
    if not all(isinstance(b[k], str) and re.fullmatch(r'[A-Za-z_]\w*', b[k]) for k in names):
        return ['invalid explicit binding identifier']
    errors = []
    def require(condition, message):
        if not condition: errors.append(message)
    policy=EXPLICIT_PAYLOAD_BINDINGS.get(row.get('schema_id'))
    require(policy == (row.get('owner'),row.get('type'),b['role_variant']), 'explicit mode is restricted to the four reviewed new payload families/owners')
    require(b['header_source']=='project/src/history_payloads.rs' and b['type']=='PayloadHeaderV1'
            and b['role_type']=='PayloadRoleV1' and b['trait']=='PayloadObjectV1'
            and b['validate_method']=='validate_local' and row.get('version_constant')=='PAYLOAD_SCHEMA_VERSION',
            'explicit payload parent/header/role/trait/constant policy drift')
    require(row.get('nested_header') is None, 'explicit and legacy macro bindings cannot be combined')
    require(isinstance(row.get('type'), str) and bool(re.fullmatch(r'[A-Za-z_]\w*', row['type'])), 'explicit envelope type missing')
    require(row.get('identity_field') is None and row.get('identity_mode') == 'fixed_role', 'explicit family must not fabricate a schema_id wire field')
    require(row.get('version_field') == b['field'] + '.' + b['version_field'], 'explicit header version path drift')
    require(row.get('status') == 'codec_only_unwired', 'explicit payload binding is codec-only/unwired')
    require(b['impl_source'] == row.get('owner'), 'trait impl must be in declared envelope owner')
    require(b['header_source'] == b['role_source'] == b['trait_source'] == row.get('constant_source'), 'explicit shared parent source mismatch')
    sources = {}
    for rel in {row.get('owner'), *[b[k] for k in paths]}:
        if not isinstance(rel, str) or Path(rel).is_absolute() or '..' in Path(rel).parts or not rel.endswith('.rs'):
            errors.append('invalid explicit Rust source path'); continue
        path = root / rel
        try:
            path.resolve().relative_to(root.resolve())
            sources[rel] = _direct_rust_items(path.read_text())
        except (OSError, ValueError, IndexError, KeyError) as error:
            errors.append('missing/invalid explicit source ' + rel + ': ' + str(error))
    if errors:
        return errors
    def one(rel, kind, name):
        matches = [item for item in sources[rel] if item['kind'] == kind and item['name'] == name]
        return matches[0] if len(matches) == 1 else None
    def inherent(rel, typ):
        matches = [item for item in sources[rel] if _token_values(item['head']) == ['impl', typ]]
        return matches[0] if len(matches) == 1 else None
    parent = Path(b['header_source'])
    require(parent.with_suffix('') / Path(row['owner']).name == Path(row['owner']), 'owner is not the declared parent module child')
    module = one(b['header_source'], 'mod', Path(row['owner']).stem)
    require(module is not None and not module['braced']
            and not any(t[0]=='identifier' and t[1]=='path' for t in _rust_tokens(module['attributes'])),
            'shared parent does not declare exact default-path external owner module')
    top = one(row['owner'], 'struct', row['type'])
    header = one(b['header_source'], 'struct', b['type'])
    role = one(b['role_source'], 'enum', b['role_type'])
    require(top is not None and _strict_serde_declaration(top['attributes'], ['serde','(','deny_unknown_fields',')']), 'missing real top-level strict envelope declaration/attribute')
    require(header is not None and _strict_serde_declaration(header['attributes'], ['serde','(','deny_unknown_fields',')']), 'missing real strict header declaration/attribute')
    require(_mandatory_direct_field(top,b['field'],b['type']), 'missing mandatory direct envelope header or field default/skip')
    require(_mandatory_direct_field(header,b['version_field'],'u32'), 'missing mandatory header u32 version or field default/skip')
    require(_mandatory_direct_field(header,'project','ProjectId'), 'missing mandatory typed header project owner or field default/skip')
    require(_mandatory_direct_field(header,b['role_field'],b['role_type']), 'missing mandatory typed header role or field default/skip')
    variant = b['role_variant']
    require(row.get('wire_role') == re.sub(r'(?<!^)(?=[A-Z])', '_', variant).lower(), 'explicit wire role spelling drift')
    if role is None:
        errors.append('missing unique real top-level role enum')
    else:
        require(_strict_serde_declaration(role['attributes'], ['serde','(','rename_all','=','"snake_case"',')']), 'actual closed role derives/rename_all snake_case missing')
        role_tokens = _rust_tokens(role['body'])
        require(all(t[0] == 'identifier' or t[1] == ',' for t in role_tokens), 'role enum must have direct unmapped unit variants')
        require(sum(t[0] == 'identifier' and t[1] == variant for t in role_tokens) == 1, 'missing/duplicate direct role variant')
    const = one(b['header_source'],'const',row.get('version_constant'))
    require(const is not None and _token_values(const['head']) == ['const',row.get('version_constant'),':','u32','=',str(row['schema_version']),';'], 'actual parent version constant missing or drifted')
    trait = one(b['trait_source'],'trait',b['trait'])
    trait_members = [] if trait is None else _direct_rust_items(trait['body'])
    role_members = [x for x in trait_members if x['kind']=='const' and x['name']=='ROLE']
    require(len(role_members)==1 and _token_values(role_members[0]['head'])==['const','ROLE',':',b['role_type'],';'], 'actual trait ROLE declaration missing')
    impls = [x for x in sources[b['impl_source']] if x['kind']=='impl' and _token_values(x['head'])==['impl',b['trait'],'for',row['type']]]
    all_declared_impls=[x for items in sources.values() for x in items if x['kind']=='impl'
                        and _token_values(x['head'])==['impl',b['trait'],'for',row['type']]]
    require(len(all_declared_impls)==1, 'duplicate/missing binding across declared sources')
    require(len(impls)==1, 'missing or duplicate exact production trait impl')
    members = [] if len(impls)!=1 else _direct_rust_items(impls[0]['body'])
    constants = [x for x in members if x['kind']=='const' and x['name']=='ROLE']
    require(len(constants)==1 and _token_values(constants[0]['head'])==['const','ROLE',':',b['role_type'],'=',b['role_type'],':',':',variant,';'], 'actual trait impl ROLE constant differs')
    def method(items,name):
        matches=[x for x in items if x['kind']=='fn' and x['name']==name]
        return matches[0] if len(matches)==1 else None
    get_header=method(members,'header');trait_header=method(trait_members,'header')
    expected_header=['fn','header','(','&','self',')','-','>','&',b['type']]
    require(trait_header is not None and _token_values(trait_header['head'])==expected_header+[';'], 'trait header signature missing')
    require(get_header is not None and _token_values(get_header['head'])==expected_header
            and _token_values(_rust_tokens(get_header['body']))==['&','self','.',b['field']], 'header() must directly borrow the declared field')
    validator=method(members,b['validate_method']);trait_validator=method(trait_members,b['validate_method'])
    require(validator is not None and trait_validator is not None
            and _token_values(trait_validator['head'])==_token_values(validator['head'])+[';'], 'validate_local direct trait/member signature missing')
    if validator:
        valid_tokens=_rust_tokens(validator['body']);valid_groups=_rust_groups(valid_tokens)
        direct=[];at=0
        while at<len(valid_tokens):
            if valid_tokens[at][1] in ('{','(','['):at=valid_groups[at]+1;continue
            if _token_values(valid_tokens[at:at+7])==['self','.',b['field'],'.','validate','(','Self']:
                end=valid_groups[at+5]
                if _token_values(valid_tokens[at:end+3])==['self','.',b['field'],'.','validate','(','Self',':',':','ROLE',')','?',';']:
                    direct.append(at)
                at=end+1
            else:at+=1
        require(len(direct)==1, 'validate_local must directly propagate self.header.validate(Self::ROLE) once')
    header_impl=inherent(b['header_source'],b['type'])
    header_members=[] if header_impl is None else _direct_rust_items(header_impl['body'])
    header_validate=method(header_members,'validate')
    require(header_validate is not None, 'actual inherent header validate method missing')
    if header_validate:
        expected_signature = _token_values(_rust_tokens('fn validate(&self, role: '+b['role_type']+') -> Result<(), PayloadError>'))
        require(_token_values(header_validate['head'])==expected_signature, 'actual header validate typed signature differs')
        calls=_direct_calls(header_validate['body'],'require')
        conditions=[]
        for args,tail in calls:
            first=[]
            for token in args:
                if token[1]==',':break
                first.append(token[1])
            conditions.append((first,_token_values(tail)))
        role_check=['self','.',b['role_field'],'=','=','role']
        version_check=['self','.',b['version_field'],'=','=',row.get('version_constant')]
        require(any(c==role_check and tail[:2]==['?',';'] for c,tail in conditions), 'header validate must propagate exact role guard')
        require(any(c==version_check and (not tail or tail[:2]==['?',';']) for c,tail in conditions), 'header validate must return/propagate exact version guard')
    return errors



EXPLICIT_PAYLOAD_PARENT = 'project/src/history_payloads.rs'
EXPLICIT_PAYLOAD_SOURCES = frozenset({EXPLICIT_PAYLOAD_PARENT,
    'project/src/history_payloads/auth.rs', 'project/src/history_payloads/bounded.rs',
    'project/src/history_payloads/origin.rs', 'project/src/history_payloads/sequence.rs'})
EXPLICIT_PAYLOAD_FREE_CALLS = frozenset({
    (EXPLICIT_PAYLOAD_PARENT,'encode_payload','serde_json::to_writer'),
    (EXPLICIT_PAYLOAD_PARENT,'decode_preflighted','serde_json::from_slice')})


# Reviewed macro TOKEN shape only: no file hash whitelist, expansion or type proof.
_EXPLICIT_TYPED_REF_BODY = ['(', '$', 'name', ':', 'ident', ',', '$', 'role', ':', 'ident', ')', '=', '>', '{', '#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Hash', ',', 'Ord', ',', 'PartialOrd', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'transparent', ')', ']', 'pub', 'struct', '$', 'name', '(', 'PayloadObjectRefV1', ')', ';', 'impl', '$', 'name', '{', 'pub', 'fn', 'new', '(', 'reference', ':', 'PayloadObjectRefV1', ')', '-', '>', 'Result', '<', 'Self', ',', 'PayloadError', '>', '{', 'reference', '.', 'validate', '(', 'reference', '.', 'project', ',', 'PayloadRoleV1', ':', ':', '$', 'role', ')', '?', ';', 'Ok', '(', 'Self', '(', 'reference', ')', ')', '}', 'pub', 'fn', 'object', '(', '&', 'self', ')', '-', '>', '&', 'PayloadObjectRefV1', '{', '&', 'self', '.', '0', '}', 'pub', 'fn', 'validate', '(', '&', 'self', ',', 'project', ':', 'ProjectId', ')', '-', '>', 'Result', '<', '(', ')', ',', 'PayloadError', '>', '{', 'self', '.', '0', '.', 'validate', '(', 'project', ',', 'PayloadRoleV1', ':', ':', '$', 'role', ')', '}', '}', '}', ';']
_EXPLICIT_TYPED_REF_CALLS = frozenset({
    ('EntryWithOriginRefV1','EntryWithOrigin'),
    ('HistorySequenceNodeRefV1','HistorySequenceNode'),
    ('HistorySequenceRootRefV1','HistorySequenceRoot'),
    ('AuthorizationRequirementsRefV1','AuthorizationRequirements')})


def explicit_production_profile(path, text):
    """Conservative five-source lexical profile, at EVERY delimiter depth.

    Unknown cfg stays potentially production. Only proven test-only scopes are
    erased by the existing filter. This is not import/type/macro expansion.
    Unreviewed modules/macros and codec-like nested/qualified impls fail closed.
    """
    source=_explicit_production_source(text);tokens=_rust_tokens(source);groups=_rust_groups(tokens)
    errors=[];codec_types=set();depth=0;typed_calls=[];macro_count=0;modules=[];sealed_count=0
    direct=_direct_rust_items(text)
    macro_items=[item for item in direct if item['kind']=='macro_rules']
    def error(message):errors.append(message+': '+path)
    for at,token in enumerate(tokens):
        value=token[1]
        if token[0]=='punctuation':
            if value in (')',']','}'):depth-=1
            elif value in ('(','[','{'):depth+=1
            continue
        if token[0]!='identifier':continue
        if value=='mod':
            tail=_token_values(tokens[at:at+3]);name=tail[1] if len(tail)>1 else None
            allowed_child=(path==EXPLICIT_PAYLOAD_PARENT and depth==0
                           and tail in [['mod',child,';'] for child in ('auth','bounded','origin','sequence')])
            allowed_sealed=(path==EXPLICIT_PAYLOAD_PARENT and depth==0 and tail==['mod','sealed','{']
                            and _token_values(tokens[at+3:groups[at+2]])==['pub','trait','Sealed','{','}'])
            if allowed_sealed:
                sealed_count+=1
                if at>0 and (tokens[at-1][1]=='pub' or (tokens[at-1][1]==')' and groups[at-1]>0 and tokens[groups[at-1]-1][1]=='pub')):
                    error('sealed module visibility drift')
            if allowed_child:modules.append(name)
            elif not allowed_sealed:error('unsupported/unregistered production module edge '+str(name))
        if value in ('use','type','trait'):
            end=_rust_item_end(tokens,at,groups)
            # For use trees the complete item matters; a trait body is not an alias.
            if end is not None:
                head=tokens[at:end+1]
                if value=='trait':
                    opening=next((i for i,t in enumerate(head) if t[1]=='{'),len(head));head=head[:opening]
                words=_token_values(head)
                if 'PayloadObjectV1' in words and ((value=='use' and 'as' in words)
                        or value=='type' or (value=='trait' and '=' in words)):
                    error('unsupported explicit codec trait alias declaration')
        if value=='impl':
            end=_rust_item_end(tokens,at,groups)
            if end is not None:
                # Parse only this literal impl header; never resolve aliases.
                records=_direct_rust_items(source[token[2]:tokens[end][3]])
                item=records[0] if records else None
                head=[] if item is None else _token_values(item['head'])
                if 'PayloadObjectV1' in head and 'for' in head:
                    fi=head.index('for');target=head[fi+1] if fi+1<len(head) else '?'
                    codec_types.add((path,target))
                    if depth!=0 or len(head)!=4 or head[:3]!=['impl','PayloadObjectV1','for']:
                        error('unsupported/unregistered nested or qualified explicit codec impl '+target)
        if value=='macro' or value=='macro_rules':
            macro_count+=1
            exact=(value=='macro_rules' and path==EXPLICIT_PAYLOAD_PARENT and depth==0
                   and _token_values(tokens[at:at+3])==['macro_rules','!','typed_ref']
                   and len(macro_items)==1
                   and _token_values(macro_items[0]['head'])==['macro_rules','!','typed_ref']
                   and _token_values(_rust_tokens(macro_items[0]['body']))==_EXPLICIT_TYPED_REF_BODY)
            if not exact:error('unsupported/unreviewed production macro definition')
        # An actual invocation requires an identifier ! delimiter (not `if !x`).
        invocation=(at+2<len(tokens) and tokens[at+1][1]=='!' and tokens[at+2][1] in ('(','[','{'))
        if invocation:
            # Only unqualified std matches! and the four reviewed parent calls.
            qualified=at>0 and tokens[at-1][1]==':'
            if value=='typed_ref' and path==EXPLICIT_PAYLOAD_PARENT and depth==0 and not qualified:
                args=_token_values(tokens[at+3:groups[at+2]])
                if len(args)==3 and args[1]==',' and (args[0],args[2]) in _EXPLICIT_TYPED_REF_CALLS:
                    typed_calls.append((args[0],args[2]))
                else:error('unsupported/unreviewed typed_ref invocation')
            elif value!='matches' or qualified:
                # Keywords followed by unary ! and a group are expressions.
                if value not in ('if','while','return'):error('unsupported/unreviewed production macro invocation '+value)
    # Attribute macros can introduce hidden items too. Restrict names and derive
    # paths to the reviewed profile; cfg is kept visible, cfg_attr is unsupported.
    allowed_derives={('Clone',),('Copy',),('Debug',),('Default',),('Eq',),('PartialEq',),
                     ('Hash',),('Ord',),('PartialOrd',),('Serialize',),('Deserialize',),
                     ('thiserror',':',':','Error')}
    for at in range(len(tokens)-2):
        if tokens[at][1]!='#':continue
        bracket=at+2 if tokens[at+1][1]=='!' else at+1
        if tokens[bracket][1]!='[':continue
        end=groups[bracket];body=tokens[bracket+1:end];words=_token_values(body)
        inner=bracket==at+2
        if not words or words[0] not in ({'cfg'} if inner else {'derive','serde','error','from','cfg'}):
            error('unsupported/unreviewed production attribute')
        elif words[0]=='derive':
            parts=[];part=[]
            for word in words[2:-1]:
                if word==',':parts.append(tuple(part));part=[]
                else:part.append(word)
            if part:parts.append(tuple(part))
            if words[1:2]!=['('] or words[-1:]!=[')'] or not parts or any(part not in allowed_derives for part in parts):
                error('unsupported/unreviewed derive path')
    if path==EXPLICIT_PAYLOAD_PARENT:
        if sealed_count!=1:error('reviewed sealed module multiplicity drift')
        if sorted(modules)!=['auth','bounded','origin','sequence']:error('explicit parent source closure module multiplicity drift')
        if macro_count!=1 or len(typed_calls)!=4 or set(typed_calls)!=_EXPLICIT_TYPED_REF_CALLS:
            error('reviewed typed_ref definition/invocation inventory drift')
    elif macro_count or typed_calls:error('unexpected child production macro declaration')
    return errors,codec_types


def explicit_source_inventory(root, rows):
    """Closed five-source lexical inventory, including inverse codec binding.

    This binds direct impls and rejects unsupported lexical edges at all depths,
    not Rust type/alias/macro resolution.
    Explicit local trait alias and unsupported codec-like impl syntax fail closed.
    """
    if not rows:
        return dict(errors=[],sources=set(),available_sources=set(),codec_types=set(),bindings=[])
    errors=[];items_by_source={};codec_types=set();bindings=[]
    declared={path for row in rows for path in [row['owner'],*row.get('codec_sources',[])]}
    if declared != EXPLICIT_PAYLOAD_SOURCES:
        errors.append('explicit parent source closure must declare exactly the five reviewed sources')
    # Read every source even when metadata omitted one; omission cannot hide impls.
    for path in sorted(EXPLICIT_PAYLOAD_SOURCES):
        try:
            file=root/path;file.resolve().relative_to(root.resolve())
            source=file.read_text()
            items_by_source[path]=_direct_rust_items(source)
            profile_errors,profile_codecs=explicit_production_profile(path,source)
            errors.extend(profile_errors);codec_types.update(profile_codecs)
        except (OSError,ValueError,KeyError,IndexError) as error:
            errors.append('explicit source inventory failed: '+path+': '+str(error))
    actual={EXPLICIT_PAYLOAD_PARENT}
    for item in items_by_source.get(EXPLICIT_PAYLOAD_PARENT,[]):
        if item['kind']=='mod' and not item['braced']:
            child=str(Path(EXPLICIT_PAYLOAD_PARENT).with_suffix('')/(item['name']+'.rs'))
            actual.add(child)
            if any(t[0]=='identifier' and t[1]=='path' for t in _rust_tokens(item['attributes'])):
                errors.append('default-path drift in explicit parent source closure: '+child)
    if actual != EXPLICIT_PAYLOAD_SOURCES:
        errors.append('actual default modules differ from closed explicit parent source closure')
    for path,items in items_by_source.items():
        for item in items:
            head=_token_values(item['head'])
            if item['kind']=='use' and 'PayloadObjectV1' in head and 'as' in head:
                errors.append('unsupported explicit codec trait alias declaration: '+path)
            if item['kind']!='impl' or 'PayloadObjectV1' not in head:
                continue
            # Bounds on an inherent impl are not a literal codec impl. The
            # current reviewed codec syntax is exactly `impl Trait for Type`.
            if 'for' not in head:
                continue
            fi=head.index('for')
            if fi+1<len(item['head']) and item['head'][fi+1][0]=='identifier':
                codec_types.add((path,head[fi+1]))
            if len(head)!=4 or head[:3]!=['impl','PayloadObjectV1','for'] or item['head'][3][0]!='identifier':
                errors.append('unsupported explicit codec impl syntax: '+path)
                continue
            typ=head[3];codec_types.add((path,typ))
            constants=[m for m in _direct_rust_items(item['body']) if m['kind']=='const' and m['name']=='ROLE']
            role=None
            if len(constants)==1:
                tokens=constants[0]['head'];values=_token_values(tokens)
                if (len(values)==10 and values[:8]==['const','ROLE',':','PayloadRoleV1','=','PayloadRoleV1',':',':']
                        and tokens[8][0]=='identifier' and values[-1]==';'):
                    role=values[8]
            binding=(path,typ,role);bindings.append(binding)
            matches=[row for row in rows if (row['owner'],row['type'],row['explicit_header_binding']['role_variant'])==binding]
            if len(matches)!=1:
                errors.append('unregistered/mismatched explicit codec impl owner/type/role: '+path+'::'+typ)
    for row in rows:
        key=(row['owner'],row['type'],row['explicit_header_binding']['role_variant'])
        if bindings.count(key)!=1 or sum(typ==row['type'] for _,typ,_ in bindings)!=1:
            errors.append('duplicate/missing explicit trait binding across registry sources: '+row['type'])
    return dict(errors=errors,sources=set(EXPLICIT_PAYLOAD_SOURCES),available_sources=set(items_by_source),codec_types=codec_types,bindings=bindings)


def explicit_binding_uniqueness_errors(root, rows):
    """Compatibility helper: all closure errors, not just forward four-row checks."""
    return explicit_source_inventory(root,rows)['errors']


def shared_header_candidate(record, header_types):
    """Actual field/type tokens; no hard-coded field spelling or literal text."""
    if record is None or record['kind']!='struct':
        return False
    words=_syntax_words(record['body'])
    return any(re.search(r'\b[A-Za-z_]\w*\s*:[^;]*\b'+re.escape(header)+r'\b',words)
               for header in header_types)


def token_serialization_calls(text):
    """New explicit-source inventory only: doc/comments/literals are not calls."""
    source=production_rust_source(text)
    visible=[' ' if char!='\n' else '\n' for char in source]
    for kind,_,start,end in _rust_tokens(source):
        if kind!='literal':visible[start:end]=source[start:end]
    return serialization_calls(''.join(visible))


def explicit_wire_field(body, name, wire_type):
    type_pattern = r"&\s*(?:'[A-Za-z_]\w*\s+)?str" if wire_type == '&str' else re.escape(wire_type)
    field = re.search(
        r'((?:#\[[^\]]*\]\s*)*)(?:pub(?:\([^)]*\))?\s+)?'
        + re.escape(name) + r'\s*:\s*' + type_pattern + r'\b', body,
    )
    return field is not None and re.search(r'\bdefault\b', field[1]) is None

def constant_version_matches(source, name, version, constant_type='u32'):
    """Match the actual constant; only explicit binary roles may select u16."""
    return (constant_type in ('u32', 'u16') and re.search(
        r'\bconst\s+' + re.escape(name) + r'\s*:\s*' + constant_type
        + r'\s*=\s*' + re.escape(str(version)) + r'\s*;', source) is not None)

def python_producer_version_matches(source, producer, field, version):
    """Check one declared top-level Python producer's literal, not data flow or discovery."""
    if not isinstance(producer, str) or not producer:
        return False
    try:
        module = ast.parse(source)
    except (SyntaxError, ValueError, RecursionError):
        return False
    functions = [node for node in module.body
                 if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)) and node.name == producer]
    if len(functions) != 1:
        return False
    values = []

    class ProducerLiterals(ast.NodeVisitor):
        # A nested scope is a different producer, even when it has the same spelling.
        def visit_FunctionDef(self, node): pass
        def visit_AsyncFunctionDef(self, node): pass
        def visit_ClassDef(self, node): pass
        def visit_Lambda(self, node): pass

        def visit_Dict(self, node):
            for key, value in zip(node.keys, node.values):
                if isinstance(key, ast.Constant) and type(key.value) is str and key.value == field:
                    values.append(value)
            self.generic_visit(node)

    visitor = ProducerLiterals()
    for statement in functions[0].body:
        visitor.visit(statement)
    return (len(values) == 1 and isinstance(values[0], ast.Constant)
            and type(values[0].value) is int and values[0].value == version)


def python_named_wire_producer_matches(source, producer, variable, identity_field, identity, version_field, version):
    """Check one exact direct local dict assignment; not a data-flow or later-mutation proof."""
    try:
        module = ast.parse(source)
    except (SyntaxError, ValueError, RecursionError):
        return False
    functions = [n for n in module.body if isinstance(n, (ast.FunctionDef, ast.AsyncFunctionDef)) and n.name == producer]
    if len(functions) != 1 or not isinstance(variable, str) or not variable:
        return False
    assignments = [n for n in functions[0].body if isinstance(n, ast.Assign)
                   and len(n.targets) == 1 and isinstance(n.targets[0], ast.Name) and n.targets[0].id == variable]
    if len(assignments) != 1:
        return False
    value = assignments[0].value
    if not (isinstance(value, ast.Call) and isinstance(value.func, ast.Name)
            and value.func.id == 'dict' and not value.args
            and all(k.arg is not None for k in value.keywords)):
        return False
    fields = {k.arg: k.value for k in value.keywords}
    if len(fields) != len(value.keywords):
        return False
    v = fields.get(version_field)
    i = fields.get(identity_field)
    if not (isinstance(v, ast.Constant) and type(v.value) is int and v.value == version):
        return False
    if not isinstance(i, ast.Name):
        return False
    constants = [n.value for n in module.body if isinstance(n, ast.Assign) and len(n.targets) == 1
                 and isinstance(n.targets[0], ast.Name) and n.targets[0].id == i.id]
    return (len(constants) == 1 and isinstance(constants[0], ast.Constant)
            and type(constants[0].value) is str and constants[0].value == identity)


def python_named_wire_producers_match(source, row):
    """Validate each explicit producer of one family, without discovering other formats."""
    primary = {'function': row.get('producer_function'), 'variable': row.get('producer_variable')}
    additional = row.get('additional_python_producers', [])
    if not isinstance(additional, list):
        return False
    producers = [primary, *additional]
    pairs = []
    for producer in producers:
        if not isinstance(producer, dict) or set(producer) != {'function', 'variable'}:
            return False
        pair = (producer['function'], producer['variable'])
        if not all(isinstance(value, str) and value for value in pair) or pair in pairs:
            return False
        pairs.append(pair)
        if not python_named_wire_producer_matches(source, *pair, row.get('identity_field'),
                                                 row['schema_id'], row['version_field'], row['schema_version']):
            return False
    return True


# New-mode only. Closed current source profile, not Rust type/dataflow proof.
_EPH_PARENT = 'project/src/reference_format.rs'
_EPH_SCHEMA = 'project/src/reference_format/schema.rs'
_EPH_CODEC = 'project/src/reference_format/codec.rs'
_EPH_SOURCES = frozenset({_EPH_PARENT, _EPH_SCHEMA, _EPH_CODEC})
_EPH_MODULES = frozenset(['closure', 'codec', 'control_reservation', 'creation', 'declared', 'flush', 'history', 'history_ledger', 'index', 'live_source', 'load', 'native_allocation', 'open_preview', 'pack_store', 'publication', 'quota_set', 'read_lineage', 'resource_archive', 'result_budget', 'retained_reservation', 'retention', 'runtime', 'save_replay', 'save_witness', 'saved_anchor', 'schema', 'wal_budget', 'wal_projection', 'wal_reservation', 'warm_image_lookup'])
_EPH_SAVE_POLICY_IMPL = ['#', '[', 'cfg', '(', 'feature', '=', '"memory-first-authoring"', ')', ']', 'impl', 'From', '<', 'crate', ':', ':', 'ProjectSessionSaveHistory', '>', 'for', 'SavePolicy', '{', 'fn', 'from', '(', 'value', ':', 'crate', ':', ':', 'ProjectSessionSaveHistory', ')', '-', '>', 'Self', '{', 'match', 'value', '{', 'crate', ':', ':', 'ProjectSessionSaveHistory', ':', ':', 'Checkpoint', '=', '>', 'Self', ':', ':', 'Checkpoint', ',', 'crate', ':', ':', 'ProjectSessionSaveHistory', ':', ':', 'Preserve', '=', '>', 'Self', ':', ':', 'Preserve', ',', '}', '}', '}']
_EPH_PROTECTED = frozenset({'Envelope','Role','ObjectRef','VERSION','require','Serialize','Deserialize','ProjectId','Ok','Err','Clone','Copy','Debug','Default','Eq','PartialEq','Ord','PartialOrd'})
# Only the reviewed existing methods below are token-shaped. A code change here
# requires a fresh source review/profile update; whitespace/comments do not.
_EPH_METHOD_PROFILE = {'require': {'head': ['fn', 'require', '(', 'ok', ':', 'bool', ',', 'text', ':', '&', 'str', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'body': ['if', 'ok', '{', 'Ok', '(', '(', ')', ')', '}', 'else', '{', 'Err', '(', 'invalid', '(', 'text', ')', ')', '}']}, 'ObjectRef.check': {'head': ['fn', 'check', '(', '&', 'self', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'body': ['require', '(', 'self', '.', 'project', '=', '=', 'project', '&', '&', 'self', '.', 'role', '=', '=', 'role', '&', '&', 'self', '.', 'version', '=', '=', 'VERSION', ',', '"object reference project/role/version"', ',', ')', '?', ';', 'require', '(', 'self', '.', 'length', '>', '0', '&', '&', 'self', '.', 'length', '<', '=', 'role', '.', 'cap', '(', ')', ',', '"object reference length"', ',', ')']}, 'ObjectBatch.put': {'head': ['fn', 'put', '<', 'T', ':', 'Serialize', '>', '(', '&', 'mut', 'self', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'value', ':', '&', 'T', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'ObjectRef', '>'], 'body': ['require', '(', 'role', '!', '=', 'Role', ':', ':', 'RawBody', ',', '"raw body needs byte path"', ')', '?', ';', 'let', 'envelope', '=', 'Envelope', '{', 'role', ',', 'version', ':', 'VERSION', ',', 'project', ',', 'payload', ':', 'value', ',', '}', ';', 'let', 'bytes', '=', 'encode_object', '(', '&', 'envelope', ',', 'b', ')', '?', ';', 'b', '.', 'work', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '?', ';', 'let', 'reference', '=', 'ObjectRef', '{', 'role', ',', 'version', ':', 'VERSION', ',', 'project', ',', 'digest', ':', 'BlobId', ':', ':', 'for_bytes', '(', '&', 'bytes', ')', ',', 'length', ':', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ',', '}', ';', 'self', '.', 'check_insert', '(', '&', 'reference', ',', '&', 'bytes', ',', 'b', ')', '?', ';', 'self', '.', 'objects', '.', 'entry', '(', 'reference', '.', 'digest', ')', '.', 'or_insert_with', '(', '|', '|', 'Arc', ':', ':', 'from', '(', 'bytes', ')', ')', ';', 'self', '.', 'refs', '.', 'insert', '(', '(', 'reference', '.', 'role', ',', 'reference', '.', 'digest', ')', ',', 'reference', '.', 'clone', '(', ')', ')', ';', 'Ok', '(', 'reference', ')']}, 'ObjectBatch.raw': {'head': ['fn', 'raw', '(', '&', 'mut', 'self', ',', 'project', ':', 'ProjectId', ',', 'bytes', ':', 'Arc', '<', '[', 'u8', ']', '>', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'ObjectRef', '>'], 'body': ['require', '(', '!', 'bytes', '.', 'is_empty', '(', ')', '&', '&', 'bytes', '.', 'len', '(', ')', 'as', 'u64', '<', '=', 'Role', ':', ':', 'RawBody', '.', 'cap', '(', ')', ',', '"raw body size"', ',', ')', '?', ';', 'b', '.', 'work', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '?', ';', 'let', 'digest', '=', 'BlobId', ':', ':', 'for_bytes', '(', '&', 'bytes', ')', ';', 'if', '!', 'self', '.', 'objects', '.', 'contains_key', '(', '&', 'digest', ')', '{', 'b', '.', 'stage', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '?', ';', '}', 'let', 'length', '=', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ';', 'let', 'reference', '=', 'ObjectRef', '{', 'role', ':', 'Role', ':', ':', 'RawBody', ',', 'version', ':', 'VERSION', ',', 'project', ',', 'digest', ',', 'length', ',', '}', ';', 'self', '.', 'check_insert', '(', '&', 'reference', ',', '&', 'bytes', ',', 'b', ')', '?', ';', 'self', '.', 'objects', '.', 'entry', '(', 'digest', ')', '.', 'or_insert', '(', 'bytes', ')', ';', 'self', '.', 'refs', '.', 'insert', '(', '(', 'reference', '.', 'role', ',', 'reference', '.', 'digest', ')', ',', 'reference', '.', 'clone', '(', ')', ')', ';', 'Ok', '(', 'reference', ')']}, 'read_raw': {'head': ['fn', 'read_raw', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'body': ['read_raw_with_context', '(', 'storage', ',', 'reference', ',', 'project', ',', 'role', ',', 'b', ',', '&', 'OperationContext', ':', ':', 'default', '(', ')', ',', ')', '.', 'await']}, 'read': {'head': ['fn', 'read', '<', 'S', ':', 'AsyncStorage', ',', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'body': ['require', '(', 'role', '!', '=', 'Role', ':', ':', 'RawBody', ',', '"raw body cannot be decoded as typed envelope"', ',', ')', '?', ';', 'let', 'bytes', '=', 'read_raw', '(', 'storage', ',', 'reference', ',', 'project', ',', 'role', ',', 'b', ')', '.', 'await', '?', ';', 'decode_envelope', '(', '&', 'bytes', ',', 'project', ',', 'role', ',', 'b', ')']}, 'derive_image': {'head': ['fn', 'derive_image', '(', 'project', ':', 'db', ':', ':', 'ProjectId', ',', 'request', ':', '&', 'crate', ':', ':', 'ProjectCommandRequest', ',', 'binding', ':', 'db', ':', ':', 'BlobId', ',', 'owner', ':', 'db', ':', ':', 'AssetId', ',', 'before', ':', 'ImageId', ',', ')', '-', '>', 'ImageId'], 'body': ['cell_id', ':', ':', 'NamespacedIdGenerator', ':', ':', 'new', '(', 'project', '.', 'into_raw', '(', ')', ')', '.', 'derive', '(', 'format', '!', '(', '"reference-image/1/{}/{}/{}/{}"', ',', 'request', '.', 'command_id', ',', 'binding', ',', 'owner', ',', 'before', ')', ')']}, 'derive_change': {'head': ['fn', 'derive_change', '(', 'project', ':', 'db', ':', ':', 'ProjectId', ',', 'request', ':', '&', 'crate', ':', ':', 'ProjectCommandRequest', ',', 'binding', ':', 'db', ':', ':', 'BlobId', ',', 'owner', ':', 'db', ':', ':', 'AssetId', ',', 'before', ':', 'ImageId', ',', ')', '-', '>', 'db', ':', ':', 'ChangeSetId'], 'body': ['cell_id', ':', ':', 'NamespacedIdGenerator', ':', ':', 'new', '(', 'project', '.', 'into_raw', '(', ')', ')', '.', 'derive', '(', 'format', '!', '(', '"reference-change/1/{}/{}/{}/{}"', ',', 'request', '.', 'command_id', ',', 'binding', ',', 'owner', ',', 'before', ')', ')']}, 'Budget.visit': {'attributes': ['#', '[', 'cfg_attr', '(', 'all', '(', 'test', ',', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ',', 'track_caller', ')', ']'], 'head': ['fn', 'visit', '(', '&', 'mut', 'self', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'body': ['#', '[', 'cfg', '(', 'all', '(', 'test', ',', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ')', ']', 'if', 'self', '.', 'visits', '.', 'checked_add', '(', 'self', '.', 'visit_charged', ')', '=', '=', 'Some', '(', '2', '5', '6', ')', '|', '|', 'self', '.', 'visits', '.', 'checked_add', '(', 'self', '.', 'visit_charged', ')', '=', '=', 'Some', '(', '1', '_000_000', ')', '{', 'visit_trace', ':', ':', 'record', '(', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ',', 'self', '.', 'visits', '=', '=', '0', ')', ';', '}', 'let', 'index', '=', 'self', '.', 'phase', 'as', 'usize', ';', 'self', '.', 'visit_attempts', '[', 'index', ']', '=', 'self', '.', 'visit_attempts', '[', 'index', ']', '.', 'checked_add', '(', '1', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"visit attribution overflow"', ')', ')', '?', ';', 'match', 'Self', ':', ':', 'take', '(', '&', 'mut', 'self', '.', 'visits', ',', '1', ',', '"object visits / NeedsCold"', ')', '{', 'Ok', '(', '(', ')', ')', '=', '>', '{', 'self', '.', 'visit_charged', '=', 'self', '.', 'visit_charged', '.', 'checked_add', '(', '1', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"visit attribution overflow"', ')', ')', '?', ';', 'Ok', '(', '(', ')', ')', '}', 'Err', '(', '_', ')', '=', '>', '{', 'self', '.', 'visit_exhausted', '=', 'true', ';', 'Err', '(', 'budget', '(', 'format', '!', '(', '"object visits / NeedsCold; charged={}; failed_phase={:?}; attempts[Other,Domain,HistoryProjection,HistoryLedger,FactEncode,ResultIndex,StateIndex,WalIndex]={:?}"', ',', 'self', '.', 'visit_charged', ',', 'self', '.', 'phase', ',', 'self', '.', 'visit_attempts', ')', ')', ')', '}', '}']}, 'Budget.maintenance_slice': {'head': ['fn', 'maintenance_slice', '<', 'T', '>', '(', '&', 'mut', 'self', ',', 'run', ':', 'impl', 'FnOnce', '(', '&', 'mut', 'Self', ')', '-', '>', 'Result', '<', 'T', '>', ',', ')', '-', '>', 'Result', '<', '(', 'T', ',', '(', 'u64', ',', 'u64', ',', 'u64', ')', ')', '>'], 'body': ['const', 'V', ':', 'u64', '=', 'MAINTENANCE_SLICE_VISITS', ';', 'const', 'W', ':', 'u64', '=', 'MAINTENANCE_SLICE_WORK', ';', 'const', 'S', ':', 'u64', '=', 'MAINTENANCE_SLICE_STAGE', ';', 'if', 'self', '.', 'visits', '<', 'V', '|', '|', 'self', '.', 'work', '<', 'W', '|', '|', 'self', '.', 'staged', '<', 'S', '{', 'return', 'Err', '(', 'budget', '(', '"maintenance job budget exhausted"', ')', ')', ';', '}', 'self', '.', 'visits', '-', '=', 'V', ';', 'self', '.', 'work', '-', '=', 'W', ';', 'self', '.', 'staged', '-', '=', 'S', ';', 'let', 'mut', 'slice', '=', 'Self', '{', 'phase', ':', 'VisitPhase', ':', ':', 'WalIndex', ',', 'visit_attempts', ':', '[', '0', ';', '8', ']', ',', 'visit_charged', ':', '0', ',', 'visit_exhausted', ':', 'false', ',', 'visits', ':', 'V', ',', 'work', ':', 'W', ',', 'staged', ':', 'S', ',', 'logical_io', ':', '0', ',', 'resident', ':', '0', ',', 'retention', ':', 'self', '.', 'retention', '.', 'clone', '(', ')', ',', 'pack_source', ':', 'self', '.', 'pack_source', '.', 'clone', '(', ')', ',', '}', ';', 'let', 'result', '=', 'run', '(', '&', 'mut', 'slice', ')', ';', 'let', 'used', '=', '(', 'V', '-', 'slice', '.', 'visits', ',', 'W', '-', 'slice', '.', 'work', ',', 'S', '-', 'slice', '.', 'staged', ')', ';', 'self', '.', 'visits', '+', '=', 'slice', '.', 'visits', ';', 'self', '.', 'work', '+', '=', 'slice', '.', 'work', ';', 'self', '.', 'staged', '+', '=', 'slice', '.', 'staged', ';', 'self', '.', 'visit_charged', '=', 'self', '.', 'visit_charged', '.', 'checked_add', '(', 'used', '.', '0', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"maintenance visit accounting"', ')', ')', '?', ';', 'self', '.', 'visit_attempts', '[', 'VisitPhase', ':', ':', 'WalIndex', 'as', 'usize', ']', '=', 'self', '.', 'visit_attempts', '[', 'VisitPhase', ':', ':', 'WalIndex', 'as', 'usize', ']', '.', 'checked_add', '(', 'slice', '.', 'visit_attempts', '[', 'VisitPhase', ':', ':', 'WalIndex', 'as', 'usize', ']', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"maintenance visit accounting"', ')', ')', '?', ';', 'result', '.', 'map', '(', '|', 'value', '|', '(', 'value', ',', 'used', ')', ')']}, 'decode_envelope': {'head': ['fn', 'decode_envelope', '<', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'bytes', ':', '&', '[', 'u8', ']', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'body': ['require', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', '<', '=', 'role', '.', 'cap', '(', ')', ',', '"typed envelope size"', ')', '?', ';', 'let', '(', 'envelope_role', ',', 'envelope_project', ')', '=', 'binary', ':', ':', 'header', '(', 'bytes', ')', '.', 'map_err', '(', 'binary_error', ')', '?', ';', 'require', '(', 'envelope_role', '=', '=', 'role', '&', '&', 'envelope_project', '=', '=', 'project', ',', '"object envelope identity"', ',', ')', '?', ';', 'let', 'limits', '=', 'binary_limits', '(', 'role', ')', ';', 'let', 'length', '=', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ';', 'b', '.', 'work', '(', 'length', ')', '?', ';', 'let', 'shape', '=', 'binary', ':', ':', 'scan_object', '(', 'bytes', ',', 'limits', ')', '.', 'map_err', '(', 'binary_error', ')', '?', ';', 'let', 'logical', '=', 'length', '.', 'checked_add', '(', 'shape', '.', 'decoded_text_extra', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"binary decoded text size"', ')', ')', '?', ';', 'b', '.', 'work', '(', 'logical', '.', 'checked_mul', '(', '2', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"binary decode passes"', ')', ')', '?', ',', ')', '?', ';', 'b', '.', 'note_decode', ':', ':', '<', 'Envelope', '<', 'T', '>', '>', '(', 'role', ',', 'length', ')', ';', 'b', '.', 'resident', '(', 'logical', ')', '?', ';', 'if', 'role', '=', '=', 'Role', ':', ':', 'ImportProof', '{', 'let', 'native', '=', 'logical', '.', 'checked_mul', '(', '3', '2', ')', '.', 'and_then', '(', '|', 'n', '|', 'n', '.', 'checked_add', '(', '6', '5', '5', '3', '6', ')', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"ImportProof decode native upper"', ')', ')', '?', ';', 'b', '.', 'work', '(', 'native', ')', '?', ';', 'b', '.', 'stage', '(', 'native', ')', '?', ';', 'b', '.', 'resident', '(', 'native', ')', '?', ';', '}', 'if', 'role', '=', '=', 'Role', ':', ':', 'Folders', '|', '|', 'role', '=', '=', 'Role', ':', ':', 'ResourceArchive', '{', 'crate', ':', ':', 'history', ':', ':', 'reference_folders', ':', ':', 'reserve_decode_nodes', '(', 'shape', '.', 'items', ',', 'b', ')', '?', ';', '}', 'if', 'role', '=', '=', 'Role', ':', ':', 'Delta', '|', '|', 'role', '=', '=', 'Role', ':', ':', 'Diff', '|', '|', 'role', '=', '=', 'Role', ':', ':', 'Request', '{', 'let', 'values', '=', 'shape', '.', 'items', '.', 'checked_mul', '(', '6', '4', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"dynamic object decode nodes"', ')', ')', '?', ';', 'b', '.', 'stage', '(', 'values', ')', '?', ';', 'b', '.', 'resident', '(', 'values', ')', '?', ';', '}', 'let', 'payload', ':', 'T', '=', 'binary', ':', ':', 'read_payload', '(', 'bytes', ')', '.', 'map_err', '(', 'binary_error', ')', '?', ';', 'let', 'envelope', '=', 'Envelope', '{', 'role', ',', 'version', ':', 'VERSION', ',', 'project', ',', 'payload', ':', '&', 'payload', ',', '}', ';', 'let', 'mut', 'compare', '=', 'Compare', '{', 'bytes', ',', 'at', ':', '0', '}', ';', 'binary', ':', ':', 'write_object', '(', '&', 'mut', 'compare', ',', '&', 'envelope', ',', 'limits', ')', '.', 'map_err', '(', 'binary_error', ')', '?', ';', 'require', '(', 'compare', '.', 'at', '=', '=', 'bytes', '.', 'len', '(', ')', ',', '"noncanonical object suffix"', ')', '?', ';', 'Ok', '(', 'payload', ')']}, 'read_with_context': {'head': ['fn', 'read_with_context', '<', 'S', ':', 'AsyncStorage', ',', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'body': ['context', '.', 'check', '(', '0', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'require', '(', 'role', '!', '=', 'Role', ':', ':', 'RawBody', ',', '"raw body cannot be decoded as typed envelope"', ',', ')', '?', ';', 'let', 'bytes', '=', 'read_raw_with_context', '(', 'storage', ',', 'reference', ',', 'project', ',', 'role', ',', 'b', ',', 'context', ')', '.', 'await', '?', ';', 'let', 'decoded', '=', 'decode_envelope', '(', '&', 'bytes', ',', 'project', ',', 'role', ',', 'b', ')', ';', 'context', '.', 'check', '(', '0', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'decoded']}, 'derive_domain_allocation': {'head': ['fn', 'derive_domain_allocation', '(', 'project', ':', 'db', ':', ':', 'ProjectId', ',', 'request', ':', '&', 'crate', ':', ':', 'ProjectCommandRequest', ',', 'binding', ':', 'db', ':', ':', 'BlobId', ',', 'owner', ':', 'db', ':', ':', 'AssetId', ',', 'before', ':', 'ImageId', ',', ')', '-', '>', 'cell_id', ':', ':', 'CellId'], 'body': ['let', 'domain', '=', 'b', '"cell.project.domain-full-allocation.v1\\0"', ';', 'let', 'mut', 'input', '=', 'Vec', ':', ':', 'with_capacity', '(', 'domain', '.', 'len', '(', ')', '+', '9', '6', ')', ';', 'input', '.', 'extend_from_slice', '(', 'domain', ')', ';', 'input', '.', 'extend_from_slice', '(', 'project', '.', 'as_raw', '(', ')', '.', 'as_bytes', '(', ')', ')', ';', 'input', '.', 'extend_from_slice', '(', 'request', '.', 'command_id', '.', 'as_raw', '(', ')', '.', 'as_bytes', '(', ')', ')', ';', 'input', '.', 'extend_from_slice', '(', 'binding', '.', 'as_bytes', '(', ')', ')', ';', 'input', '.', 'extend_from_slice', '(', 'owner', '.', 'as_raw', '(', ')', '.', 'as_bytes', '(', ')', ')', ';', 'input', '.', 'extend_from_slice', '(', 'before', '.', 'as_raw', '(', ')', '.', 'as_bytes', '(', ')', ')', ';', 'let', 'digest', '=', 'db', ':', ':', 'BlobId', ':', ':', 'for_bytes', '(', '&', 'input', ')', ';', 'let', 'mut', 'raw', '=', '[', '0', 'u8', ';', '1', '6', ']', ';', 'raw', '.', 'copy_from_slice', '(', '&', 'digest', '.', 'as_bytes', '(', ')', '[', '.', '.', '1', '6', ']', ')', ';', 'raw', '[', '6', ']', '=', '(', 'raw', '[', '6', ']', '&', '0', 'x0f', ')', '|', '0', 'x80', ';', 'raw', '[', '8', ']', '=', '(', 'raw', '[', '8', ']', '&', '0', 'x3f', ')', '|', '0', 'x80', ';', 'cell_id', ':', ':', 'CellId', ':', ':', 'from_bytes', '(', 'raw', ')', '.', 'expect', '(', '"UUIDv8 nonce is never nil"', ')']}, 'required_option': {'head': ['fn', 'required_option', '<', "'de", ',', 'D', ':', 'serde', ':', ':', 'Deserializer', '<', "'de", '>', ',', 'T', ':', 'serde', ':', ':', 'Deserialize', '<', "'de", '>', '>', '(', 'deserializer', ':', 'D', ',', ')', '-', '>', 'std', ':', ':', 'result', ':', ':', 'Result', '<', 'Option', '<', 'T', '>', ',', 'D', ':', ':', 'Error', '>'], 'body': ['Option', ':', ':', '<', 'T', '>', ':', ':', 'deserialize', '(', 'deserializer', ')']}, 'profile': {'head': ['fn', 'profile', '(', 'role', ':', 'Role', ')', '-', '>', '(', 'u16', ',', 'u64', ',', 'usize', ')'], 'body': ['if', 'role', '=', '=', 'Role', ':', ':', 'Folders', '{', 'return', '(', '5', ',', '1', '2', '*', 'crate', ':', ':', 'PROJECT_FOLDERS_MAX_COUNT', 'as', 'u64', '+', '2', '6', ',', '6', '*', 'crate', ':', ':', 'PROJECT_FOLDERS_MAX_PATH_BYTES', ',', ')', ';', '}', 'if', 'role', '.', 'cap', '(', ')', '=', '=', 'CONTROL_BYTES', '{', '(', '3', '2', ',', '1', '0', '0', '_000', ',', '4', '0', '9', '6', ')', '}', 'else', '{', '(', '9', '6', ',', '1', '6', '_000_000', ',', 'role', '.', 'cap', '(', ')', 'as', 'usize', ')', '}']}, 'encode': {'head': ['fn', 'encode', '<', 'T', ':', 'Serialize', '+', '?', 'Sized', '>', '(', 'value', ':', '&', 'T', ',', 'cap', ':', 'u64', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'body': ['let', 'limits', '=', 'if', 'cap', '=', '=', 'CONTROL_BYTES', '{', '(', '3', '2', ',', '1', '0', '0', '_000', ',', '4', '0', '9', '6', ')', '}', 'else', '{', '(', '9', '6', ',', '1', '6', '_000_000', ',', 'cap', 'as', 'usize', ')', '}', ';', 'encode_profile', '(', 'value', ',', 'cap', ',', 'limits', ',', 'b', ')']}, 'encode_profile': {'head': ['fn', 'encode_profile', '<', 'T', ':', 'Serialize', '+', '?', 'Sized', '>', '(', 'value', ':', '&', 'T', ',', 'cap', ':', 'u64', ',', '(', 'depth', ',', 'items', ',', 'string_bytes', ')', ':', '(', 'u16', ',', 'u64', ',', 'usize', ')', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'body': ['require', '(', 'cap', '>', '0', '&', '&', 'cap', '<', '=', '5', '1', '2', '<', '<', '2', '0', ',', '"JSON encode cap"', ')', '?', ';', 'let', 'audit_work', '=', 'crate', ':', ':', 'recovery_record_transport', ':', ':', 'audit_native_json', '(', 'value', ',', 'cap', ',', 'depth', ',', 'items', ',', 'b', '.', 'work', ')', '?', ';', 'b', '.', 'work', '(', 'audit_work', ')', '?', ';', 'let', 'mut', 'count', '=', 'Count', '{', 'count', ':', '0', ',', 'cap', ':', 'cap', '.', 'min', '(', 'b', '.', 'work', ')', ',', '}', ';', 'serde_json', ':', ':', 'to_writer', '(', '&', 'mut', 'count', ',', 'value', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'b', '.', 'work', '(', 'count', '.', 'count', ')', '?', ';', 'b', '.', 'stage', '(', 'count', '.', 'count', ')', '?', ';', 'b', '.', 'work', '(', 'count', '.', 'count', ')', '?', ';', 'let', 'len', '=', 'usize', ':', ':', 'try_from', '(', 'count', '.', 'count', ')', '.', 'map_err', '(', '|', '_', '|', 'budget', '(', '"allocation length"', ')', ')', '?', ';', 'let', 'mut', 'bytes', '=', 'Vec', ':', ':', 'new', '(', ')', ';', 'bytes', '.', 'try_reserve_exact', '(', 'len', ')', '.', 'map_err', '(', '|', '_', '|', 'budget', '(', '"JSON allocation"', ')', ')', '?', ';', 'let', 'mut', 'output', '=', 'Buffer', '{', 'bytes', ',', 'cap', ':', 'len', '}', ';', 'serde_json', ':', ':', 'to_writer', '(', '&', 'mut', 'output', ',', 'value', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'require', '(', 'output', '.', 'bytes', '.', 'len', '(', ')', '=', '=', 'len', ',', '"unstable JSON serializer"', ')', '?', ';', 'let', 'lexical_work', '=', 'crate', ':', ':', 'history_payloads', ':', ':', 'preflight_transport_lexical_work', '(', '&', 'output', '.', 'bytes', ',', 'crate', ':', ':', 'history_payloads', ':', ':', 'TransportJsonLimits', '{', 'bytes', ':', 'cap', ',', 'depth', ',', 'items', ',', 'work', ':', 'b', '.', 'work', '.', 'min', '(', 'cap', '.', 'saturating_add', '(', 'items', ')', ')', ',', 'string_bytes', ',', '}', ',', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'b', '.', 'work', '(', 'lexical_work', ')', '?', ';', 'Ok', '(', 'output', '.', 'bytes', ')']}, 'Budget.resident': {'head': ['fn', 'resident', '(', '&', 'mut', 'self', ',', 'n', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'body': ['#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'resident_trace', ':', ':', 'record', '(', 'n', ',', 'self', '.', 'resident', ',', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ')', ';', 'let', 'remaining', '=', 'self', '.', 'resident', ';', 'match', 'Self', ':', ':', 'take', '(', '&', 'mut', 'self', '.', 'resident', ',', 'n', ',', '"decoded resident"', ')', '{', 'Ok', '(', '(', ')', ')', '=', '>', 'Ok', '(', '(', ')', ')', ',', 'Err', '(', 'mut', 'error', ')', '=', '>', '{', 'let', 'caller', '=', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ';', 'error', '.', 'message', '.', 'push_str', '(', '&', 'format', '!', '(', '"; requested={n}; remaining={remaining}; caller={}:{}:{}"', ',', 'caller', '.', 'file', '(', ')', ',', 'caller', '.', 'line', '(', ')', ',', 'caller', '.', 'column', '(', ')', ',', ')', ')', ';', 'Err', '(', 'error', ')', '}', '}'], 'attributes': ['#', '[', 'track_caller', ']']}, 'Budget.with_escrow': {'attributes': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']'], 'head': ['fn', 'with_escrow', '<', 'T', '>', '(', '&', 'mut', 'self', ',', 'upper', ':', 'BudgetAllowance', ',', 'run', ':', 'impl', 'FnOnce', '(', '&', 'mut', 'Self', ')', '-', '>', 'Result', '<', 'T', '>', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'body': ['let', 'mut', 'scoped', '=', 'self', '.', 'take_allowance', '(', 'upper', '.', 'visits', ',', 'upper', '.', 'logical_io', ',', 'upper', '.', 'work', ',', 'upper', '.', 'stage', ',', 'upper', '.', 'resident', ',', ')', '.', 'map_err', '(', '|', 'mut', 'error', '|', '{', 'error', '.', 'message', '.', 'insert_str', '(', '0', ',', '"synchronous domain escrow: "', ')', ';', 'error', '}', ')', '?', ';', 'scoped', '.', 'phase', '=', 'self', '.', 'phase', ';', 'let', 'result', '=', 'run', '(', '&', 'mut', 'scoped', ')', ';', 'let', 'unused', '=', 'scoped', '.', 'remaining_allowance', '(', ')', ';', 'require', '(', 'unused', '.', 'visits', '<', '=', 'upper', '.', 'visits', '&', '&', 'unused', '.', 'logical_io', '<', '=', 'upper', '.', 'logical_io', '&', '&', 'unused', '.', 'work', '<', '=', 'upper', '.', 'work', '&', '&', 'unused', '.', 'stage', '<', '=', 'upper', '.', 'stage', '&', '&', 'unused', '.', 'resident', '<', '=', 'upper', '.', 'resident', ',', '"escrow cannot introduce another budget"', ',', ')', '?', ';', 'let', 'mut', 'counters', '=', '[', '0', ';', '8', ']', ';', 'for', '(', 'index', ',', 'count', ')', 'in', 'counters', '.', 'iter_mut', '(', ')', '.', 'enumerate', '(', ')', '{', '*', 'count', '=', 'self', '.', 'visit_attempts', '[', 'index', ']', '.', 'checked_add', '(', 'scoped', '.', 'visit_attempts', '[', 'index', ']', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"escrow visit accounting"', ')', ')', '?', ';', '}', 'let', 'charged', '=', 'self', '.', 'visit_charged', '.', 'checked_add', '(', 'scoped', '.', 'visit_charged', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"escrow charged accounting"', ')', ')', '?', ';', 'let', 'remaining', '=', 'self', '.', 'remaining_allowance', '(', ')', '.', 'checked_add', '(', 'unused', ')', '?', ';', 'self', '.', 'visit_charged', '=', 'charged', ';', 'self', '.', 'visit_attempts', '.', 'copy_from_slice', '(', '&', 'counters', ')', ';', 'self', '.', 'visit_exhausted', '|', '=', 'scoped', '.', 'visit_exhausted', ';', 'self', '.', 'visits', '=', 'remaining', '.', 'visits', ';', 'self', '.', 'logical_io', '=', 'remaining', '.', 'logical_io', ';', 'self', '.', 'work', '=', 'remaining', '.', 'work', ';', 'self', '.', 'staged', '=', 'remaining', '.', 'stage', ';', 'self', '.', 'resident', '=', 'remaining', '.', 'resident', ';', 'result']}, 'Budget.take_allowance': {'attributes': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']'], 'head': ['fn', 'take_allowance', '(', '&', 'mut', 'self', ',', 'visits', ':', 'u64', ',', 'io', ':', 'u64', ',', 'work', ':', 'u64', ',', 'stage', ':', 'u64', ',', 'resident', ':', 'u64', ',', ')', '-', '>', 'Result', '<', 'Self', '>'], 'body': ['if', 'self', '.', 'visits', '<', 'visits', '|', '|', 'self', '.', 'logical_io', '<', 'io', '|', '|', 'self', '.', 'work', '<', 'work', '|', '|', 'self', '.', 'staged', '<', 'stage', '|', '|', 'self', '.', 'resident', '<', 'resident', '{', '#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'resident_trace', ':', ':', 'escrow_failure', '(', 'self', '.', 'phase', ',', '[', 'visits', ',', 'io', ',', 'work', ',', 'stage', ',', 'resident', ']', ',', '[', 'self', '.', 'visits', ',', 'self', '.', 'logical_io', ',', 'self', '.', 'work', ',', 'self', '.', 'staged', ',', 'self', '.', 'resident', ',', ']', ',', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ',', ')', ';', 'return', 'Err', '(', 'budget', '(', 'format', '!', '(', '"job phase escrow unavailable; phase={:?}; requested[visits,logical_io,work,stage,resident]={:?}; remaining[visits,logical_io,work,stage,resident]={:?}"', ',', 'self', '.', 'phase', ',', '[', 'visits', ',', 'io', ',', 'work', ',', 'stage', ',', 'resident', ']', ',', '[', 'self', '.', 'visits', ',', 'self', '.', 'logical_io', ',', 'self', '.', 'work', ',', 'self', '.', 'staged', ',', 'self', '.', 'resident', ']', ',', ')', ')', ')', ';', '}', 'self', '.', 'visits', '-', '=', 'visits', ';', 'self', '.', 'logical_io', '-', '=', 'io', ';', 'self', '.', 'work', '-', '=', 'work', ';', 'self', '.', 'staged', '-', '=', 'stage', ';', 'self', '.', 'resident', '-', '=', 'resident', ';', 'Ok', '(', 'Self', '{', 'phase', ':', 'VisitPhase', ':', ':', 'Other', ',', 'visit_attempts', ':', '[', '0', ';', '8', ']', ',', 'visit_charged', ':', '0', ',', 'visit_exhausted', ':', 'false', ',', 'visits', ',', 'logical_io', ':', 'io', ',', 'work', ',', 'staged', ':', 'stage', ',', 'resident', ',', 'retention', ':', 'self', '.', 'retention', '.', 'clone', '(', ')', ',', 'pack_source', ':', 'self', '.', 'pack_source', '.', 'clone', '(', ')', ',', '}', ')']}, 'Budget.stage': {'attributes': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']'], 'head': ['fn', 'stage', '(', '&', 'mut', 'self', ',', 'n', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'body': ['#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'resident_trace', ':', ':', 'record_stage', '(', 'n', ',', 'self', '.', 'staged', ',', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ')', ';', 'Self', ':', ':', 'take', '(', '&', 'mut', 'self', '.', 'staged', ',', 'n', ',', '"staging"', ')']}, 'Budget.note_decode': {'attributes': [], 'head': ['fn', 'note_decode', '<', 'T', '>', '(', '&', 'self', ',', '_role', ':', 'Role', ',', '_bytes', ':', 'u64', ')'], 'body': ['#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'resident_trace', ':', ':', 'record_decode', '(', 'std', ':', ':', 'any', ':', ':', 'type_name', ':', ':', '<', 'T', '>', '(', ')', ',', '_role', ',', '_bytes', ',', 'self', '.', 'resident', ')', ';']}, 'decode': {'head': ['fn', 'decode', '<', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'bytes', ':', '&', '[', 'u8', ']', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'body': ['let', '(', 'depth', ',', 'items', ',', 'string_bytes', ')', '=', 'profile', '(', 'role', ')', ';', 'let', 'lexical', '=', 'crate', ':', ':', 'history_payloads', ':', ':', 'preflight_transport_lexical_work', '(', 'bytes', ',', 'crate', ':', ':', 'history_payloads', ':', ':', 'TransportJsonLimits', '{', 'bytes', ':', 'role', '.', 'cap', '(', ')', ',', 'depth', ',', 'items', ',', 'work', ':', 'b', '.', 'work', '.', 'min', '(', 'role', '.', 'cap', '(', ')', '.', 'saturating_add', '(', 'items', ')', ')', ',', 'string_bytes', ',', '}', ',', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'b', '.', 'work', '(', 'lexical', ')', '?', ';', 'let', 'parse_and_compare', '=', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '.', 'checked_mul', '(', '2', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"decode pass overflow"', ')', ')', '?', ';', 'b', '.', 'work', '(', 'parse_and_compare', ')', '?', ';', 'b', '.', 'note_decode', ':', ':', '<', 'T', '>', '(', 'role', ',', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', ';', 'let', 'decode_error', '=', '|', 'mut', 'error', ':', 'crate', ':', ':', 'ProjectCommandError', '|', '{', 'error', '.', 'message', '.', 'push_str', '(', '&', 'format', '!', '(', '"; decode role={role:?}; type={}; bytes={}"', ',', 'std', ':', ':', 'any', ':', ':', 'type_name', ':', ':', '<', 'T', '>', '(', ')', ',', 'bytes', '.', 'len', '(', ')', ',', ')', ')', ';', 'error', '}', ';', 'b', '.', 'resident', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '.', 'map_err', '(', '&', 'decode_error', ')', '?', ';', 'if', 'role', '=', '=', 'Role', ':', ':', 'ImportProof', '{', 'let', 'native', '=', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '.', 'checked_mul', '(', '3', '2', ')', '.', 'and_then', '(', '|', 'n', '|', 'n', '.', 'checked_add', '(', '6', '5', '5', '3', '6', ')', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"ImportProof decode native upper"', ')', ')', '?', ';', 'b', '.', 'work', '(', 'native', ')', '?', ';', 'b', '.', 'stage', '(', 'native', ')', '?', ';', 'b', '.', 'resident', '(', 'native', ')', '.', 'map_err', '(', 'decode_error', ')', '?', ';', '}', 'if', 'role', '=', '=', 'Role', ':', ':', 'Folders', '|', '|', 'role', '=', '=', 'Role', ':', ':', 'ResourceArchive', '{', 'let', 'actual_items', '=', 'lexical', '.', 'checked_sub', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"folder lexical item count"', ')', ')', '?', ';', 'crate', ':', ':', 'history', ':', ':', 'reference_folders', ':', ':', 'reserve_decode_nodes', '(', 'actual_items', ',', 'b', ')', '?', ';', '}', 'let', 'value', ':', 'T', '=', 'serde_json', ':', ':', 'from_slice', '(', 'bytes', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'let', 'mut', 'compare', '=', 'Compare', '{', 'bytes', ',', 'at', ':', '0', '}', ';', 'serde_json', ':', ':', 'to_writer', '(', '&', 'mut', 'compare', ',', '&', 'value', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'require', '(', 'compare', '.', 'at', '=', '=', 'bytes', '.', 'len', '(', ')', ',', '"noncanonical object suffix"', ')', '?', ';', 'Ok', '(', 'value', ')'], 'attributes': []}, 'encode_object': {'head': ['fn', 'encode_object', '<', 'T', ':', 'Serialize', '>', '(', 'envelope', ':', '&', 'Envelope', '<', 'T', '>', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'body': ['let', 'role', '=', 'envelope', '.', 'role', ';', 'require', '(', 'role', '!', '=', 'Role', ':', ':', 'RawBody', ',', '"raw body needs byte path"', ')', '?', ';', 'let', 'cap', '=', 'role', '.', 'cap', '(', ')', ';', 'let', 'limits', '=', 'binary_limits', '(', 'role', ')', ';', 'let', 'native_work', '=', 'crate', ':', ':', 'recovery_record_transport', ':', ':', 'audit_native_json', '(', 'envelope', ',', 'cap', ',', 'limits', '.', 'depth', '+', '1', ',', 'limits', '.', 'items', ',', 'b', '.', 'work', ',', ')', '?', ';', 'b', '.', 'work', '(', 'native_work', ')', '?', ';', 'let', 'mut', 'count', '=', 'Count', '{', 'count', ':', '0', ',', 'cap', ':', 'cap', '.', 'min', '(', 'b', '.', 'work', ')', ',', '}', ';', 'binary', ':', ':', 'write_object', '(', '&', 'mut', 'count', ',', 'envelope', ',', 'limits', ')', '.', 'map_err', '(', 'binary_error', ')', '?', ';', 'b', '.', 'work', '(', 'count', '.', 'count', ')', '?', ';', 'b', '.', 'stage', '(', 'count', '.', 'count', ')', '?', ';', 'b', '.', 'work', '(', 'count', '.', 'count', ')', '?', ';', 'let', 'len', '=', 'usize', ':', ':', 'try_from', '(', 'count', '.', 'count', ')', '.', 'map_err', '(', '|', '_', '|', 'budget', '(', '"binary object length"', ')', ')', '?', ';', 'let', 'mut', 'bytes', '=', 'Vec', ':', ':', 'new', '(', ')', ';', 'bytes', '.', 'try_reserve_exact', '(', 'len', ')', '.', 'map_err', '(', '|', '_', '|', 'budget', '(', '"binary object allocation"', ')', ')', '?', ';', 'let', 'mut', 'output', '=', 'Buffer', '{', 'bytes', ',', 'cap', ':', 'len', '}', ';', 'binary', ':', ':', 'write_object', '(', '&', 'mut', 'output', ',', 'envelope', ',', 'limits', ')', '.', 'map_err', '(', 'binary_error', ')', '?', ';', 'require', '(', 'output', '.', 'bytes', '.', 'len', '(', ')', '=', '=', 'len', ',', '"unstable binary serializer"', ')', '?', ';', 'Ok', '(', 'output', '.', 'bytes', ')']}, 'measure_payload_for_role': {'head': ['fn', 'measure_payload_for_role', '<', 'T', ':', 'Serialize', '+', '?', 'Sized', '>', '(', 'value', ':', '&', 'T', ',', 'role', ':', 'Role', ',', 'cap', ':', 'u64', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'u64', '>'], 'body': ['require', '(', 'role', '!', '=', 'Role', ':', ':', 'RawBody', '&', '&', 'cap', '>', '0', '&', '&', 'cap', '<', '=', 'role', '.', 'cap', '(', ')', ',', '"typed payload size cap"', ',', ')', '?', ';', 'let', 'limits', '=', 'binary_limits', '(', 'role', ')', ';', 'let', 'native_work', '=', 'crate', ':', ':', 'recovery_record_transport', ':', ':', 'audit_native_json', '(', 'value', ',', 'role', '.', 'cap', '(', ')', ',', 'limits', '.', 'depth', ',', 'limits', '.', 'items', ',', 'b', '.', 'work', ',', ')', '?', ';', 'b', '.', 'work', '(', 'native_work', ')', '?', ';', 'let', 'mut', 'count', '=', 'Count', '{', 'count', ':', '0', ',', 'cap', ':', 'cap', '.', 'min', '(', 'b', '.', 'work', ')', ',', '}', ';', 'binary', ':', ':', 'write_payload', '(', '&', 'mut', 'count', ',', 'value', ',', 'limits', ')', '.', 'map_err', '(', 'binary_error', ')', '?', ';', 'b', '.', 'work', '(', 'count', '.', 'count', ')', '?', ';', 'Ok', '(', 'count', '.', 'count', ')']}, 'Budget.bind_pack': {'head': ['fn', 'bind_pack', '(', '&', 'mut', 'self', ',', 'head', ':', '&', 'Head', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'body': ['let', 'root', '=', 'head', '.', 'pack_index', '.', 'ok_or_else', '(', '|', '|', 'invalid', '(', '"missing HEAD pack index"', ')', ')', '?', ';', 'if', 'let', 'Some', '(', 'PackSource', ':', ':', 'Published', '(', 'reader', ')', ')', '=', '&', 'self', '.', 'pack_source', '&', '&', 'reader', '.', 'project', '=', '=', 'head', '.', 'project', '&', '&', 'reader', '.', 'root', '=', '=', 'root', '{', 'return', 'Ok', '(', '(', ')', ')', ';', '}', 'self', '.', 'pack_source', '=', 'Some', '(', 'PackSource', ':', ':', 'Published', '(', 'Arc', ':', ':', 'new', '(', 'PackReader', '{', 'project', ':', 'head', '.', 'project', ',', 'root', ',', 'pages', ':', 'pack_store', ':', ':', 'PageCache', ':', ':', 'default', '(', ')', ',', '}', ')', ')', ')', ';', 'Ok', '(', '(', ')', ')']}, 'Budget.pack_is_bound': {'head': ['fn', 'pack_is_bound', '(', '&', 'self', ')', '-', '>', 'bool'], 'body': ['match', '&', 'self', '.', 'pack_source', '{', 'Some', '(', 'PackSource', ':', ':', 'Published', '(', '_', ')', ')', '=', '>', 'true', ',', '_', '=', '>', 'false', ',', '}']}, 'read_raw_with_context': {'head': ['fn', 'read_raw_with_context', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'body': ['reference', '.', 'check', '(', 'project', ',', 'role', ')', '?', ';', 'context', '.', 'check', '(', 'reference', '.', 'length', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'b', '.', 'visit', '(', ')', '?', ';', 'b', '.', 'io', '(', 'reference', '.', 'length', ')', '?', ';', 'b', '.', 'stage', '(', 'reference', '.', 'length', ')', '?', ';', 'b', '.', 'work', '(', 'reference', '.', 'length', ')', '?', ';', 'let', 'bounded', '=', 'context', '.', 'clone', '(', ')', '.', 'with_budget', '(', 'reference', '.', 'length', ')', ';', 'let', 'bytes', '=', 'if', 'role', '=', '=', 'Role', ':', ':', 'PublicationPlan', '{', 'let', 'path', '=', 'pack_store', ':', ':', 'plan_path', '(', 'reference', '.', 'digest', ',', 'false', ')', '?', ';', '#', '[', 'cfg', '(', 'test', ')', ']', 'let', 'path', '=', 'match', 'storage', '.', 'metadata_async', '(', '&', 'path', ')', '.', 'await', '{', 'Err', '(', 'StorageError', ':', ':', 'NotFound', '(', '_', ')', ')', '=', '>', '{', 'crate', ':', ':', 'publication', ':', ':', 'resource_object_path', '(', 'reference', '.', 'digest', ')', '.', 'map_err', '(', 'io', ')', '?', '}', '_', '=', '>', 'path', ',', '}', ';', 'read_loose_record', '(', 'storage', ',', '&', 'path', ',', 'reference', ',', '&', 'bounded', ')', '.', 'await', '?', '}', 'else', '{', 'match', 'pack_source', '(', 'storage', ',', 'b', ')', '.', 'await', '?', '{', 'PackSource', ':', ':', 'Published', '(', 'reader', ')', '=', '>', '{', 'require', '(', 'reader', '.', 'project', '=', '=', 'project', ',', '"packed index project identity"', ')', '?', ';', 'let', 'location', '=', 'reader', '.', 'pages', '.', 'locate_with_context', '(', 'storage', ',', 'reader', '.', 'root', ',', 'reference', '.', 'digest', ',', 'b', ',', 'context', ')', '.', 'await', '?', '.', 'ok_or_else', '(', '|', '|', 'invalid', '(', '"object digest missing from HEAD pack index"', ')', ')', '?', ';', 'require', '(', 'location', '.', 'length', '=', '=', 'reference', '.', 'length', ',', '"packed object logical length"', ',', ')', '?', ';', 'pack_store', ':', ':', 'read_record', '(', 'storage', ',', 'location', ',', 'reference', '.', 'digest', ',', '&', 'bounded', ')', '.', 'await', '?', '}', '#', '[', 'cfg', '(', 'test', ')', ']', 'PackSource', ':', ':', 'Fixture', '=', '>', '{', 'let', 'path', '=', 'crate', ':', ':', 'publication', ':', ':', 'resource_object_path', '(', 'reference', '.', 'digest', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'read_loose_record', '(', 'storage', ',', '&', 'path', ',', 'reference', ',', '&', 'bounded', ')', '.', 'await', '?', '}', '}', '}', ';', 'context', '.', 'check', '(', '0', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'if', 'let', 'Some', '(', 'capture', ')', '=', '&', 'b', '.', 'retention', '{', 'capture', '.', 'record', '(', 'reference', ')', '?', ';', '}', 'Ok', '(', 'bytes', ')']}, 'read_loose_record': {'head': ['fn', 'read_loose_record', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'path', ':', '&', 'VirtualPath', ',', 'reference', ':', '&', 'ObjectRef', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'body': ['let', 'bytes', '=', 'storage', '.', 'read_if_length_matches_async', '(', 'path', ',', 'reference', '.', 'length', ',', 'context', ')', '.', 'await', '.', 'map_err', '(', 'io', ')', '?', '.', 'ok_or_else', '(', '|', '|', 'invalid', '(', '"CAS logical length"', ')', ')', '?', ';', 'require', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', '=', '=', 'reference', '.', 'length', '&', '&', 'BlobId', ':', ':', 'for_bytes', '(', '&', 'bytes', ')', '=', '=', 'reference', '.', 'digest', ',', '"CAS original byte identity"', ',', ')', '?', ';', 'Ok', '(', 'bytes', ')']}, 'read_control_plan': {'head': ['fn', 'read_control_plan', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'creation', ':', 'bool', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'PublicationPlan', '>'], 'body': ['reference', '.', 'check', '(', 'project', ',', 'Role', ':', ':', 'PublicationPlan', ')', '?', ';', 'b', '.', 'visit', '(', ')', '?', ';', 'b', '.', 'io', '(', 'reference', '.', 'length', ')', '?', ';', 'b', '.', 'stage', '(', 'reference', '.', 'length', ')', '?', ';', 'b', '.', 'work', '(', 'reference', '.', 'length', ')', '?', ';', 'let', 'path', '=', 'pack_store', ':', ':', 'plan_path', '(', 'reference', '.', 'digest', ',', 'creation', ')', '?', ';', '#', '[', 'cfg', '(', 'test', ')', ']', 'let', 'path', '=', 'match', 'storage', '.', 'metadata_async', '(', '&', 'path', ')', '.', 'await', '{', 'Err', '(', 'StorageError', ':', ':', 'NotFound', '(', '_', ')', ')', '=', '>', '{', 'crate', ':', ':', 'publication', ':', ':', 'resource_object_path', '(', 'reference', '.', 'digest', ')', '.', 'map_err', '(', 'io', ')', '?', '}', '_', '=', '>', 'path', ',', '}', ';', 'let', 'bytes', '=', 'read_loose_record', '(', 'storage', ',', '&', 'path', ',', 'reference', ',', '&', 'OperationContext', ':', ':', 'default', '(', ')', '.', 'with_budget', '(', 'reference', '.', 'length', ')', ',', ')', '.', 'await', '?', ';', 'decode_envelope', '(', '&', 'bytes', ',', 'project', ',', 'Role', ':', ':', 'PublicationPlan', ',', 'b', ')']}, 'pack_source': {'head': ['fn', 'pack_source', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'b', ':', '&', 'mut', 'Budget', ')', '-', '>', 'Result', '<', 'PackSource', '>'], 'body': ['if', 'let', 'Some', '(', 'source', ')', '=', '&', 'b', '.', 'pack_source', '{', 'return', 'Ok', '(', 'source', '.', 'clone', '(', ')', ')', ';', '}', 'let', 'Some', '(', 'bytes', ')', '=', 'head_bytes', '(', 'storage', ')', '.', 'await', '?', 'else', '{', '#', '[', 'cfg', '(', 'test', ')', ']', '{', 'return', 'Ok', '(', 'PackSource', ':', ':', 'Fixture', ')', ';', '}', '#', '[', 'cfg', '(', 'not', '(', 'test', ')', ')', ']', 'return', 'Err', '(', 'invalid', '(', '"packed object read without a published HEAD"', ')', ')', ';', '}', ';', 'b', '.', 'io', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '?', ';', 'let', 'head', ':', 'Head', '=', 'decode', '(', '&', 'bytes', ',', 'Role', ':', ':', 'PublicationPlan', ',', 'b', ')', '?', ';', 'head', '.', 'validate', '(', ')', '?', ';', 'b', '.', 'bind_pack', '(', '&', 'head', ')', '?', ';', 'b', '.', 'pack_source', '.', 'clone', '(', ')', '.', 'ok_or_else', '(', '|', '|', 'invalid', '(', '"missing packed read source"', ')', ')']}, 'object_length': {'head': ['fn', 'object_length', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'digest', ':', 'BlobId', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'u64', '>'], 'body': ['match', 'pack_source', '(', 'storage', ',', 'b', ')', '.', 'await', '?', '{', 'PackSource', ':', ':', 'Published', '(', 'reader', ')', '=', '>', '{', 'require', '(', 'reader', '.', 'project', '=', '=', 'project', ',', '"packed index project identity"', ')', '?', ';', 'let', 'location', '=', 'reader', '.', 'pages', '.', 'locate', '(', 'storage', ',', 'reader', '.', 'root', ',', 'digest', ',', 'b', ')', '.', 'await', '?', '.', 'ok_or_else', '(', '|', '|', 'invalid', '(', '"object digest missing from HEAD pack index"', ')', ')', '?', ';', 'require', '(', 'location', '.', 'length', '<', '=', 'role', '.', 'cap', '(', ')', ',', '"packed object role length"', ')', '?', ';', 'Ok', '(', 'location', '.', 'length', ')', '}', '#', '[', 'cfg', '(', 'test', ')', ']', 'PackSource', ':', ':', 'Fixture', '=', '>', '{', 'let', 'path', '=', 'crate', ':', ':', 'publication', ':', ':', 'resource_object_path', '(', 'digest', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'let', 'meta', '=', 'storage', '.', 'metadata_async', '(', '&', 'path', ')', '.', 'await', '.', 'map_err', '(', 'io', ')', '?', ';', 'require', '(', '!', 'meta', '.', 'is_directory', '&', '&', 'meta', '.', 'len', '>', '0', '&', '&', 'meta', '.', 'len', '<', '=', 'role', '.', 'cap', '(', ')', ',', '"CAS object role length"', ',', ')', '?', ';', 'Ok', '(', 'meta', '.', 'len', ')', '}', '}']}, 'read_raw_with_pending': {'head': ['fn', 'read_raw_with_pending', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'pending', ':', 'Option', '<', '&', 'ObjectBatch', '>', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'body': ['let', 'Some', '(', 'bytes', ')', '=', 'pending', '.', 'and_then', '(', '|', 'objects', '|', 'objects', '.', 'objects', '.', 'get', '(', '&', 'reference', '.', 'digest', ')', ')', 'else', '{', 'return', 'read_raw', '(', 'storage', ',', 'reference', ',', 'project', ',', 'role', ',', 'b', ')', '.', 'await', ';', '}', ';', 'reference', '.', 'check', '(', 'project', ',', 'role', ')', '?', ';', 'b', '.', 'visit', '(', ')', '?', ';', 'b', '.', 'io', '(', 'reference', '.', 'length', ')', '?', ';', 'b', '.', 'stage', '(', 'reference', '.', 'length', ')', '?', ';', 'b', '.', 'work', '(', 'reference', '.', 'length', ')', '?', ';', 'require', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', '=', '=', 'reference', '.', 'length', '&', '&', 'BlobId', ':', ':', 'for_bytes', '(', 'bytes', ')', '=', '=', 'reference', '.', 'digest', ',', '"pending object original byte identity"', ',', ')', '?', ';', 'if', 'let', 'Some', '(', 'capture', ')', '=', '&', 'b', '.', 'retention', '{', 'capture', '.', 'record', '(', 'reference', ')', '?', ';', '}', 'Ok', '(', 'bytes', '.', 'to_vec', '(', ')', ')']}, 'read_packed_resource': {'head': ['fn', 'read_packed_resource', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'project', ':', 'ProjectId', ',', 'digest', ':', 'BlobId', ',', 'length', ':', 'u64', ',', 'b', ':', '&', 'mut', 'Budget', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'body': ['let', 'reference', '=', 'ObjectRef', '{', 'role', ':', 'Role', ':', ':', 'RawBody', ',', 'version', ':', 'VERSION', ',', 'project', ',', 'digest', ',', 'length', ',', '}', ';', 'read_raw_with_context', '(', 'storage', ',', '&', 'reference', ',', 'project', ',', 'Role', ':', ':', 'RawBody', ',', 'b', ',', 'context', ')', '.', 'await']}}
# Authored literals, never learned from the source being checked. Updating this
# profile is a manual source-review action, not part of checking or CI.
_EPH_DECLARATION_PROFILE = {'project/src/reference_format.rs': [{'kind': 'mod', 'head': ['mod', 'closure', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'codec', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'declared', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'native_allocation', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'declared', ':', ':', '{', 'ByteVerifiedCache', ',', 'VerifiedDeclared', ',', 'verify_declared', '}', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'control_reservation', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'control_reservation', ':', ':', 'ControlReservation', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'creation', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'creation', ':', ':', '{', 'CreationRegistry', ',', 'RegisteredTemplate', ',', 'populate', 'as', 'populate_template', '}', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'flush', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'history', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'history_ledger', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'live_source', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'read_lineage', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'flush', ':', ':', '{', 'FrozenFlush', ',', 'PreparedFlush', ',', 'notify_lane', ',', 'read_mixed', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'history_ledger', ':', ':', '{', 'HistoryLedger', ',', 'reserve_reuse_tree_insert', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'live_source', ':', ':', '{', 'LiveSource', ',', 'ProjectionSource', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'read_lineage', ':', ':', '{', 'PhysicalReadCapture', ',', 'PhysicalReadObservation', '}', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'index', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'load', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'load', ':', ':', '{', 'CleanSavedEntrypointSource', ',', 'verify_resource_archive_context', '}', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'open_preview', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'pack_store', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'pack_store', ':', ':', 'collectible_path_digest', ';'], 'attributes': ['#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']']}, {'kind': 'use', 'head': ['use', 'pack_store', ':', ':', 'stage_packed_records_for_test', ';'], 'attributes': ['#', '[', 'cfg', '(', 'feature', '=', '"packed-object-test-support"', ')', ']']}, {'kind': 'mod', 'head': ['mod', 'publication', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'quota_set', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'quota_set', ':', ':', 'QuotaSet', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'result_budget', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'retained_reservation', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'retention', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'runtime', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'wal_budget', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'wal_projection', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'wal_reservation', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'warm_image_lookup', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'load', ':', ':', 'open', 'as', 'load', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'load', ':', ':', '{', 'Loaded', 'as', 'ReferenceLoaded', ',', 'open_with_budget', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'result_budget', ':', ':', '{', 'admit', 'as', 'admit_result_details', ',', 'admit_facts', 'as', 'admit_result_facts', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'wal_budget', ':', ':', 'admit', 'as', 'admit_wal_refs', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'wal_projection', ':', ':', '{', 'FrozenPrefixProjection', ',', 'PrefixProjectionCarrier', ',', 'ProjectionBudgets', ',', 'ProjectionStep', ',', 'ReferenceProjectionCompletion', ',', 'WalProjectionJob', ',', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'wal_reservation', ':', ':', '{', 'PendingReservations', ',', 'ProjectedEvent', ',', 'WalReservation', '}', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'resource_archive', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'save_replay', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'save_witness', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'resource_archive', ':', ':', 'read_mixed_raw', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'save_witness', ':', ':', '{', 'VerifiedResourceSource', ',', 'verify_full_source_publication', ',', 'verify_resource_source', ',', '}', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'saved_anchor', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'save_replay', ':', ':', '{', 'AssetPathsReplay', ',', 'SaveReplayKind', ',', 'interpret_effect', 'as', 'interpret_save_effect', ',', 'step', 'as', 'replay_save_step', ',', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'saved_anchor', ':', ':', '{', 'canonical_author_content', ',', 'saved_content_reference', ',', 'verify_auxiliary', ',', 'verify_saved_image', ',', '}', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'schema', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'codec', ':', ':', 'inspect_packed_object_for_test', ';'], 'attributes': ['#', '[', 'cfg', '(', 'any', '(', 'test', ',', 'feature', '=', '"packed-object-test-support"', ')', ')', ']']}, {'kind': 'use', 'head': ['use', 'codec', ':', ':', '{', 'Budget', ',', 'BudgetAllowance', ',', 'JsonShapeBounds', ',', 'LockedProjectionBudgets', ',', 'ObjectBatch', ',', 'RegularEventProjectionCommitment', ',', 'RegularWalShape', ',', 'VisitPhase', ',', 'decode', ',', 'encode', ',', 'measure_payload_for_role', ',', 'read_packed_resource', ',', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'flush', ':', ':', 'Lane', 'as', 'PublicationLane', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'history', ':', ':', '{', 'HistoryProjection', ',', 'StoredEntry', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'index', ':', ':', '{', 'Index', ',', 'IndexProjectionStepper', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'publication', ':', ':', 'CreationPublicationPlan', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'publication', ':', ':', '{', 'ConfirmedHead', ',', 'PreparedPublication', ',', 'PublicationFence', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'publication', ':', ':', '{', 'ProjectExclusiveBackendWriter', ',', 'ProjectReferenceWriterGuard', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'runtime', ':', ':', '{', 'AcceptedEventFacts', ',', 'DomainFullSource', ',', 'DomainStage', ',', 'HistoryAdmissionTask', ',', 'PreparedEvent', ',', 'Runtime', ',', 'adapter', ',', 'descriptor', ',', 'stage_domain_full', ',', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'schema', ':', ':', '*', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'crate', ':', ':', '{', 'ProjectCommandError', ',', 'ProjectErrorCode', '}', ';'], 'attributes': []}, {'kind': 'type', 'head': ['type', 'Result', '<', 'T', '>', '=', 'std', ':', ':', 'result', ':', ':', 'Result', '<', 'T', ',', 'ProjectCommandError', '>', ';'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'invalid', '(', 'text', ':', 'impl', 'Into', '<', 'String', '>', ')', '-', '>', 'ProjectCommandError'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'budget', '(', 'text', ':', 'impl', 'Into', '<', 'String', '>', ')', '-', '>', 'ProjectCommandError'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'io', '(', 'error', ':', 'impl', 'std', ':', ':', 'fmt', ':', ':', 'Display', ')', '-', '>', 'ProjectCommandError'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'require', '(', 'ok', ':', 'bool', ',', 'text', ':', '&', 'str', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'descriptor_matches', '(', 'actual', ':', '&', 'CodecIdentity', ',', 'expected', ':', '&', 'CodecIdentity', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'author_binding', '(', 'request', ':', '&', 'crate', ':', ':', 'ProjectSessionEditRequest', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'db', ':', ':', 'BlobId', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'derive_domain_allocation', '(', 'project', ':', 'db', ':', ':', 'ProjectId', ',', 'request', ':', '&', 'crate', ':', ':', 'ProjectCommandRequest', ',', 'binding', ':', 'db', ':', ':', 'BlobId', ',', 'owner', ':', 'db', ':', ':', 'AssetId', ',', 'before', ':', 'ImageId', ',', ')', '-', '>', 'cell_id', ':', ':', 'CellId'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'derive_image', '(', 'project', ':', 'db', ':', ':', 'ProjectId', ',', 'request', ':', '&', 'crate', ':', ':', 'ProjectCommandRequest', ',', 'binding', ':', 'db', ':', ':', 'BlobId', ',', 'owner', ':', 'db', ':', ':', 'AssetId', ',', 'before', ':', 'ImageId', ',', ')', '-', '>', 'ImageId'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'derive_change', '(', 'project', ':', 'db', ':', ':', 'ProjectId', ',', 'request', ':', '&', 'crate', ':', ':', 'ProjectCommandRequest', ',', 'binding', ':', 'db', ':', ':', 'BlobId', ',', 'owner', ':', 'db', ':', ':', 'AssetId', ',', 'before', ':', 'ImageId', ',', ')', '-', '>', 'db', ':', ':', 'ChangeSetId'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'save_binding', '(', 'request', ':', '&', 'crate', ':', ':', 'ProjectCommandRequest', ',', 'expected', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'history', ':', 'SavePolicy', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'db', ':', ':', 'BlobId', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'frozen_save_binding', '(', 'input', ':', 'db', ':', ':', 'BlobId', ',', 'source', ':', '&', 'ObjectRef', ',', 'owners', ':', '&', '[', 'db', ':', ':', 'AssetId', ']', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'db', ':', ':', 'BlobId', '>'], 'attributes': []}], 'project/src/reference_format/schema.rs': [{'kind': 'use', 'head': ['use', 'super', ':', ':', '*', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'db', ':', ':', '{', 'AssetId', ',', 'AssetRevisionId', ',', 'BlobId', ',', 'ChangeSetId', ',', 'ProjectId', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'serde', ':', ':', '{', 'Deserialize', ',', 'Serialize', '}', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'FORMAT', ':', '&', 'str', '=', '"cell-packed-project"', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'VERSION', ':', 'u32', '=', '1', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'CONTROL_BYTES', ':', 'u64', '=', '1', '0', '2', '4', '*', '1', '0', '2', '4', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'DATA_BYTES', ':', 'u64', '=', '6', '4', '*', '1', '0', '2', '4', '*', '1', '0', '2', '4', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'HISTORY_BYTES', ':', 'u64', '=', '6', '4', '*', '1', '0', '2', '4', '*', '1', '0', '2', '4', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'HISTORY_COUNT', ':', 'u64', '=', '1', '0', '0', '0', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'MAX_ACTIVE_AUTHORS', ':', 'usize', '=', '1', '6', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'MAX_OWNER_SET_DIFFERENCES', ':', 'usize', '=', '2', '*', 'MAX_ACTIVE_AUTHORS', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'MAX_KNOWN_RESOURCE_IDENTITIES', ':', 'usize', '=', '2', '0', '4', '8', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'image_identity'], 'attributes': [], 'body': ['use', 'std', ':', ':', 'result', ':', ':', 'Result', ';', 'cell_id', ':', ':', 'define_id', '!', '(', 'pub', 'struct', 'ImageId', '(', '"authorimage"', ')', ')', ';']}, {'kind': 'use', 'head': ['use', 'image_identity', ':', ':', 'ImageId', ';'], 'attributes': []}, {'kind': 'enum', 'head': ['enum', 'Role'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Copy', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Ord', ',', 'PartialOrd', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ')', ']'], 'body': ['RawBody', ',', 'Catalog', ',', 'Settings', ',', 'Folders', ',', 'ResourceArchive', ',', 'PublishedCommit', ',', 'Image', ',', 'IndexNode', ',', 'AuthorOwner', ',', 'SavedOwner', ',', 'HistoryEntry', ',', 'Effect', ',', 'Delta', ',', 'Diff', ',', 'Request', ',', 'ImportProof', ',', 'HistoryNode', ',', 'HistoryRoot', ',', 'TerminalResult', ',', 'StateRoot', ',', 'WalFrame', ',', 'Checkpoint', ',', 'PublicationPlan', ',']}, {'kind': 'impl', 'head': ['impl', 'Role'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'cap', '(', 'self', ')', '-', '>', 'u64'], 'attributes': []}]}, {'kind': 'struct', 'head': ['struct', 'ObjectRef'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'role', ':', 'Role', ',', 'pub', 'version', ':', 'u32', ',', 'pub', 'project', ':', 'ProjectId', ',', 'pub', 'digest', ':', 'BlobId', ',', 'pub', 'length', ':', 'u64', ',']}, {'kind': 'impl', 'head': ['impl', 'ObjectRef'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'check', '(', '&', 'self', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}]}, {'kind': 'struct', 'head': ['struct', 'Envelope', '<', 'T', '>'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'role', ':', 'Role', ',', 'pub', 'version', ':', 'u32', ',', 'pub', 'project', ':', 'ProjectId', ',', 'pub', 'payload', ':', 'T', ',']}, {'kind': 'type', 'head': ['type', 'Bootstrap', '=', 'db', ':', ':', 'ProjectBootstrap', ';'], 'attributes': []}, {'kind': 'enum', 'head': ['enum', 'Phase'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ')', ']'], 'body': ['Ready', ',', 'Intent', ',']}, {'kind': 'struct', 'head': ['struct', 'HeadView'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'published_commit', ':', 'ObjectRef', ',', 'pub', 'checkpoint', ':', 'ObjectRef', ',', 'pub', 'wal_epoch', ':', 'crate', ':', ':', 'ProjectEditSessionId', ',', 'pub', 'covered_sequence', ':', 'u64', ',', 'pub', 'covered_frame_id', ':', 'Option', '<', 'BlobId', '>', ',', 'pub', 'last_sequence', ':', 'u64', ',', 'pub', 'wal_tip', ':', 'Option', '<', 'ObjectRef', '>', ',']}, {'kind': 'const', 'head': ['const', 'HEAD_COLLECTION_VERSION', ':', 'u32', '=', '1', ';'], 'attributes': []}, {'kind': 'enum', 'head': ['enum', 'ReaderProtocol'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Copy', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ')', ']'], 'body': ['PackedV1', ',']}, {'kind': 'struct', 'head': ['struct', 'Head'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'format', ':', 'String', ',', 'pub', 'version', ':', 'u32', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'reader_protocol', ':', 'Option', '<', 'ReaderProtocol', '>', ',', 'pub', 'project', ':', 'ProjectId', ',', 'pub', 'phase', ':', 'Phase', ',', 'pub', 'storage_generation', ':', 'u64', ',', 'pub', 'pack_index', ':', 'Option', '<', 'BlobId', '>', ',', 'pub', 'root_view', ':', 'HeadView', ',', 'pub', 'pending_plan', ':', 'Option', '<', 'ObjectRef', '>', ',']}, {'kind': 'impl', 'head': ['impl', 'Head'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'supports_object_collection', '(', '&', 'self', ')', '-', '>', 'bool'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'same_reader_protocol', '(', '&', 'self', ',', 'other', ':', '&', 'Self', ')', '-', '>', 'bool'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'validate', '(', '&', 'self', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}]}, {'kind': 'struct', 'head': ['struct', 'IndexRoot'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'tree', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'count', ':', 'u64', ',']}, {'kind': 'enum', 'head': ['enum', 'IndexNode'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ',', 'deny_unknown_fields', ')', ']'], 'body': ['Leaf', '{', 'entries', ':', 'Vec', '<', '(', 'String', ',', 'ObjectRef', ')', '>', ',', '}', ',', 'Branch', '{', 'left', ':', 'ObjectRef', ',', 'right', ':', 'ObjectRef', ',', 'split_key', ':', 'String', ',', 'min_key', ':', 'String', ',', 'max_key', ':', 'String', ',', 'count', ':', 'u64', ',', 'height', ':', 'u32', ',', '}', ',']}, {'kind': 'struct', 'head': ['struct', 'CodecIdentity'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'domain', ':', 'String', ',', 'pub', 'canonical_codec', ':', 'String', ',', 'pub', 'canonical_version', ':', 'u32', ',', 'pub', 'working_schema', ':', 'String', ',', 'pub', 'delta_version', ':', 'u32', ',']}, {'kind': 'enum', 'head': ['enum', 'Representation'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ',', 'deny_unknown_fields', ')', ']'], 'body': ['Full', '{', 'body', ':', 'ObjectRef', ',', 'semantic_digest', ':', 'BlobId', ',', '}', ',', 'Delta', '{', 'base', ':', 'ImageId', ',', 'delta', ':', 'ObjectRef', ',', 'reverse', ':', 'bool', ',', '}', ',']}, {'kind': 'struct', 'head': ['struct', 'Image'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'pinned_content', ':', 'Vec', '<', 'db', ':', ':', 'BlobReference', '>', ',', 'pub', 'auxiliary', ':', 'Vec', '<', 'db', ':', ':', 'BlobReference', '>', ',', 'pub', 'author_revision', ':', 'u64', ',', 'pub', 'id', ':', 'ImageId', ',', 'pub', 'owner', ':', 'AssetId', ',', 'pub', 'codec', ':', 'CodecIdentity', ',', 'pub', 'representation', ':', 'Representation', ',']}, {'kind': 'struct', 'head': ['struct', 'AuthorOwner'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'pinned_content', ':', 'Vec', '<', 'db', ':', ':', 'BlobReference', '>', ',', 'pub', 'auxiliary', ':', 'Vec', '<', 'db', ':', ':', 'BlobReference', '>', ',', 'pub', 'owner', ':', 'AssetId', ',', 'pub', 'image', ':', 'ImageId', ',', 'pub', 'revision', ':', 'u64', ',']}, {'kind': 'struct', 'head': ['struct', 'SavedOwner'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'author_revision', ':', 'u64', ',', 'pub', 'owner', ':', 'AssetId', ',', 'pub', 'image', ':', 'ImageId', ',', 'pub', 'revision', ':', 'AssetRevisionId', ',', 'pub', 'updated_at', ':', 'chrono', ':', ':', 'DateTime', '<', 'chrono', ':', ':', 'Utc', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'Folders'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'paths', ':', 'Vec', '<', 'db', ':', ':', 'AssetPath', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'FoldersSelectionChange'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'before', ':', 'ObjectRef', ',', 'pub', 'after', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'ResourceArchive'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'entries', ':', 'Vec', '<', 'ResourceArchiveEntry', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'ResourceArchiveEntry'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'target', ':', 'crate', ':', ':', 'ProjectEntryRef', ',', 'pub', 'folders', ':', 'Vec', '<', 'db', ':', ':', 'AssetPath', '>', ',', 'pub', 'assets', ':', 'Vec', '<', 'db', ':', ':', 'AssetRecord', '>', ',', 'pub', 'dependencies', ':', 'Vec', '<', 'db', ':', ':', 'DependencyEdge', '>', ',', 'pub', 'entrypoints', ':', 'std', ':', ':', 'collections', ':', ':', 'BTreeMap', '<', 'String', ',', 'AssetId', '>', ',', 'pub', 'owners', ':', 'Vec', '<', 'ArchivedResourceOwner', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'ArchivedResourceOwner'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'author', ':', 'AuthorOwner', ',', 'pub', 'codec', ':', 'CodecIdentity', ',', 'pub', 'image', ':', 'ObjectRef', ',', 'pub', 'dirty_at_delete', ':', 'bool', ',']}, {'kind': 'struct', 'head': ['struct', 'ResourceMetadataRoots'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'catalog', ':', 'ObjectRef', ',', 'pub', 'folders', ':', 'ObjectRef', ',', 'pub', 'archive', ':', 'ObjectRef', ',', 'pub', 'settings', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'ResourceImageProof'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'owner', ':', 'AssetId', ',', 'pub', 'image', ':', 'ImageId', ',', 'pub', 'reference', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'ResourceContentProof'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'blob_role', ':', 'String', ',', 'pub', 'owner', ':', 'AssetId', ',', '#', '[', 'serde', '(', 'deserialize_with', '=', '"required_option"', ')', ']', 'pub', 'revision', ':', 'Option', '<', 'AssetRevisionId', '>', ',', 'pub', 'content', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'FrozenResourceSource'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'source', ':', 'ObjectRef', ',', 'pub', 'header', ':', 'StateRoot', ',', 'pub', 'author', ':', 'Vec', '<', 'IndexMembership', '>', ',', 'pub', 'saved', ':', 'Vec', '<', 'IndexMembership', '>', ',', 'pub', 'related_images', ':', 'Vec', '<', 'IndexMembership', '>', ',']}, {'kind': 'enum', 'head': ['enum', 'ResourceAllocation'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ',', 'deny_unknown_fields', ')', ']'], 'body': ['Create', '{', 'asset', ':', 'AssetId', ',', '}', ',', 'Import', '{', 'manifest', ':', 'ObjectRef', ',', '}', ',', 'Copy', '{', 'assets', ':', 'Vec', '<', '(', 'AssetId', ',', 'AssetId', ')', '>', ',', 'revisions', ':', 'Vec', '<', '(', '(', 'AssetId', ',', 'AssetRevisionId', ')', ',', 'AssetRevisionId', ')', '>', ',', '}', ',']}, {'kind': 'struct', 'head': ['struct', 'PublishedCommit'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'archive', ':', 'ObjectRef', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'folders', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'parent', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'publication_generation', ':', 'u64', ',', 'pub', 'catalog', ':', 'ObjectRef', ',', 'pub', 'settings', ':', 'ObjectRef', ',', 'pub', 'owners', ':', 'IndexRoot', ',', 'pub', 'principal', ':', 'cell_permission', ':', ':', 'PrincipalContext', ',', 'pub', 'at', ':', 'chrono', ':', ':', 'DateTime', '<', 'chrono', ':', ':', 'Utc', '>', ',']}, {'kind': 'enum', 'head': ['enum', 'Effect'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ',', 'deny_unknown_fields', ')', ']'], 'body': ['ResourceTopology', '{', 'before', ':', 'ResourceMetadataRoots', ',', 'after', ':', 'ResourceMetadataRoots', ',', 'before_owners', ':', 'Vec', '<', 'AuthorOwner', '>', ',', 'after_owners', ':', 'Vec', '<', 'AuthorOwner', '>', ',', 'source', ':', 'FrozenResourceSource', ',', 'images', ':', 'Vec', '<', 'ResourceImageProof', '>', ',', 'source_content', ':', 'Vec', '<', 'ResourceContentProof', '>', ',', 'output_content', ':', 'Vec', '<', 'ResourceContentProof', '>', ',', 'at', ':', 'chrono', ':', ':', 'DateTime', '<', 'chrono', ':', ':', 'Utc', '>', ',', 'allocation', ':', 'Option', '<', 'ResourceAllocation', '>', ',', 'forward_diff', ':', 'ObjectRef', ',', 'reverse_diff', ':', 'ObjectRef', ',', '}', ',', 'AssetPaths', '{', 'before_settings', ':', 'ObjectRef', ',', 'before_archive', ':', 'ObjectRef', ',', 'after_folders', ':', 'ObjectRef', ',', 'before_folders', ':', 'ObjectRef', ',', 'before_catalog', ':', 'ObjectRef', ',', 'after_catalog', ':', 'ObjectRef', ',', 'forward_diff', ':', 'ObjectRef', ',', 'reverse_diff', ':', 'ObjectRef', ',', '}', ',', 'Folders', '{', 'before_settings', ':', 'ObjectRef', ',', 'before_archive', ':', 'ObjectRef', ',', 'before_catalog', ':', 'ObjectRef', ',', 'before', ':', 'ObjectRef', ',', 'after', ':', 'ObjectRef', ',', 'forward_diff', ':', 'ObjectRef', ',', 'reverse_diff', ':', 'ObjectRef', ',', '}', ',', 'Settings', '{', 'before_archive', ':', 'ObjectRef', ',', 'before_folders', ':', 'ObjectRef', ',', 'before_catalog', ':', 'ObjectRef', ',', 'after_catalog', ':', 'ObjectRef', ',', 'before', ':', 'ObjectRef', ',', 'after', ':', 'ObjectRef', ',', 'forward_diff', ':', 'ObjectRef', ',', 'reverse_diff', ':', 'ObjectRef', ',', '}', ',', 'Domain', '{', 'owner', ':', 'AssetId', ',', 'before', ':', 'ImageId', ',', 'after', ':', 'ImageId', ',', 'before_revision', ':', 'u64', ',', 'after_revision', ':', 'u64', ',', 'saved_image_at_creation', ':', 'Option', '<', 'ImageId', '>', ',', 'source', ':', 'Option', '<', 'FrozenResourceSource', '>', ',', 'codec', ':', 'CodecIdentity', ',', 'delta', ':', 'ObjectRef', ',', 'forward_diff', ':', 'ObjectRef', ',', 'reverse_diff', ':', 'ObjectRef', ',', '}', ',', 'DomainFull', '{', 'owner', ':', 'AssetId', ',', 'before', ':', 'ImageId', ',', 'after', ':', 'ImageId', ',', 'before_revision', ':', 'u64', ',', 'after_revision', ':', 'u64', ',', '#', '[', 'serde', '(', 'deserialize_with', '=', '"required_option"', ')', ']', 'saved_image_at_creation', ':', 'Option', '<', 'ImageId', '>', ',', 'source', ':', 'FrozenResourceSource', ',', 'codec', ':', 'CodecIdentity', ',', '#', '[', 'serde', '(', 'deserialize_with', '=', '"required_option"', ')', ']', 'allocation', ':', 'Option', '<', 'cell_id', ':', ':', 'CellId', '>', ',', 'forward_diff', ':', 'ObjectRef', ',', 'reverse_diff', ':', 'ObjectRef', ',', '}', ',', 'SavedSelection', '{', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'resource_catalog', ':', 'Option', '<', 'ResourceSelectionChange', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'archive', ':', 'Option', '<', 'ArchiveSelectionChange', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'folders', ':', 'Option', '<', 'FoldersSelectionChange', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'settings', ':', 'Option', '<', 'SettingsSelectionChange', '>', ',', 'owners', ':', 'Vec', '<', 'SelectionChange', '>', ',', 'frozen_owners', ':', 'Vec', '<', 'AuthorOwner', '>', ',', 'frozen_saved', ':', 'Vec', '<', 'SavedOwner', '>', ',', 'witness', ':', 'FrozenSaveWitness', ',', '}', ',']}, {'kind': 'fn', 'head': ['fn', 'required_option', '<', "'de", ',', 'D', ':', 'serde', ':', ':', 'Deserializer', '<', "'de", '>', ',', 'T', ':', 'serde', ':', ':', 'Deserialize', '<', "'de", '>', '>', '(', 'deserializer', ':', 'D', ',', ')', '-', '>', 'std', ':', ':', 'result', ':', ':', 'Result', '<', 'Option', '<', 'T', '>', ',', 'D', ':', ':', 'Error', '>'], 'attributes': []}, {'kind': 'struct', 'head': ['struct', 'ResourceSelectionChange'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'before', ':', 'ObjectRef', ',', 'pub', 'after', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'ArchiveSelectionChange'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'before', ':', 'ObjectRef', ',', 'pub', 'after', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'SettingsSelectionChange'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'PartialEq', ',', 'Eq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'before', ':', 'ObjectRef', ',', 'pub', 'after', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'SelectionChange'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'owner', ':', 'AssetId', ',', 'pub', 'before', ':', 'Option', '<', 'SavedOwner', '>', ',', 'pub', 'after', ':', 'Option', '<', 'SavedOwner', '>', ',']}, {'kind': 'enum', 'head': ['enum', 'SavePolicy'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Copy', ',', 'Debug', ',', 'Eq', ',', 'PartialEq', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ')', ']'], 'body': ['Checkpoint', ',', 'Preserve', ',']}, {'kind': 'impl', 'head': ['impl', 'From', '<', 'crate', ':', ':', 'ProjectSessionSaveHistory', '>', 'for', 'SavePolicy'], 'attributes': ['#', '[', 'cfg', '(', 'feature', '=', '"memory-first-authoring"', ')', ']'], 'members': [{'kind': 'fn', 'head': ['fn', 'from', '(', 'value', ':', 'crate', ':', ':', 'ProjectSessionSaveHistory', ')', '-', '>', 'Self'], 'attributes': []}]}, {'kind': 'enum', 'head': ['enum', 'RequestData'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ',', 'deny_unknown_fields', ')', ']'], 'body': ['Author', '{', 'value', ':', 'crate', ':', ':', 'ProjectSessionEditRequest', ',', '}', ',', 'Save', '{', 'value', ':', 'crate', ':', ':', 'ProjectCommandRequest', ',', 'expected', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'history', ':', 'SavePolicy', ',', '}', ',']}, {'kind': 'enum', 'head': ['enum', 'RequestDataBorrowed', '<', "'a", '>'], 'attributes': ['#', '[', 'derive', '(', 'Serialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ')', ']'], 'body': ['Author', '{', 'value', ':', '&', "'a", 'crate', ':', ':', 'ProjectSessionEditRequest', ',', '}', ',', 'Save', '{', 'value', ':', '&', "'a", 'crate', ':', ':', 'ProjectCommandRequest', ',', 'expected', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'history', ':', 'SavePolicy', ',', '}', ',']}, {'kind': 'enum', 'head': ['enum', 'TerminalOutcome'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ',', 'deny_unknown_fields', ')', ']'], 'body': ['Author', '{', 'status', ':', 'crate', ':', ':', 'ProjectSessionEditStatus', ',', '}', ',', 'Publication', '{', 'status', ':', 'crate', ':', ':', 'ProjectCommandStatus', ',', 'saved_through', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', '}', ',']}, {'kind': 'struct', 'head': ['struct', 'SavedBodyProof'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'target', ':', 'ResourceImageProof', ',', 'pub', 'selection', ':', 'SavedOwner', ',', 'pub', 'content', ':', 'ResourceContentProof', ',']}, {'kind': 'struct', 'head': ['struct', 'FrozenPhysicalWitness'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'publication', ':', 'ObjectRef', ',', 'pub', 'catalog', ':', 'ObjectRef', ',', 'pub', 'owners', ':', 'Vec', '<', 'IndexMembership', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'FrozenSaveWitness'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'body_targets', ':', 'Vec', '<', 'SavedBodyProof', '>', ',', 'pub', 'physical', ':', 'FrozenPhysicalWitness', ',', 'pub', 'source', ':', 'ObjectRef', ',', 'pub', 'header', ':', 'StateRoot', ',', 'pub', 'author', ':', 'Vec', '<', 'IndexMembership', '>', ',', 'pub', 'saved', ':', 'Vec', '<', 'IndexMembership', '>', ',', 'pub', 'images', ':', 'Vec', '<', 'IndexMembership', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'IndexMembership'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'key', ':', 'String', ',', 'pub', 'value', ':', 'ObjectRef', ',', 'pub', 'path', ':', 'Vec', '<', 'ObjectRef', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'SaveCompletion'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'body_targets', ':', 'Vec', '<', 'SavedBodyProof', '>', ',', 'pub', 'at', ':', 'chrono', ':', ':', 'DateTime', '<', 'chrono', ':', ':', 'Utc', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'resource_catalog', ':', 'Option', '<', 'ResourceSelectionChange', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'archive', ':', 'Option', '<', 'ArchiveSelectionChange', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'archive_at', ':', 'Option', '<', 'chrono', ':', ':', 'DateTime', '<', 'chrono', ':', ':', 'Utc', '>', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'resource_catalog_at', ':', 'Option', '<', 'chrono', ':', ':', 'DateTime', '<', 'chrono', ':', ':', 'Utc', '>', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'folders', ':', 'Option', '<', 'FoldersSelectionChange', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'folders_at', ':', 'Option', '<', 'chrono', ':', ':', 'DateTime', '<', 'chrono', ':', ':', 'Utc', '>', '>', ',', 'pub', 'original', ':', 'ObjectRef', ',', 'pub', 'frozen_state', ':', 'ObjectRef', ',', 'pub', 'frozen_binding', ':', 'BlobId', ',', 'pub', 'frozen_cursor', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'pub', 'frozen_sequence', ':', 'u64', ',', 'pub', 'frozen_previous', ':', 'Option', '<', 'BlobId', '>', ',', 'pub', 'through_state', ':', 'ObjectRef', ',', 'pub', 'history', ':', 'SavePolicy', ',', 'pub', 'selected', ':', 'Vec', '<', 'SelectionChange', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'settings', ':', 'Option', '<', 'SettingsSelectionChange', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'settings_at', ':', 'Option', '<', 'chrono', ':', ':', 'DateTime', '<', 'chrono', ':', ':', 'Utc', '>', '>', ',', 'pub', 'records', ':', 'Vec', '<', 'db', ':', ':', 'AssetRevision', '>', ',', 'pub', 'checkpoint_entry', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'tail', ':', 'Vec', '<', 'ObjectRef', '>', ',', 'pub', 'published_commit', ':', 'ObjectRef', ',']}, {'kind': 'enum', 'head': ['enum', 'Origin'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ',', 'deny_unknown_fields', ')', ']'], 'body': ['Single', '{', 'request', ':', 'ObjectRef', '}', ',', 'CompositeUnproven', ',']}, {'kind': 'struct', 'head': ['struct', 'Entry'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'logical_id', ':', 'ChangeSetId', ',', 'pub', 'label', ':', 'String', ',', 'pub', 'origin', ':', 'Origin', ',', 'pub', 'effect', ':', 'ObjectRef', ',', 'pub', 'forward_requirements', ':', 'Vec', '<', 'crate', ':', ':', 'AuthorizationRequirement', '>', ',', 'pub', 'reverse_requirements', ':', 'Vec', '<', 'crate', ':', ':', 'AuthorizationRequirement', '>', ',', 'pub', 'charge', ':', 'u64', ',']}, {'kind': 'enum', 'head': ['enum', 'HistoryNode'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ',', 'tag', '=', '"kind"', ',', 'deny_unknown_fields', ')', ']'], 'body': ['Leaf', '{', 'entry', ':', 'ObjectRef', ',', '}', ',', 'Branch', '{', 'left', ':', 'ObjectRef', ',', 'right', ':', 'ObjectRef', ',', 'count', ':', 'u64', ',', 'charge', ':', 'u64', ',', 'height', ':', 'u32', ',', '}', ',']}, {'kind': 'struct', 'head': ['struct', 'HistoryRoot'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'undo', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'redo', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'undo_count', ':', 'u64', ',', 'pub', 'redo_count', ':', 'u64', ',', 'pub', 'charged_bytes', ':', 'u64', ',', 'pub', 'publication_context', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'TerminalResult'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'snapshot_selected_resource_catalog', ':', 'ObjectRef', ',', 'pub', 'snapshot_archive', ':', 'ObjectRef', ',', 'pub', 'snapshot_selected_archive', ':', 'ObjectRef', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'snapshot_folders', ':', 'Option', '<', 'ObjectRef', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'snapshot_selected_folders', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'wal_sequence', ':', 'u64', ',', 'pub', 'snapshot_owners', ':', 'Vec', '<', 'AuthorOwner', '>', ',', 'pub', 'snapshot_saved', ':', 'Vec', '<', 'SavedOwner', '>', ',', 'pub', 'snapshot_catalog', ':', 'ObjectRef', ',', 'pub', 'snapshot_settings', ':', 'ObjectRef', ',', 'pub', 'request', ':', 'ObjectRef', ',', 'pub', 'command_id', ':', 'crate', ':', ':', 'ProjectCommandId', ',', 'pub', 'binding', ':', 'BlobId', ',', 'pub', 'outcome', ':', 'TerminalOutcome', ',', 'pub', 'published_revision', ':', 'crate', ':', ':', 'ProjectRevision', ',', 'pub', 'from', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'pub', 'to', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'pub', 'history_summary', ':', 'crate', ':', ':', 'ProjectHistoryState', ',', 'pub', 'actual_diff', ':', 'ObjectRef', ',', 'pub', 'changed_images', ':', 'Vec', '<', '(', 'AssetId', ',', 'ImageId', ')', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'StateRoot'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'selected_resource_catalog', ':', 'ObjectRef', ',', 'pub', 'archive', ':', 'ObjectRef', ',', 'pub', 'selected_archive', ':', 'ObjectRef', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'folders', ':', 'Option', '<', 'ObjectRef', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'selected_folders', ':', 'Option', '<', 'ObjectRef', '>', ',', '#', '[', 'serde', '(', 'default', ',', 'skip_serializing_if', '=', '"Option::is_none"', ')', ']', 'pub', 'selected_settings', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'expired_result_snapshots_through', ':', 'u64', ',', 'pub', 'author', ':', 'IndexRoot', ',', 'pub', 'saved', ':', 'IndexRoot', ',', 'pub', 'images', ':', 'IndexRoot', ',', 'pub', 'results', ':', 'IndexRoot', ',', 'pub', 'history', ':', 'ObjectRef', ',', 'pub', 'catalog', ':', 'ObjectRef', ',', 'pub', 'settings', ':', 'ObjectRef', ',', 'pub', 'cursor', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'pub', 'saved_through', ':', 'crate', ':', ':', 'ProjectEditCursor', ',']}, {'kind': 'enum', 'head': ['enum', 'WalKind'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'rename_all', '=', '"snake_case"', ')', ']'], 'body': ['Execute', ',', 'Undo', ',', 'Redo', ',', 'Save', ',', 'ResultOnly', ',']}, {'kind': 'struct', 'head': ['struct', 'WalFrame'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'save', ':', 'Option', '<', 'SaveCompletion', '>', ',', 'pub', 'source', ':', 'ObjectRef', ',', 'pub', 'entry', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'new_objects', ':', 'Vec', '<', 'ObjectRef', '>', ',', 'pub', 'epoch', ':', 'crate', ':', ':', 'ProjectEditSessionId', ',', 'pub', 'sequence', ':', 'u64', ',', 'pub', 'previous', ':', 'Option', '<', 'BlobId', '>', ',', 'pub', 'command_id', ':', 'crate', ':', ':', 'ProjectCommandId', ',', 'pub', 'binding', ':', 'BlobId', ',', 'pub', 'kind', ':', 'WalKind', ',', 'pub', 'from', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'pub', 'to', ':', 'crate', ':', ':', 'ProjectEditCursor', ',', 'pub', 'state', ':', 'ObjectRef', ',', 'pub', 'terminal', ':', 'ObjectRef', ',']}, {'kind': 'struct', 'head': ['struct', 'Checkpoint'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'save_proof', ':', 'Option', '<', 'ObjectRef', '>', ',', 'pub', 'source_state_digest', ':', 'BlobId', ',', 'pub', 'reanchored', ':', 'Vec', '<', '(', 'ImageId', ',', 'BlobId', ',', 'ObjectRef', ')', '>', ',', 'pub', 'state', ':', 'ObjectRef', ',', 'pub', 'epoch', ':', 'crate', ':', ':', 'ProjectEditSessionId', ',', 'pub', 'covered_sequence', ':', 'u64', ',', 'pub', 'covered_frame_id', ':', 'Option', '<', 'BlobId', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'PublicationPlan'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ',', 'Serialize', ',', 'Deserialize', ')', ']', '#', '[', 'serde', '(', 'deny_unknown_fields', ')', ']'], 'body': ['pub', 'operation', ':', 'crate', ':', ':', 'ProjectCommandId', ',', 'pub', 'source', ':', 'Option', '<', 'Vec', '<', 'u8', '>', '>', ',', 'pub', 'source_digest', ':', 'Option', '<', 'BlobId', '>', ',', 'pub', 'final_head', ':', 'Vec', '<', 'u8', '>', ',', 'pub', 'final_digest', ':', 'BlobId', ',', 'pub', 'roots', ':', 'Vec', '<', 'ObjectRef', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'SavedReceipt'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Debug', ')', ']'], 'body': ['pub', 'principal', ':', 'Option', '<', 'std', ':', ':', 'sync', ':', ':', 'Arc', '<', 'cell_permission', ':', ':', 'PrincipalContext', '>', '>', ',', 'pub', 'command', ':', 'crate', ':', ':', 'ProjectCommandResult', ',', 'pub', 'saved_through', ':', 'crate', ':', ':', 'ProjectEditCursor', ',']}], 'project/src/reference_format/codec.rs': [{'kind': 'use', 'head': ['use', 'super', ':', ':', '*', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'cell_storage', ':', ':', '{', 'AsyncStorage', ',', 'OperationContext', ',', 'StorageError', ',', 'StorageScheme', ',', 'VirtualPath', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'db', ':', ':', '{', 'BlobId', ',', 'ProjectId', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'serde', ':', ':', '{', 'Serialize', ',', 'de', ':', ':', 'DeserializeOwned', '}', ';'], 'attributes': []}, {'kind': 'use', 'head': ['use', 'std', ':', ':', '{', 'collections', ':', ':', 'BTreeMap', ',', 'io', ':', ':', 'Write', ',', 'sync', ':', ':', 'Arc', '}', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'binary', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'projection_commitment', ';'], 'attributes': []}, {'kind': 'mod', 'head': ['mod', 'resident_trace', ';'], 'attributes': ['#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']']}, {'kind': 'use', 'head': ['use', 'projection_commitment', ':', ':', '{', 'JsonShapeBounds', ',', 'LockedProjectionBudgets', ',', 'RegularEventProjectionCommitment', ',', 'RegularWalShape', ',', '}', ';'], 'attributes': []}, {'kind': 'struct', 'head': ['struct', 'BudgetAllowance'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Copy', ',', 'Debug', ',', 'Default', ',', 'Eq', ',', 'PartialEq', ')', ']'], 'body': ['pub', '(', 'crate', ')', 'visits', ':', 'u64', ',', 'pub', '(', 'crate', ')', 'logical_io', ':', 'u64', ',', 'pub', '(', 'crate', ')', 'work', ':', 'u64', ',', 'pub', '(', 'crate', ')', 'stage', ':', 'u64', ',', 'pub', '(', 'crate', ')', 'resident', ':', 'u64', ',']}, {'kind': 'impl', 'head': ['impl', 'BudgetAllowance'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'checked_add', '(', 'self', ',', 'other', ':', 'Self', ')', '-', '>', 'Result', '<', 'Self', '>'], 'attributes': []}]}, {'kind': 'enum', 'head': ['enum', 'VisitPhase'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Copy', ',', 'Debug', ')', ']', '#', '[', 'repr', '(', 'usize', ')', ']'], 'body': ['Other', ',', 'Domain', ',', 'HistoryProjection', ',', 'HistoryLedger', ',', 'FactEncode', ',', 'ResultIndex', ',', 'StateIndex', ',', 'WalIndex', ',']}, {'kind': 'const', 'head': ['const', 'MAINTENANCE_SLICE_VISITS', ':', 'u64', '=', '1', '0', '2', '4', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'MAINTENANCE_SLICE_WORK', ':', 'u64', '=', '1', '0', '2', '4', '*', '1', '0', '2', '4', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'MAINTENANCE_SLICE_STAGE', ':', 'u64', '=', '1', '0', '2', '4', '*', '1', '0', '2', '4', ';'], 'attributes': []}, {'kind': 'struct', 'head': ['struct', 'Budget'], 'attributes': [], 'body': ['phase', ':', 'VisitPhase', ',', 'visit_attempts', ':', '[', 'u64', ';', '8', ']', ',', 'visit_charged', ':', 'u64', ',', 'visit_exhausted', ':', 'bool', ',', 'visits', ':', 'u64', ',', 'logical_io', ':', 'u64', ',', 'work', ':', 'u64', ',', 'staged', ':', 'u64', ',', 'resident', ':', 'u64', ',', 'retention', ':', 'Option', '<', 'retention', ':', ':', 'ReadCapture', '>', ',', 'pack_source', ':', 'Option', '<', 'PackSource', '>', ',']}, {'kind': 'enum', 'head': ['enum', 'PackSource'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ')', ']'], 'body': ['Published', '(', 'Arc', '<', 'PackReader', '>', ')', ',', '#', '[', 'cfg', '(', 'test', ')', ']', 'Fixture', ',']}, {'kind': 'struct', 'head': ['struct', 'PackReader'], 'attributes': [], 'body': ['project', ':', 'ProjectId', ',', 'root', ':', 'BlobId', ',', 'pages', ':', 'pack_store', ':', ':', 'PageCache', ',']}, {'kind': 'impl', 'head': ['impl', 'Budget'], 'attributes': [], 'constant_declarations': ['pub', '(', 'crate', ')', 'const', 'HOT_WORK_UNITS', ':', 'u64', '=', '5', '1', '2', '<', '<', '2', '0', ';', 'pub', '(', 'crate', ')', 'const', 'HOT_STAGED_BYTES', ':', 'u64', '=', '6', '4', '<', '<', '2', '0', ';', 'pub', '(', 'crate', ')', 'const', 'HOT_RESIDENT_BYTES', ':', 'u64', '=', '6', '4', '<', '<', '2', '0', ';', 'pub', '(', 'crate', ')', 'const', 'COLD_RESIDENT_BYTES', ':', 'u64', '=', '2', '0', '4', '8', '<', '<', '2', '0', ';'], 'members': [{'kind': 'const', 'head': ['const', 'HOT_WORK_UNITS', ':', 'u64', '=', '5', '1', '2', '<', '<', '2', '0', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'HOT_STAGED_BYTES', ':', 'u64', '=', '6', '4', '<', '<', '2', '0', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'HOT_RESIDENT_BYTES', ':', 'u64', '=', '6', '4', '<', '<', '2', '0', ';'], 'attributes': []}, {'kind': 'const', 'head': ['const', 'COLD_RESIDENT_BYTES', ':', 'u64', '=', '2', '0', '4', '8', '<', '<', '2', '0', ';'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'set_retention_capture', '(', '&', 'mut', 'self', ',', 'capture', ':', 'retention', ':', ':', 'ReadCapture', ')'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'bind_pack', '(', '&', 'mut', 'self', ',', 'head', ':', '&', 'Head', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'pack_is_bound', '(', '&', 'self', ')', '-', '>', 'bool'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'record_retention_archive_image', '(', '&', 'self', ',', 'reference', ':', '&', 'ObjectRef', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'reference_preparation', '(', ')', '-', '>', 'Result', '<', '(', 'Self', ',', 'Self', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'remaining_allowance', '(', '&', 'self', ')', '-', '>', 'BudgetAllowance'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'take_remaining', '(', '&', 'mut', 'self', ')', '-', '>', 'Self'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'with_escrow', '<', 'T', '>', '(', '&', 'mut', 'self', ',', 'upper', ':', 'BudgetAllowance', ',', 'run', ':', 'impl', 'FnOnce', '(', '&', 'mut', 'Self', ')', '-', '>', 'Result', '<', 'T', '>', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'attributes': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']']}, {'kind': 'fn', 'head': ['fn', 'fund_pair', '(', '&', 'mut', 'self', ',', 'first', ':', '&', 'mut', 'Self', ',', 'first_need', ':', 'BudgetAllowance', ',', 'second', ':', '&', 'mut', 'Self', ',', 'second_need', ':', 'BudgetAllowance', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'take_pair', '(', '&', 'mut', 'self', ',', 'first', ':', 'BudgetAllowance', ',', 'second', ':', 'BudgetAllowance', ',', ')', '-', '>', 'Result', '<', '(', 'Self', ',', 'Self', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'cold', '(', ')', '-', '>', 'Self'], 'attributes': [], 'body': ['Self', '{', 'phase', ':', 'VisitPhase', ':', ':', 'Other', ',', 'visit_attempts', ':', '[', '0', ';', '8', ']', ',', 'visit_charged', ':', '0', ',', 'visit_exhausted', ':', 'false', ',', 'visits', ':', '1', '_000_000', ',', 'logical_io', ':', '2', '<', '<', '3', '0', ',', 'work', ':', '6', '4', '<', '<', '3', '0', ',', 'staged', ':', '8', '<', '<', '3', '0', ',', 'resident', ':', 'Self', ':', ':', 'COLD_RESIDENT_BYTES', ',', 'retention', ':', 'None', ',', 'pack_source', ':', 'None', ',', '}']}, {'kind': 'fn', 'head': ['fn', 'hot', '(', ')', '-', '>', 'Self'], 'attributes': [], 'body': ['Self', '{', 'phase', ':', 'VisitPhase', ':', ':', 'Other', ',', 'visit_attempts', ':', '[', '0', ';', '8', ']', ',', 'visit_charged', ':', '0', ',', 'visit_exhausted', ':', 'false', ',', 'visits', ':', '2', '5', '6', ',', 'logical_io', ':', '6', '4', '<', '<', '2', '0', ',', 'work', ':', 'Self', ':', ':', 'HOT_WORK_UNITS', ',', 'staged', ':', 'Self', ':', ':', 'HOT_STAGED_BYTES', ',', 'resident', ':', 'Self', ':', ':', 'HOT_RESIDENT_BYTES', ',', 'retention', ':', 'None', ',', 'pack_source', ':', 'None', ',', '}']}, {'kind': 'fn', 'head': ['fn', 'take', '(', 'axis', ':', '&', 'mut', 'u64', ',', 'n', ':', 'u64', ',', 'label', ':', '&', 'str', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'phase', '(', '&', 'mut', 'self', ',', 'phase', ':', 'VisitPhase', ')'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'visit', '(', '&', 'mut', 'self', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': ['#', '[', 'cfg_attr', '(', 'all', '(', 'test', ',', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ',', 'track_caller', ')', ']']}, {'kind': 'fn', 'head': ['fn', 'maintenance_slice', '<', 'T', '>', '(', '&', 'mut', 'self', ',', 'run', ':', 'impl', 'FnOnce', '(', '&', 'mut', 'Self', ')', '-', '>', 'Result', '<', 'T', '>', ',', ')', '-', '>', 'Result', '<', '(', 'T', ',', '(', 'u64', ',', 'u64', ',', 'u64', ')', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'take_allowance', '(', '&', 'mut', 'self', ',', 'visits', ':', 'u64', ',', 'io', ':', 'u64', ',', 'work', ':', 'u64', ',', 'stage', ':', 'u64', ',', 'resident', ':', 'u64', ',', ')', '-', '>', 'Result', '<', 'Self', '>'], 'attributes': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']']}, {'kind': 'fn', 'head': ['fn', 'require_projection_room', '(', '&', 'self', ',', 'visits', ':', 'u64', ',', 'work', ':', 'u64', ',', 'stage', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'fund_from', '(', '&', 'mut', 'self', ',', 'owner', ':', '&', 'mut', 'Self', ',', 'visits', ':', 'u64', ',', 'io', ':', 'u64', ',', 'work', ':', 'u64', ',', 'stage', ':', 'u64', ',', 'resident', ':', 'u64', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'require_remaining', '(', '&', 'self', ',', 'io', ':', 'u64', ',', 'work', ':', 'u64', ',', 'stage', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'visit_exhausted', '(', '&', 'self', ')', '-', '>', 'bool'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'io', '(', '&', 'mut', 'self', ',', 'n', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'work', '(', '&', 'mut', 'self', ',', 'n', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'stage', '(', '&', 'mut', 'self', ',', 'n', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']']}, {'kind': 'fn', 'head': ['fn', 'resident', '(', '&', 'mut', 'self', ',', 'n', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': ['#', '[', 'track_caller', ']']}, {'kind': 'fn', 'head': ['fn', 'note_decode', '<', 'T', '>', '(', '&', 'self', ',', '_role', ':', 'Role', ',', '_bytes', ':', 'u64', ')'], 'attributes': []}]}, {'kind': 'struct', 'head': ['struct', 'Count'], 'attributes': [], 'body': ['count', ':', 'u64', ',', 'cap', ':', 'u64', ',']}, {'kind': 'impl', 'head': ['impl', 'Write', 'for', 'Count'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'write', '(', '&', 'mut', 'self', ',', 'data', ':', '&', '[', 'u8', ']', ')', '-', '>', 'std', ':', ':', 'io', ':', ':', 'Result', '<', 'usize', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'flush', '(', '&', 'mut', 'self', ')', '-', '>', 'std', ':', ':', 'io', ':', ':', 'Result', '<', '(', ')', '>'], 'attributes': []}]}, {'kind': 'struct', 'head': ['struct', 'Buffer'], 'attributes': [], 'body': ['bytes', ':', 'Vec', '<', 'u8', '>', ',', 'cap', ':', 'usize', ',']}, {'kind': 'impl', 'head': ['impl', 'Write', 'for', 'Buffer'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'write', '(', '&', 'mut', 'self', ',', 'data', ':', '&', '[', 'u8', ']', ')', '-', '>', 'std', ':', ':', 'io', ':', ':', 'Result', '<', 'usize', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'flush', '(', '&', 'mut', 'self', ')', '-', '>', 'std', ':', ':', 'io', ':', ':', 'Result', '<', '(', ')', '>'], 'attributes': []}]}, {'kind': 'struct', 'head': ['struct', 'Compare', '<', "'a", '>'], 'attributes': [], 'body': ['bytes', ':', '&', "'a", '[', 'u8', ']', ',', 'at', ':', 'usize', ',']}, {'kind': 'impl', 'head': ['impl', 'Write', 'for', 'Compare', '<', "'_", '>'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'write', '(', '&', 'mut', 'self', ',', 'data', ':', '&', '[', 'u8', ']', ')', '-', '>', 'std', ':', ':', 'io', ':', ':', 'Result', '<', 'usize', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'flush', '(', '&', 'mut', 'self', ')', '-', '>', 'std', ':', ':', 'io', ':', ':', 'Result', '<', '(', ')', '>'], 'attributes': []}]}, {'kind': 'fn', 'head': ['fn', 'profile', '(', 'role', ':', 'Role', ')', '-', '>', '(', 'u16', ',', 'u64', ',', 'usize', ')'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'encode', '<', 'T', ':', 'Serialize', '+', '?', 'Sized', '>', '(', 'value', ':', '&', 'T', ',', 'cap', ':', 'u64', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'measure_payload_for_role', '<', 'T', ':', 'Serialize', '+', '?', 'Sized', '>', '(', 'value', ':', '&', 'T', ',', 'role', ':', 'Role', ',', 'cap', ':', 'u64', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'u64', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'encode_profile', '<', 'T', ':', 'Serialize', '+', '?', 'Sized', '>', '(', 'value', ':', '&', 'T', ',', 'cap', ':', 'u64', ',', '(', 'depth', ',', 'items', ',', 'string_bytes', ')', ':', '(', 'u16', ',', 'u64', ',', 'usize', ')', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'decode', '<', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'bytes', ':', '&', '[', 'u8', ']', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'binary_limits', '(', 'role', ':', 'Role', ')', '-', '>', 'binary', ':', ':', 'Limits'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'binary_error', '(', 'error', ':', 'binary', ':', ':', 'Error', ')', '-', '>', 'crate', ':', ':', 'ProjectCommandError'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'encode_object', '<', 'T', ':', 'Serialize', '>', '(', 'envelope', ':', '&', 'Envelope', '<', 'T', '>', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'detect_object_role', '(', 'bytes', ':', '&', '[', 'u8', ']', ',', 'project', ':', 'ProjectId', ')', '-', '>', 'Result', '<', 'Role', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'inspect_packed_object_for_test', '(', 'bytes', ':', '&', '[', 'u8', ']', ')', '-', '>', 'Result', '<', 'serde_json', ':', ':', 'Value', '>'], 'attributes': ['#', '[', 'cfg', '(', 'any', '(', 'test', ',', 'feature', '=', '"packed-object-test-support"', ')', ')', ']', '#', '[', 'doc', '(', 'hidden', ')', ']']}, {'kind': 'struct', 'head': ['struct', 'ObjectBatch'], 'attributes': ['#', '[', 'derive', '(', 'Clone', ',', 'Default', ')', ']'], 'body': ['pub', '(', 'crate', ')', 'ledger_facts', ':', 'Vec', '<', '(', 'history_ledger', ':', ':', 'Key', ',', 'history_ledger', ':', ':', 'Fact', ')', '>', ',', 'pub', 'objects', ':', 'BTreeMap', '<', 'BlobId', ',', 'Arc', '<', '[', 'u8', ']', '>', '>', ',', 'pub', 'refs', ':', 'BTreeMap', '<', '(', 'Role', ',', 'BlobId', ')', ',', 'ObjectRef', '>', ',', 'pub', '(', 'super', ')', 'index_nodes', ':', 'Vec', '<', '(', 'std', ':', ':', 'sync', ':', ':', 'Weak', '<', 'super', ':', ':', 'index', ':', ':', 'Node', '>', ',', 'ObjectRef', ')', '>', ',', 'pub', '(', 'super', ')', 'history_nodes', ':', 'Vec', '<', '(', 'Arc', '<', 'std', ':', ':', 'sync', ':', ':', 'Mutex', '<', 'std', ':', ':', 'collections', ':', ':', 'HashMap', '<', 'db', ':', ':', 'operation_history', ':', ':', 'WeakHistoryNode', '<', 'crate', ':', ':', 'ProjectChangeSet', '>', ',', 'ObjectRef', ',', '>', ',', '>', ',', '>', ',', 'db', ':', ':', 'operation_history', ':', ':', 'WeakHistoryNode', '<', 'crate', ':', ':', 'ProjectChangeSet', '>', ',', 'ObjectRef', ',', ')', '>', ',']}, {'kind': 'struct', 'head': ['struct', 'VerifiedBatch'], 'attributes': [], 'body': ['source', ':', 'std', ':', ':', 'sync', ':', ':', 'Weak', '<', 'ObjectBatch', '>', ',', 'project', ':', 'ProjectId', ',']}, {'kind': 'const', 'head': ['const', 'BATCH_ROLES', ':', '[', 'Role', ';', '2', '3', ']', '=', '[', 'Role', ':', ':', 'RawBody', ',', 'Role', ':', ':', 'Catalog', ',', 'Role', ':', ':', 'Settings', ',', 'Role', ':', ':', 'Folders', ',', 'Role', ':', ':', 'ResourceArchive', ',', 'Role', ':', ':', 'PublishedCommit', ',', 'Role', ':', ':', 'Image', ',', 'Role', ':', ':', 'IndexNode', ',', 'Role', ':', ':', 'AuthorOwner', ',', 'Role', ':', ':', 'SavedOwner', ',', 'Role', ':', ':', 'HistoryEntry', ',', 'Role', ':', ':', 'Effect', ',', 'Role', ':', ':', 'Delta', ',', 'Role', ':', ':', 'Diff', ',', 'Role', ':', ':', 'Request', ',', 'Role', ':', ':', 'ImportProof', ',', 'Role', ':', ':', 'HistoryNode', ',', 'Role', ':', ':', 'HistoryRoot', ',', 'Role', ':', ':', 'TerminalResult', ',', 'Role', ':', ':', 'StateRoot', ',', 'Role', ':', ':', 'WalFrame', ',', 'Role', ':', ':', 'Checkpoint', ',', 'Role', ':', ':', 'PublicationPlan', ',', ']', ';'], 'attributes': []}, {'kind': 'impl', 'head': ['impl', 'ObjectBatch'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'verify_immutable', '(', 'source', ':', '&', 'Arc', '<', 'Self', '>', ',', 'project', ':', 'ProjectId', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'VerifiedBatch', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'check_compatible_verified', '(', '&', 'self', ',', 'source', ':', '&', 'Arc', '<', 'Self', '>', ',', 'verified', ':', '&', 'VerifiedBatch', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'insertion_work_upper', '(', ')', '-', '>', 'u64'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'compatibility_work_upper', '(', 'refs', ':', 'u64', ',', 'objects', ':', 'u64', ',', 'bytes', ':', 'u64', ')', '-', '>', 'Result', '<', 'u64', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'inventory_work_upper', '(', 'refs', ':', 'u64', ',', 'objects', ':', 'u64', ',', 'bytes', ':', 'u64', ')', '-', '>', 'Result', '<', 'u64', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'merge_charged', '(', '&', 'mut', 'self', ',', 'other', ':', '&', 'Self', ',', 'b', ':', '&', 'mut', 'Budget', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'check_compatible', '(', '&', 'self', ',', 'other', ':', '&', 'Self', ',', 'b', ':', '&', 'mut', 'Budget', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'check_target_header', '(', '&', 'self', ',', 'project', ':', 'Option', '<', 'ProjectId', '>', ',', 'b', ':', '&', 'mut', 'Budget', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'check_intersection', '(', '&', 'self', ',', 'other', ':', '&', 'Self', ',', 'project', ':', 'Option', '<', 'ProjectId', '>', ',', 'verify_existing_hash', ':', 'bool', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'check_inventory', '(', '&', 'self', ',', 'project', ':', 'ProjectId', ',', 'b', ':', '&', 'mut', 'Budget', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'check_layout', '(', '&', 'self', ',', 'project', ':', 'Option', '<', 'ProjectId', '>', ',', 'payload_hashes', ':', 'bool', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'check_payload_aliases', '(', '&', 'self', ',', 'digest', ':', 'BlobId', ',', 'length', ':', 'u64', ',', 'project', ':', 'ProjectId', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'check_insert', '(', '&', 'self', ',', 'reference', ':', '&', 'ObjectRef', ',', 'bytes', ':', '&', '[', 'u8', ']', ',', 'b', ':', '&', 'mut', 'Budget', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'raw', '(', '&', 'mut', 'self', ',', 'project', ':', 'ProjectId', ',', 'bytes', ':', 'Arc', '<', '[', 'u8', ']', '>', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'ObjectRef', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'put', '<', 'T', ':', 'Serialize', '>', '(', '&', 'mut', 'self', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'value', ':', '&', 'T', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'ObjectRef', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'persist_control_plan', '<', 'S', ':', 'AsyncStorage', '>', '(', '&', 'self', ',', 'storage', ':', '&', 'S', ',', 'plan', ':', '&', 'ObjectRef', ',', 'creation', ':', 'bool', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'confirm_persisted_nodes', '(', '&', 'self', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}]}, {'kind': 'fn', 'head': ['fn', 'read_raw', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'read_raw_with_pending', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'pending', ':', 'Option', '<', '&', 'ObjectBatch', '>', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'read_with_pending', '<', 'S', ':', 'AsyncStorage', ',', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'storage', ':', '&', 'S', ',', 'pending', ':', 'Option', '<', '&', 'ObjectBatch', '>', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'read_raw_with_context', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'read_loose_record', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'path', ':', '&', 'VirtualPath', ',', 'reference', ':', '&', 'ObjectRef', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'read_control_plan', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'creation', ':', 'bool', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'PublicationPlan', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'pack_source', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'b', ':', '&', 'mut', 'Budget', ')', '-', '>', 'Result', '<', 'PackSource', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'object_length', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'digest', ':', 'BlobId', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'u64', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'read_packed_resource', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'project', ':', 'ProjectId', ',', 'digest', ':', 'BlobId', ',', 'length', ':', 'u64', ',', 'b', ':', '&', 'mut', 'Budget', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', 'Vec', '<', 'u8', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'read', '<', 'S', ':', 'AsyncStorage', ',', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'read_with_context', '<', 'S', ':', 'AsyncStorage', ',', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'storage', ':', '&', 'S', ',', 'reference', ':', '&', 'ObjectRef', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'decode_envelope', '<', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'bytes', ':', '&', '[', 'u8', ']', ',', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'T', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'head_bytes', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ')', '-', '>', 'Result', '<', 'Option', '<', 'Vec', '<', 'u8', '>', '>', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'expected_reference', '<', 'T', ':', 'Serialize', '>', '(', 'project', ':', 'ProjectId', ',', 'role', ':', 'Role', ',', 'expected', ':', '&', 'T', ',', 'original', ':', '&', 'ObjectRef', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'verify_bootstrap', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'project', ':', 'ProjectId', ',', 'context', ':', '&', 'OperationContext', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'verify_bootstrap_with_budget', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'project', ':', 'ProjectId', ',', 'context', ':', '&', 'OperationContext', ',', 'budget', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'verify_bootstrap_in', '<', 'S', ':', 'AsyncStorage', '>', '(', 'storage', ':', '&', 'S', ',', 'project', ':', 'ProjectId', ',', 'context', ':', '&', 'OperationContext', ',', 'budget', ':', 'Option', '<', '&', 'mut', 'Budget', '>', ',', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'impl', 'head': ['impl', 'ObjectBatch'], 'attributes': [], 'members': [{'kind': 'fn', 'head': ['fn', 'merge', '(', '&', 'mut', 'self', ',', 'other', ':', 'Self', ',', 'b', ':', '&', 'mut', 'Budget', ')', '-', '>', 'Result', '<', '(', ')', '>'], 'attributes': []}, {'kind': 'fn', 'head': ['fn', 'merge_verified', '(', '&', 'mut', 'self', ',', 'other', ':', 'Self', ')'], 'attributes': []}]}]}
_EPH_BOUND_NAMES = frozenset(['AcceptedEventFacts', 'Arc', 'ArchiveSelectionChange', 'ArchivedResourceOwner', 'AssetId', 'AssetPath', 'AssetPaths', 'AssetPathsReplay', 'AssetPathsSelectionChange', 'AssetRecord', 'AssetRevision', 'AssetRevisionId', 'AsyncStorage', 'Author', 'AuthorOwner', 'AuthorizationRequirement', 'BATCH_ROLES', 'BTreeMap', 'BlobId', 'BlobReference', 'Bootstrap', 'BorrowedStorage', 'Branch', 'Budget', 'BudgetAllowance', 'BudgetExceeded', 'Buffer', 'ByteVerifiedCache', 'COLD_RESIDENT_BYTES', 'CONTROL_BYTES', 'Catalog', 'CellId', 'ChangeSetId', 'Checkpoint', 'CleanSavedEntrypointSource', 'Clone', 'CodecIdentity', 'Compare', 'CompositeUnproven', 'ConfirmedHead', 'ControlReservation', 'Copy', 'Count', 'Create', 'CreationPublicationPlan', 'CreationRegistry', 'D', 'DATA_BYTES', 'DateTime', 'Debug', 'Default', 'Delta', 'DependencyEdge', 'Deserialize', 'DeserializeOwned', 'Deserializer', 'Diff', 'Display', 'Domain', 'DomainFull', 'DomainFullSource', 'DomainStage', 'Effect', 'Entry', 'Envelope', 'Eq', 'Err', 'Error', 'Execute', 'FORMAT', 'Fact', 'FactEncode', 'Fixture', 'FnOnce', 'Folders', 'FoldersSelectionChange', 'From', 'FrozenFlush', 'FrozenPhysicalWitness', 'FrozenPrefixProjection', 'FrozenResourceSource', 'FrozenSaveWitness', 'Full', 'HEAD_COLLECTION_VERSION', 'HISTORY_BYTES', 'HISTORY_COUNT', 'HOT_RESIDENT_BYTES', 'HOT_STAGED_BYTES', 'HOT_WORK_UNITS', 'HashMap', 'Head', 'HeadView', 'HistoryAdmissionTask', 'HistoryEntry', 'HistoryLedger', 'HistoryNode', 'HistoryProjection', 'HistoryRoot', 'Image', 'ImageId', 'Import', 'ImportProof', 'Index', 'IndexMembership', 'IndexNode', 'IndexProjectionStepper', 'IndexRoot', 'Intent', 'Into', 'InvalidRequest', 'JsonShapeBounds', 'Key', 'Lane', 'Leaf', 'Limit', 'Limits', 'LiveSource', 'Loaded', 'Location', 'LockedProjectionBudgets', 'MAGIC', 'MAINTENANCE_SLICE_STAGE', 'MAINTENANCE_SLICE_VISITS', 'MAINTENANCE_SLICE_WORK', 'MAX_ACTIVE_AUTHORS', 'MAX_KNOWN_RESOURCE_IDENTITIES', 'MAX_OWNER_SET_DIFFERENCES', 'Mutex', 'NamespacedIdGenerator', 'Node', 'None', 'NotFound', 'ObjectBatch', 'ObjectRef', 'Ok', 'OperationContext', 'OperationFailed', 'Option', 'Ord', 'Origin', 'Other', 'PROJECT_FOLDERS_MAX_COUNT', 'PROJECT_FOLDERS_MAX_PATH_BYTES', 'PROJECT_FOLDERS_OBJECT_BYTES', 'PROJECT_HEAD_PATH', 'PackReader', 'PackSource', 'PackedV1', 'PageCache', 'PartialEq', 'PartialOrd', 'PendingReservations', 'Phase', 'PhysicalReadCapture', 'PhysicalReadObservation', 'PrefixProjectionCarrier', 'PreparedEvent', 'PreparedFlush', 'PreparedPublication', 'Preserve', 'PrincipalContext', 'Project', 'ProjectBootstrap', 'ProjectChangeSet', 'ProjectCommandError', 'ProjectCommandId', 'ProjectCommandRequest', 'ProjectCommandResult', 'ProjectCommandStatus', 'ProjectEditCursor', 'ProjectEditSessionId', 'ProjectEntryRef', 'ProjectErrorCode', 'ProjectExclusiveBackendWriter', 'ProjectFolderTombstone', 'ProjectHistoryState', 'ProjectId', 'ProjectPublisher', 'ProjectReferenceWriterGuard', 'ProjectRevision', 'ProjectSessionEditRequest', 'ProjectSessionEditStatus', 'ProjectSessionSaveHistory', 'ProjectedEvent', 'ProjectionBudgets', 'ProjectionSource', 'ProjectionStep', 'Publication', 'PublicationFence', 'PublicationLane', 'PublicationPlan', 'Published', 'PublishedCommit', 'QuotaSet', 'RawBody', 'ReadCapture', 'ReaderProtocol', 'Ready', 'Redo', 'ReferenceLoaded', 'ReferenceProjectionCompletion', 'RegisteredTemplate', 'RegularEventProjectionCommitment', 'RegularWalShape', 'Representation', 'Request', 'RequestData', 'RequestDataBorrowed', 'ResourceAllocation', 'ResourceArchive', 'ResourceArchiveEntry', 'ResourceContentProof', 'ResourceImageProof', 'ResourceMetadataRoots', 'ResourceSelectionChange', 'ResourceTopology', 'Result', 'ResultIndex', 'ResultOnly', 'Role', 'Runtime', 'S', 'Save', 'SaveCompletion', 'SavePolicy', 'SaveReplayKind', 'SavedBodyProof', 'SavedOwner', 'SavedReceipt', 'SavedSelection', 'SelectionChange', 'Self', 'Serialize', 'Settings', 'SettingsSelectionChange', 'Single', 'Sized', 'Some', 'StateIndex', 'StateRoot', 'StorageError', 'StorageScheme', 'StoredEntry', 'String', 'T', 'TerminalOutcome', 'TerminalResult', 'TransportJsonLimits', 'Undo', 'Utc', 'V', 'VERSION', 'Value', 'Vec', 'VerifiedBatch', 'VerifiedDeclared', 'VerifiedResourceSource', 'VirtualPath', 'VisitPhase', 'W', 'WalFrame', 'WalIndex', 'WalKind', 'WalProjectionJob', 'WalReservation', 'Weak', 'WeakHistoryNode', 'Write', '_', '_000', '_000_000', '_bytes', '_role', 'a', 'actual', 'actual_diff', 'actual_items', 'adapter', 'add', 'admit', 'admit_facts', 'admit_result_details', 'admit_result_facts', 'admit_wal_refs', 'after', 'after_catalog', 'after_folders', 'after_owners', 'after_revision', 'all', 'allocation', 'allowance_tests', 'and_then', 'any', 'archive', 'archive_at', 'archive_image', 'as', 'as_bytes', 'as_raw', 'as_ref', 'as_slice', 'assert', 'assert_eq', 'asset', 'asset_paths', 'asset_paths_at', 'assets', 'async', 'at', 'audit_native_json', 'audit_work', 'author', 'author_binding', 'author_revision', 'auxiliary', 'await', 'axes', 'axis', 'b', 'base', 'batch_retained_weight', 'before', 'before_archive', 'before_catalog', 'before_folders', 'before_owners', 'before_revision', 'before_settings', 'binary', 'binary_error', 'binary_limits', 'bind_pack', 'binding', 'blob_role', 'body', 'body_targets', 'bool', 'bounded', 'budget', 'bytes', 'cache', 'caller', 'canonical_author_content', 'canonical_codec', 'canonical_version', 'cap', 'capture', 'catalog', 'cell_id', 'cell_permission', 'cell_storage', 'cfg', 'cfg_attr', 'changed_images', 'charge', 'charged', 'charged_bytes', 'check', 'check_compatible', 'check_compatible_verified', 'check_insert', 'check_intersection', 'check_inventory', 'check_layout', 'check_payload_aliases', 'check_target_header', 'checked_add', 'checked_mul', 'checked_sub', 'checkpoint', 'checkpoint_entry', 'chrono', 'clone', 'closure', 'closure_integrity_tests', 'codec', 'cold', 'collectible_path_digest', 'collections', 'column', 'combined', 'command', 'command_id', 'compare', 'compatibility_work_upper', 'confirm', 'confirm_node', 'confirm_persisted_nodes', 'const', 'contains_key', 'content', 'context', 'control_reservation', 'copy_from_slice', 'count', 'counters', 'covered_frame_id', 'covered_sequence', 'crate', 'creation', 'cursor', 'data', 'db', 'de', 'debug_assertions', 'declared', 'declared_integrity_tests', 'decode', 'decode_envelope', 'decode_error', 'decoded', 'decoded_text_extra', 'default', 'define_id', 'delta', 'delta_version', 'deny_unknown_fields', 'dependencies', 'depth', 'derive', 'derive_change', 'derive_domain_allocation', 'derive_image', 'descriptor', 'descriptor_matches', 'deserialize', 'deserialize_with', 'deserializer', 'detect_object_role', 'digest', 'dirty_at_delete', 'doc', 'domain', 'downgrade', 'e', 'effect', 'else', 'empty', 'encode', 'encode_for_role', 'encode_object', 'encode_profile', 'end', 'entries', 'entry', 'entrypoints', 'enum', 'enumerate', 'envelope', 'envelope_project', 'envelope_role', 'epoch', 'error', 'escrow_failure', 'escrow_tests', 'expect', 'expected', 'expected_objects', 'expected_reference', 'expired_result_snapshots_through', 'extend', 'extend_from_slice', 'extra', 'false', 'feature', 'file', 'filter', 'final_digest', 'final_head', 'first', 'first_key_value', 'first_need', 'flush', 'fmt', 'fn', 'folders', 'folders_at', 'for', 'for_bytes', 'format', 'forward_diff', 'forward_requirements', 'found_project', 'from', 'from_bytes', 'from_slice', 'frozen_binding', 'frozen_cursor', 'frozen_owners', 'frozen_previous', 'frozen_save_binding', 'frozen_saved', 'frozen_sequence', 'frozen_state', 'fund_from', 'fund_pair', 'get', 'head', 'head_bytes', 'header', 'height', 'hidden', 'history', 'history_ledger', 'history_nodes', 'history_payloads', 'history_summary', 'hot', 'id', 'if', 'image', 'image_identity', 'images', 'impl', 'in', 'incoming', 'index', 'index_node_count', 'index_nodes', 'input', 'insert', 'insert_str', 'insertion_work_upper', 'inspect_packed_object_for_test', 'interpret_effect', 'interpret_save_effect', 'into_raw', 'invalid', 'inventory_work_upper', 'io', 'is_directory', 'is_empty', 'is_err', 'is_none', 'is_some', 'items', 'iter', 'iter_mut', 'key', 'kind', 'label', 'last_sequence', 'ledger_facts', 'left', 'legacy', 'len', 'length', 'let', 'lexical', 'lexical_work', 'limits', 'line', 'live_source', 'load', 'locate', 'locate_with_context', 'location', 'lock', 'logical', 'logical_id', 'logical_io', 'm', 'maintenance_slice', 'manifest', 'map', 'map_err', 'match', 'max', 'max_key', 'measure_payload_for_role', 'mem', 'merge', 'merge_charged', 'merge_verified', 'message', 'meta', 'metadata', 'metadata_async', 'metadata_bytes', 'metered', 'min', 'min_key', 'missing', 'mod', 'mut', 'n', 'native', 'native_allocation', 'native_work', 'need', 'new', 'new_objects', 'next', 'node', 'nodes', 'not', 'note_decode', 'notify_lane', 'object_batch_integrity_tests', 'object_length', 'objects', 'ok', 'ok_or_else', 'open', 'open_preview', 'open_with_budget', 'operation', 'operation_history', 'or_else', 'or_insert', 'or_insert_with', 'origin', 'original', 'original_job_phase_funding_preserves_cumulative_consumption_on_all_axes', 'other', 'outcome', 'output', 'output_content', 'owner', 'owners', 'pack_index', 'pack_is_bound', 'pack_source', 'pack_store', 'pages', 'panic', 'parent', 'parse_and_compare', 'path', 'paths', 'payload', 'payload_hashes', 'pending', 'pending_plan', 'per_object', 'persist', 'persist_control_plan', 'phase', 'physical', 'pinned_content', 'plan', 'plan_path', 'populate', 'populate_template', 'preflight_transport_lexical_work', 'previous', 'principal', 'profile', 'project', 'projection_commitment', 'ptr_eq', 'pub', 'publication', 'publication_context', 'publication_generation', 'published_commit', 'published_revision', 'publisher', 'push_str', 'put', 'quota_set', 'raw', 'read', 'read_async', 'read_control_plan', 'read_if_length_matches_async', 'read_lineage', 'read_loose_record', 'read_mixed', 'read_mixed_raw', 'read_packed_resource', 'read_payload', 'read_raw', 'read_raw_with_context', 'read_raw_with_pending', 'read_record', 'read_with_context', 'read_with_pending', 'reader', 'reader_protocol', 'reanchored', 'record', 'record_decode', 'record_retention_archive_image', 'record_stage', 'records', 'recovery_record_transport', 'redo', 'redo_count', 'reference', 'reference_folders', 'reference_preparation', 'refs', 'related_images', 'remaining', 'remaining_allowance', 'rename_all', 'repeated_original_plan_queries_exhaust_the_one_owner_without_budget_reset', 'replace', 'replay_save_step', 'repr', 'representation', 'request', 'require', 'require_projection_room', 'require_remaining', 'required_option', 'reserve_decode_nodes', 'reserve_reuse_tree_insert', 'resident', 'resident_trace', 'resource_archive', 'resource_catalog', 'resource_catalog_at', 'resource_object_path', 'result', 'result_budget', 'result_budget_tests', 'result_fact_budget_tests', 'results', 'retained_reservation', 'retention', 'return', 'reverse', 'reverse_diff', 'reverse_requirements', 'revision', 'revisions', 'right', 'role', 'root', 'root_view', 'roots', 'run', 'runtime', 'same_reader_protocol', 'saturating_add', 'saturating_sub', 'save', 'save_binding', 'save_proof', 'save_replay', 'save_witness', 'saved', 'saved_anchor', 'saved_content_reference', 'saved_image_at_creation', 'saved_through', 'scan_object', 'schema', 'scoped', 'second', 'second_need', 'selected', 'selected_archive', 'selected_asset_catalog', 'selected_folders', 'selected_resource_catalog', 'selected_settings', 'selection', 'self', 'semantic', 'semantic_digest', 'sequence', 'serde', 'serde_json', 'set_retention_capture', 'settings', 'settings_at', 'shape', 'size_of', 'skip_serializing_if', 'slice', 'snapshot_archive', 'snapshot_catalog', 'snapshot_folders', 'snapshot_owners', 'snapshot_saved', 'snapshot_selected_archive', 'snapshot_selected_asset_catalog', 'snapshot_selected_folders', 'snapshot_selected_resource_catalog', 'snapshot_settings', 'source', 'source_content', 'source_digest', 'source_state_digest', 'split_key', 'stage', 'stage_domain_full', 'stage_packed_records_for_test', 'staged', 'staging', 'starts_with', 'state', 'status', 'std', 'step', 'storage', 'storage_generation', 'store_immutable_at', 'store_resource_object_bounded', 'str', 'string_bytes', 'struct', 'super', 'supports_object_collection', 'sync', 'tag', 'tail', 'take', 'take_allowance', 'take_pair', 'take_remaining', 'target', 'target_arch', 'terminal', 'test', 'text', 'through_state', 'tip', 'to', 'to_string', 'to_value', 'to_vec', 'to_writer', 'total', 'track_caller', 'trash', 'tree', 'true', 'try_from', 'try_reserve_exact', 'type', 'type_name', 'u16', 'u32', 'u64', 'u8', 'undo', 'undo_count', 'unused', 'unwrap', 'unwrap_or', 'updated_at', 'upgrade', 'upper', 'use', 'used', 'usize', 'validate', 'value', 'values', 'verified', 'verify_auxiliary', 'verify_bootstrap', 'verify_bootstrap_in', 'verify_bootstrap_with_budget', 'verify_declared', 'verify_existing_hash', 'verify_full_source_publication', 'verify_immutable', 'verify_resource_archive_context', 'verify_resource_source', 'verify_saved_image', 'version', 'visit', 'visit_attempts', 'visit_charged', 'visit_exhausted', 'visit_trace', 'visits', 'w', 'wal_budget', 'wal_epoch', 'wal_projection', 'wal_reservation', 'wal_sequence', 'wal_tip', 'warm_image_lookup', 'weight', 'windows', 'with_budget', 'with_capacity', 'with_escrow', 'witness', 'work', 'working_schema', 'write', 'write_object', 'write_payload', 'x0f', 'x3f', 'x80'])


_EPH_VISIT_PHASE_REPR = ['#', '[', 'repr', '(', 'usize', ')', ']', 'pub', '(', 'crate', ')', 'enum', 'VisitPhase', '{', 'Other', ',', 'Domain', ',', 'HistoryProjection', ',', 'HistoryLedger', ',', 'FactEncode', ',', 'ResultIndex', ',', 'StateIndex', ',', 'WalIndex', ',', '}']

def _eph_tokens(source):
    return _token_values(_rust_tokens(source))


def _eph_direct_items(text, source_path):
    # Actual-source profile: one isolated ImageId module; two whole-token-fixed
    # ID helpers. No suffix stripping and no general macro-name whitelist.
    source = _explicit_production_source(text)
    tokens = _rust_tokens(source); groups = _rust_groups(tokens)
    image_module = _eph_tokens('mod image_identity { use std::result::Result; cell_id::define_id!(pub struct ImageId("authorimage")); }')
    at = 0; ordinal = 0; image_count = 0; helpers = set(); allowed_bangs = set()
    while at < len(tokens):
        beginning = at
        while _token_values(tokens[at:at+2]) == ['#','[']:
            at = groups[at+1]+1
        end = _rust_item_end(tokens, at, groups)
        if end is None:
            raise ValueError('unsupported complete top-level item/path')
        words = _token_values(tokens[beginning:end+1])
        if words == image_module:
            if source_path != _EPH_SCHEMA or ordinal != 12 or image_count:
                raise ValueError('ImageId module must be the sole reviewed schema item at ordinal 12')
            image_count += 1
            allowed_bangs.add(beginning + words.index('!'))
        else:
            records = _direct_rust_items(source[tokens[beginning][2]:tokens[end][3]])
            if len(records) != 1:
                raise ValueError('unsupported top-level item multiplicity')
            record = records[0]
            if (source_path == _EPH_PARENT and record['kind'] == 'fn'
                    and record['name'] in {'derive_image','derive_change'}):
                name = record['name']; expected = _EPH_METHOD_PROFILE[name]
                if (name in helpers or record['attributes'].strip()
                        or _token_values(record['head']) != expected['head']
                        or _eph_tokens(record['body']) != expected['body']):
                    raise ValueError('reviewed complete ID helper token shape drift: '+name)
                bangs = [i for i in range(beginning,end+1) if tokens[i][1] == '!']
                if len(bangs) != 1 or tokens[bangs[0]-1][1] != 'format':
                    raise ValueError('reviewed ID helper macro multiplicity/path')
                helpers.add(name); allowed_bangs.add(bangs[0])
            if (source_path == _EPH_CODEC and record['kind'] == 'impl'
                    and _token_values(record['head']) == ['impl', 'Budget']):
                # Only the format! inside each complete frozen diagnostic
                # method is approved. Extra Budget macros remain visible/refused.
                for name in ('Budget.visit', 'Budget.take_allowance', 'Budget.resident'):
                    expected = _EPH_DIAGNOSTIC_METHOD_TOKENS[name]
                    starts = [i for i in range(beginning, end-len(expected)+2)
                              if tokens[i][1] == expected[0]
                              and _token_values(tokens[i:i+len(expected)]) == expected]
                    if len(starts) != 1:
                        raise ValueError('reviewed complete diagnostic method drift: '+name)
                    start = starts[0]
                    bangs = [i for i in range(start,start+len(expected)) if tokens[i][1] == '!']
                    if (len(bangs) != 1 or tokens[bangs[0]-1][1] != 'format'
                            or tokens[bangs[0]+1][1] != '('):
                        raise ValueError('reviewed diagnostic macro multiplicity/path: '+name)
                    allowed_bangs.add(bangs[0])
            if (source_path == _EPH_CODEC and record['kind'] == 'fn'
                    and record['name'] == 'decode'):
                # One complete fixed decoder owns its failure-only context
                # closure. The two original resident charges, preflight and
                # canonical comparison remain part of the exact token shape.
                expected = _EPH_DIAGNOSTIC_METHOD_TOKENS['decode']
                if words != expected:
                    raise ValueError('reviewed complete diagnostic function drift: decode')
                bangs = [i for i in range(beginning, end+1) if tokens[i][1] == '!']
                if (len(bangs) != 1 or tokens[bangs[0]-1][1] != 'format'
                        or tokens[bangs[0]+1][1] != '('):
                    raise ValueError('reviewed diagnostic macro multiplicity/path: decode')
                allowed_bangs.add(bangs[0])
        at = end+1; ordinal += 1
    if image_count != (1 if source_path == _EPH_SCHEMA else 0):
        raise ValueError('missing or misplaced isolated ImageId module')
    if helpers != ({'derive_image','derive_change'} if source_path == _EPH_PARENT else set()):
        raise ValueError('missing reviewed ID helper')
    # Validate the complete original stream; only the exact isolated/whole-method
    # invocation sites above are permitted. Nothing is erased, including nested source.
    for index, token in enumerate(tokens):
        if (token[1] == '!' and index > 0 and tokens[index-1][0] == 'identifier'
                and index+1 < len(tokens) and tokens[index+1][1] in ('(','[','{')
                and index not in allowed_bangs):
            raise ValueError('unsupported macro invocation outside exact reviewed source scope')
    return _direct_rust_items(source)


def _eph_one(items, kind, name):
    found = [item for item in items if item['kind'] == kind and item['name'] == name]
    if len(found) != 1:
        raise ValueError('expected one direct '+kind+' '+name)
    return found[0]


def _eph_method(items, owner, name):
    # Both reviewed ObjectBatch impl blocks remain closed by the declaration
    # profile. A method must occur exactly once across this exact owner inventory.
    impls = [item for item in items if item['kind']=='impl'
             and _token_values(item['head'])==['impl',owner]]
    expected_count = {'Head': 1, 'ObjectRef': 1, 'ObjectBatch': 2, 'Budget': 1}.get(owner)
    if expected_count is None or len(impls) != expected_count:
        raise ValueError('unexpected reviewed direct impl inventory for '+owner)
    members = [member for item in impls for member in _direct_rust_items(item['body'])]
    return _eph_one(members, 'fn', name)


def _eph_attributes(attributes, serde_shape):
    tokens=_rust_tokens(attributes);groups=_rust_groups(tokens);at=0
    allowed={'Clone','Copy','Debug','Default','Eq','PartialEq','Ord','PartialOrd','Serialize','Deserialize'}
    while at<len(tokens):
        if _token_values(tokens[at:at+2])!=['#','[']:
            return False
        end=groups[at+1];words=_token_values(tokens[at+2:end])
        if words[:2]==['derive','(']:
            if any(t[0]=='identifier' and t[1] not in allowed for t in tokens[at+3:end]):
                return False
        elif words!=serde_shape:
            return False
        at=end+1
    return _strict_serde_declaration(attributes,serde_shape)


def _eph_declaration_shape(item, source_path=None, impl_owner=None):
    shape = {'kind': item['kind'], 'head': _token_values(item['head']),
             'attributes': _eph_tokens(item['attributes'])}
    if item['kind'] in {'struct', 'enum'} or (item['kind'] == 'mod' and item['braced']):
        # Payload/header field changes require an explicit reviewed profile diff.
        shape['body'] = _eph_tokens(item['body'])
    if item['kind'] == 'impl':
        # Close generic/trait/inherent impl owners AND their member inventory.
        # An added impl Envelope<T>, including a constructor spelling Self, is
        # rejected before any assumption about its construction syntax.
        members = _direct_rust_items(item['body'])
        constants = [member for member in members if member['kind'] == 'const']
        if constants:
            # The four original caps are shared with the S1 transition budget.
            # Freeze their COMPLETE direct declarations, including visibility,
            # order, type and literal value. This grants no other impl const,
            # alias, conditional declaration or nested declaration permission.
            declarations = _eph_tokens('''
                pub(crate) const HOT_WORK_UNITS: u64 = 512 << 20;
                pub(crate) const HOT_STAGED_BYTES: u64 = 64 << 20;
                pub(crate) const HOT_RESIDENT_BYTES: u64 = 64 << 20;
                pub(crate) const COLD_RESIDENT_BYTES: u64 = 2048 << 20;
            ''')
            if (source_path != _EPH_CODEC or shape['head'] != ['impl', 'Budget']
                    or len(constants) != 4
                    or any(member['kind'] != 'const' for member in members[:4])
                    or _eph_tokens(item['body'])[:len(declarations)] != declarations):
                raise ValueError('unsupported impl constant declaration')
            shape['constant_declarations'] = declarations
        if any(member['kind'] != 'fn' for member in members[len(constants):]):
            raise ValueError('unsupported impl member declaration')
        owner = 'Budget' if shape['head'] == ['impl', 'Budget'] else None
        shape['members'] = [_eph_declaration_shape(member, source_path, owner) for member in members]
    if item['kind'] == 'fn':
        if (source_path == _EPH_CODEC and impl_owner == 'Budget'
                and item['name'] in {'hot', 'cold'}):
            # Pin all factory axes and the exact constant references together.
            # Extracting a shared cap must not loosen the original other axes.
            shape['body'] = _eph_tokens(item['body'])
        # Inner items can introduce globally applicable impls even inside a
        # function. Current reviewed functions contain none. Close all such
        # declarations rather than guessing lexical shadowing/dataflow.
        forbidden = {'const','static','fn','use','type','mod','extern','struct',
                     'enum','trait','union','impl','macro','macro_rules'}
        if any(kind == 'identifier' and value in forbidden
               for kind,value,*_ in _rust_tokens(item['body'])):
            # Only this full reviewed method owns the three local slice constants.
            # No arbitrary const/type/use/function/impl declaration is admitted.
            expected = _EPH_METHOD_PROFILE['Budget.maintenance_slice']
            if (item['attributes'].strip()
                    or _token_values(item['head']) != expected['head']
                    or _eph_tokens(item['body']) != expected['body']):
                raise ValueError('unsupported nested declaration in function')
    return shape


def _eph_inert_string_constant(item):
    # Preserve the existing scanner's literal-decoy positive test. Only a
    # direct, unreferenced &str literal with no attributes can be ignored.
    # Its name must be absent from ALL reviewed identifiers (incl import roots).
    tokens = item['head']; words = _token_values(tokens)
    return (item['kind'] == 'const' and not item['attributes'].strip()
            and len(words) == 8 and words[0] == 'const'
            and tokens[1][0] == 'identifier' and words[1] not in _EPH_BOUND_NAMES
            and words[2:6] == [':','&','str','=']
            and tokens[6][0] == 'literal' and words[6].startswith(('"','r"','r#'))
            and words[7] == ';')


def _eph_reviewed_save_policy_cfg(tokens, groups, at, source_path):
    # One exact feature-gated conversion item, at direct schema scope only.
    # No arbitrary cfg, conditional header, field, method or module opt-in.
    expected = _EPH_SAVE_POLICY_IMPL
    return (source_path == _EPH_SCHEMA
            and _token_values(tokens[at:at+len(expected)]) == expected
            and not any(opening < at < closing
                        for opening, closing in groups.items() if opening < closing))


def _eph_reviewed_visit_phase_repr(tokens, groups, at, source_path):
    # One complete direct codec enum; no conditional/wire-header repr opt-in.
    expected = _EPH_VISIT_PHASE_REPR
    return (source_path == _EPH_CODEC
            and _token_values(tokens[at:at+len(expected)]) == expected
            and not any(opening < at < closing
                        for opening, closing in groups.items() if opening < closing))


# Closed diagnostics: exact Native opt-in module edge, complete fixed Budget
# methods and the complete decoder. This grants no general attribute or macro
# permission; resident's Release track_caller is bound to its exact whole body.
_EPH_NATIVE_RESIDENT_MODULE = ['#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'mod', 'resident_trace', ';']
_EPH_DIAGNOSTIC_METHOD_TOKENS = {'Budget.with_escrow': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']', 'pub', '(', 'crate', ')', 'fn', 'with_escrow', '<', 'T', '>', '(', '&', 'mut', 'self', ',', 'upper', ':', 'BudgetAllowance', ',', 'run', ':', 'impl', 'FnOnce', '(', '&', 'mut', 'Self', ')', '-', '>', 'Result', '<', 'T', '>', ',', ')', '-', '>', 'Result', '<', 'T', '>', '{', 'let', 'mut', 'scoped', '=', 'self', '.', 'take_allowance', '(', 'upper', '.', 'visits', ',', 'upper', '.', 'logical_io', ',', 'upper', '.', 'work', ',', 'upper', '.', 'stage', ',', 'upper', '.', 'resident', ',', ')', '.', 'map_err', '(', '|', 'mut', 'error', '|', '{', 'error', '.', 'message', '.', 'insert_str', '(', '0', ',', '"synchronous domain escrow: "', ')', ';', 'error', '}', ')', '?', ';', 'scoped', '.', 'phase', '=', 'self', '.', 'phase', ';', 'let', 'result', '=', 'run', '(', '&', 'mut', 'scoped', ')', ';', 'let', 'unused', '=', 'scoped', '.', 'remaining_allowance', '(', ')', ';', 'require', '(', 'unused', '.', 'visits', '<', '=', 'upper', '.', 'visits', '&', '&', 'unused', '.', 'logical_io', '<', '=', 'upper', '.', 'logical_io', '&', '&', 'unused', '.', 'work', '<', '=', 'upper', '.', 'work', '&', '&', 'unused', '.', 'stage', '<', '=', 'upper', '.', 'stage', '&', '&', 'unused', '.', 'resident', '<', '=', 'upper', '.', 'resident', ',', '"escrow cannot introduce another budget"', ',', ')', '?', ';', 'let', 'mut', 'counters', '=', '[', '0', ';', '8', ']', ';', 'for', '(', 'index', ',', 'count', ')', 'in', 'counters', '.', 'iter_mut', '(', ')', '.', 'enumerate', '(', ')', '{', '*', 'count', '=', 'self', '.', 'visit_attempts', '[', 'index', ']', '.', 'checked_add', '(', 'scoped', '.', 'visit_attempts', '[', 'index', ']', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"escrow visit accounting"', ')', ')', '?', ';', '}', 'let', 'charged', '=', 'self', '.', 'visit_charged', '.', 'checked_add', '(', 'scoped', '.', 'visit_charged', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"escrow charged accounting"', ')', ')', '?', ';', 'let', 'remaining', '=', 'self', '.', 'remaining_allowance', '(', ')', '.', 'checked_add', '(', 'unused', ')', '?', ';', 'self', '.', 'visit_charged', '=', 'charged', ';', 'self', '.', 'visit_attempts', '.', 'copy_from_slice', '(', '&', 'counters', ')', ';', 'self', '.', 'visit_exhausted', '|', '=', 'scoped', '.', 'visit_exhausted', ';', 'self', '.', 'visits', '=', 'remaining', '.', 'visits', ';', 'self', '.', 'logical_io', '=', 'remaining', '.', 'logical_io', ';', 'self', '.', 'work', '=', 'remaining', '.', 'work', ';', 'self', '.', 'staged', '=', 'remaining', '.', 'stage', ';', 'self', '.', 'resident', '=', 'remaining', '.', 'resident', ';', 'result', '}'], 'Budget.visit': ['#', '[', 'cfg_attr', '(', 'all', '(', 'test', ',', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ',', 'track_caller', ')', ']', 'pub', 'fn', 'visit', '(', '&', 'mut', 'self', ')', '-', '>', 'Result', '<', '(', ')', '>', '{', '#', '[', 'cfg', '(', 'all', '(', 'test', ',', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ')', ']', 'if', 'self', '.', 'visits', '.', 'checked_add', '(', 'self', '.', 'visit_charged', ')', '=', '=', 'Some', '(', '2', '5', '6', ')', '|', '|', 'self', '.', 'visits', '.', 'checked_add', '(', 'self', '.', 'visit_charged', ')', '=', '=', 'Some', '(', '1', '_000_000', ')', '{', 'visit_trace', ':', ':', 'record', '(', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ',', 'self', '.', 'visits', '=', '=', '0', ')', ';', '}', 'let', 'index', '=', 'self', '.', 'phase', 'as', 'usize', ';', 'self', '.', 'visit_attempts', '[', 'index', ']', '=', 'self', '.', 'visit_attempts', '[', 'index', ']', '.', 'checked_add', '(', '1', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"visit attribution overflow"', ')', ')', '?', ';', 'match', 'Self', ':', ':', 'take', '(', '&', 'mut', 'self', '.', 'visits', ',', '1', ',', '"object visits / NeedsCold"', ')', '{', 'Ok', '(', '(', ')', ')', '=', '>', '{', 'self', '.', 'visit_charged', '=', 'self', '.', 'visit_charged', '.', 'checked_add', '(', '1', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"visit attribution overflow"', ')', ')', '?', ';', 'Ok', '(', '(', ')', ')', '}', 'Err', '(', '_', ')', '=', '>', '{', 'self', '.', 'visit_exhausted', '=', 'true', ';', 'Err', '(', 'budget', '(', 'format', '!', '(', '"object visits / NeedsCold; charged={}; failed_phase={:?}; attempts[Other,Domain,HistoryProjection,HistoryLedger,FactEncode,ResultIndex,StateIndex,WalIndex]={:?}"', ',', 'self', '.', 'visit_charged', ',', 'self', '.', 'phase', ',', 'self', '.', 'visit_attempts', ')', ')', ')', '}', '}', '}'], 'Budget.take_allowance': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']', 'pub', '(', 'crate', ')', 'fn', 'take_allowance', '(', '&', 'mut', 'self', ',', 'visits', ':', 'u64', ',', 'io', ':', 'u64', ',', 'work', ':', 'u64', ',', 'stage', ':', 'u64', ',', 'resident', ':', 'u64', ',', ')', '-', '>', 'Result', '<', 'Self', '>', '{', 'if', 'self', '.', 'visits', '<', 'visits', '|', '|', 'self', '.', 'logical_io', '<', 'io', '|', '|', 'self', '.', 'work', '<', 'work', '|', '|', 'self', '.', 'staged', '<', 'stage', '|', '|', 'self', '.', 'resident', '<', 'resident', '{', '#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'resident_trace', ':', ':', 'escrow_failure', '(', 'self', '.', 'phase', ',', '[', 'visits', ',', 'io', ',', 'work', ',', 'stage', ',', 'resident', ']', ',', '[', 'self', '.', 'visits', ',', 'self', '.', 'logical_io', ',', 'self', '.', 'work', ',', 'self', '.', 'staged', ',', 'self', '.', 'resident', ',', ']', ',', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ',', ')', ';', 'return', 'Err', '(', 'budget', '(', 'format', '!', '(', '"job phase escrow unavailable; phase={:?}; requested[visits,logical_io,work,stage,resident]={:?}; remaining[visits,logical_io,work,stage,resident]={:?}"', ',', 'self', '.', 'phase', ',', '[', 'visits', ',', 'io', ',', 'work', ',', 'stage', ',', 'resident', ']', ',', '[', 'self', '.', 'visits', ',', 'self', '.', 'logical_io', ',', 'self', '.', 'work', ',', 'self', '.', 'staged', ',', 'self', '.', 'resident', ']', ',', ')', ')', ')', ';', '}', 'self', '.', 'visits', '-', '=', 'visits', ';', 'self', '.', 'logical_io', '-', '=', 'io', ';', 'self', '.', 'work', '-', '=', 'work', ';', 'self', '.', 'staged', '-', '=', 'stage', ';', 'self', '.', 'resident', '-', '=', 'resident', ';', 'Ok', '(', 'Self', '{', 'phase', ':', 'VisitPhase', ':', ':', 'Other', ',', 'visit_attempts', ':', '[', '0', ';', '8', ']', ',', 'visit_charged', ':', '0', ',', 'visit_exhausted', ':', 'false', ',', 'visits', ',', 'logical_io', ':', 'io', ',', 'work', ',', 'staged', ':', 'stage', ',', 'resident', ',', 'retention', ':', 'self', '.', 'retention', '.', 'clone', '(', ')', ',', 'pack_source', ':', 'self', '.', 'pack_source', '.', 'clone', '(', ')', ',', '}', ')', '}'], 'Budget.resident': ['#', '[', 'track_caller', ']', 'pub', 'fn', 'resident', '(', '&', 'mut', 'self', ',', 'n', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>', '{', '#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'resident_trace', ':', ':', 'record', '(', 'n', ',', 'self', '.', 'resident', ',', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ')', ';', 'let', 'remaining', '=', 'self', '.', 'resident', ';', 'match', 'Self', ':', ':', 'take', '(', '&', 'mut', 'self', '.', 'resident', ',', 'n', ',', '"decoded resident"', ')', '{', 'Ok', '(', '(', ')', ')', '=', '>', 'Ok', '(', '(', ')', ')', ',', 'Err', '(', 'mut', 'error', ')', '=', '>', '{', 'let', 'caller', '=', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ';', 'error', '.', 'message', '.', 'push_str', '(', '&', 'format', '!', '(', '"; requested={n}; remaining={remaining}; caller={}:{}:{}"', ',', 'caller', '.', 'file', '(', ')', ',', 'caller', '.', 'line', '(', ')', ',', 'caller', '.', 'column', '(', ')', ',', ')', ')', ';', 'Err', '(', 'error', ')', '}', '}', '}'], 'Budget.stage': ['#', '[', 'cfg_attr', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ',', 'track_caller', ')', ']', 'pub', 'fn', 'stage', '(', '&', 'mut', 'self', ',', 'n', ':', 'u64', ')', '-', '>', 'Result', '<', '(', ')', '>', '{', '#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'resident_trace', ':', ':', 'record_stage', '(', 'n', ',', 'self', '.', 'staged', ',', 'std', ':', ':', 'panic', ':', ':', 'Location', ':', ':', 'caller', '(', ')', ')', ';', 'Self', ':', ':', 'take', '(', '&', 'mut', 'self', '.', 'staged', ',', 'n', ',', '"staging"', ')', '}'], 'Budget.note_decode': ['pub', '(', 'crate', ')', 'fn', 'note_decode', '<', 'T', '>', '(', '&', 'self', ',', '_role', ':', 'Role', ',', '_bytes', ':', 'u64', ')', '{', '#', '[', 'cfg', '(', 'not', '(', 'target_arch', '=', '"wasm32"', ')', ')', ']', 'resident_trace', ':', ':', 'record_decode', '(', 'std', ':', ':', 'any', ':', ':', 'type_name', ':', ':', '<', 'T', '>', '(', ')', ',', '_role', ',', '_bytes', ',', 'self', '.', 'resident', ')', ';', '}'], 'decode': ['pub', '(', 'crate', ')', 'fn', 'decode', '<', 'T', ':', 'DeserializeOwned', '+', 'Serialize', '>', '(', 'bytes', ':', '&', '[', 'u8', ']', ',', 'role', ':', 'Role', ',', 'b', ':', '&', 'mut', 'Budget', ',', ')', '-', '>', 'Result', '<', 'T', '>', '{', 'let', '(', 'depth', ',', 'items', ',', 'string_bytes', ')', '=', 'profile', '(', 'role', ')', ';', 'let', 'lexical', '=', 'crate', ':', ':', 'history_payloads', ':', ':', 'preflight_transport_lexical_work', '(', 'bytes', ',', 'crate', ':', ':', 'history_payloads', ':', ':', 'TransportJsonLimits', '{', 'bytes', ':', 'role', '.', 'cap', '(', ')', ',', 'depth', ',', 'items', ',', 'work', ':', 'b', '.', 'work', '.', 'min', '(', 'role', '.', 'cap', '(', ')', '.', 'saturating_add', '(', 'items', ')', ')', ',', 'string_bytes', ',', '}', ',', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'b', '.', 'work', '(', 'lexical', ')', '?', ';', 'let', 'parse_and_compare', '=', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '.', 'checked_mul', '(', '2', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"decode pass overflow"', ')', ')', '?', ';', 'b', '.', 'work', '(', 'parse_and_compare', ')', '?', ';', 'b', '.', 'note_decode', ':', ':', '<', 'T', '>', '(', 'role', ',', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', ';', 'let', 'decode_error', '=', '|', 'mut', 'error', ':', 'crate', ':', ':', 'ProjectCommandError', '|', '{', 'error', '.', 'message', '.', 'push_str', '(', '&', 'format', '!', '(', '"; decode role={role:?}; type={}; bytes={}"', ',', 'std', ':', ':', 'any', ':', ':', 'type_name', ':', ':', '<', 'T', '>', '(', ')', ',', 'bytes', '.', 'len', '(', ')', ',', ')', ')', ';', 'error', '}', ';', 'b', '.', 'resident', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '.', 'map_err', '(', '&', 'decode_error', ')', '?', ';', 'if', 'role', '=', '=', 'Role', ':', ':', 'ImportProof', '{', 'let', 'native', '=', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '.', 'checked_mul', '(', '3', '2', ')', '.', 'and_then', '(', '|', 'n', '|', 'n', '.', 'checked_add', '(', '6', '5', '5', '3', '6', ')', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"ImportProof decode native upper"', ')', ')', '?', ';', 'b', '.', 'work', '(', 'native', ')', '?', ';', 'b', '.', 'stage', '(', 'native', ')', '?', ';', 'b', '.', 'resident', '(', 'native', ')', '.', 'map_err', '(', 'decode_error', ')', '?', ';', '}', 'if', 'role', '=', '=', 'Role', ':', ':', 'Folders', '|', '|', 'role', '=', '=', 'Role', ':', ':', 'ResourceArchive', '{', 'let', 'actual_items', '=', 'lexical', '.', 'checked_sub', '(', 'bytes', '.', 'len', '(', ')', 'as', 'u64', ')', '.', 'ok_or_else', '(', '|', '|', 'budget', '(', '"folder lexical item count"', ')', ')', '?', ';', 'crate', ':', ':', 'history', ':', ':', 'reference_folders', ':', ':', 'reserve_decode_nodes', '(', 'actual_items', ',', 'b', ')', '?', ';', '}', 'let', 'value', ':', 'T', '=', 'serde_json', ':', ':', 'from_slice', '(', 'bytes', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'let', 'mut', 'compare', '=', 'Compare', '{', 'bytes', ',', 'at', ':', '0', '}', ';', 'serde_json', ':', ':', 'to_writer', '(', '&', 'mut', 'compare', ',', '&', 'value', ')', '.', 'map_err', '(', 'io', ')', '?', ';', 'require', '(', 'compare', '.', 'at', '=', '=', 'bytes', '.', 'len', '(', ')', ',', '"noncanonical object suffix"', ')', '?', ';', 'Ok', '(', 'value', ')', '}']}
_EPH_DIAGNOSTIC_ATTRIBUTE_OFFSETS = {'Budget.with_escrow': [0], 'Budget.visit': [0, 35], 'Budget.take_allowance': [0, 88], 'Budget.resident': [0, 24], 'Budget.stage': [0, 34], 'Budget.note_decode': [22], 'decode': []}


def _eph_reviewed_resident_trace_module(tokens, groups, at, source_path):
    if source_path != _EPH_CODEC:
        return False
    expected = _EPH_NATIVE_RESIDENT_MODULE
    for offset in (0, len(expected) - 3):
        begin = at - offset
        if begin < 0 or _token_values(tokens[begin:begin+len(expected)]) != expected:
            continue
        if not any(opening < begin < closing
                   for opening, closing in groups.items() if opening < closing):
            return True
    return False


def _eph_reviewed_diagnostic_attribute(tokens, groups, at, source_path):
    if _eph_reviewed_resident_trace_module(tokens, groups, at, source_path):
        return True
    if source_path != _EPH_CODEC:
        return False
    for name, expected in _EPH_DIAGNOSTIC_METHOD_TOKENS.items():
        for offset in _EPH_DIAGNOSTIC_ATTRIBUTE_OFFSETS[name]:
            begin = at - offset
            if begin >= 0 and _token_values(tokens[begin:begin+len(expected)]) == expected:
                return True
    return False


def _eph_reviewed_object_inspection(tokens, groups, at, path):
    cfg = '#[cfg(any(test, feature = "packed-object-test-support"))]'
    signature = {
        _EPH_PARENT: 'pub use codec::inspect_packed_object_for_test;',
        _EPH_CODEC: '#[doc(hidden)] pub fn inspect_packed_object_for_test(bytes: &[u8]) -> Result<serde_json::Value>',
    }.get(path)
    if signature is None:
        return False
    decl = _eph_tokens(cfg + signature)
    for offset in (0, len(_eph_tokens(cfg))):
        begin = at - offset
        if begin >= 0 and _token_values(tokens[begin:begin+len(decl)]) == decl:
            return not any(left < begin < right for left, right in groups.items() if left < right)
    return False


def _eph_pack_fixture_attributes(tokens, path):
    if path == _EPH_PARENT:
        shapes = [
            _eph_tokens('#[cfg(not(target_arch="wasm32"))] pub(crate) use pack_store::collectible_path_digest;'),
            _eph_tokens('#[cfg(feature="packed-object-test-support")] pub use pack_store::stage_packed_records_for_test;'),
        ]
    elif path == _EPH_CODEC:
        # A loose test store is reachable only inside the exact reviewed fixture arms.
        shapes = [_eph_tokens('enum PackSource { Published(Arc<PackReader>), #[cfg(test)] Fixture, }')]
        shapes += [_EPH_METHOD_PROFILE[name]['body'] for name in
                   ('read_raw_with_context', 'read_control_plan', 'pack_source', 'object_length')]
    else:
        return set()
    sites = set()
    values = _token_values(tokens)
    for shape in shapes:
        for start, value in enumerate(values):
            if value == shape[0] and values[start:start+len(shape)] == shape:
                sites.update(start+i for i, token in enumerate(shape) if token == '#')
    return sites


@lru_cache(maxsize=8)
def _eph_source_profile(parent, schema, codec):
    """Pure complete-source-string cache; no file/path/check-result caching."""
    errors=[];variants=[];texts={_EPH_PARENT:parent,_EPH_SCHEMA:schema,_EPH_CODEC:codec}
    def need(ok,message):
        if not ok:errors.append('enum parameter header: '+message)
    try:
        records={path:_eph_direct_items(text,path) for path,text in texts.items()}
        for path,text in texts.items():
            actual = [_eph_declaration_shape(item, path) for item in records[path]
                      if not _eph_inert_string_constant(item)]
            need(actual == _EPH_DECLARATION_PROFILE[path],
                 'closed declaration/import/impl inventory drift: '+path)
            production=_explicit_production_source(text)
            tokens=_rust_tokens(production);groups=_rust_groups(tokens)
            modules=[]; guard_declarations=0; version_declarations=0; constructors={'Envelope':0,'ObjectRef':0}
            for at,t in enumerate(tokens):
                if t[0]!='identifier':continue
                value=t[1]
                following=tokens[at+1][1] if at+1<len(tokens) else ''
                if value in constructors:
                    if following=='{' and (at==0 or tokens[at-1][1] not in {'struct','impl'}):
                        constructors[value]+=1
                    need(_token_values(tokens[at+1:at+4])!=[':',':','<'],'unsupported protected turbofish construction')
                if value=='unsafe':need(False,'unsupported unsafe source edge')
                if value=='fn' and following=='require':
                    guard_declarations+=1
                    need(path==_EPH_PARENT,'shadowed require helper: '+path)
                if value in ('const','static') and following=='VERSION':
                    version_declarations+=1
                    need(path==_EPH_SCHEMA and value=='const','shadowed VERSION: '+path)
                if value=='mod':
                    words=_token_values(tokens[at:at+3])
                    need((path==_EPH_PARENT and len(words)==3 and words[1] in _EPH_MODULES and words[2]==';')
                         or (path==_EPH_SCHEMA and words==['mod','image_identity','{'])
                         or (path==_EPH_CODEC and words in (['mod','projection_commitment',';'], ['mod','binary',';']))
                         or _eph_reviewed_resident_trace_module(tokens, groups, at, path),
                         'unsupported production module edge: '+path)
                    modules.append(words[1] if len(words)>1 else '?')
                if value in ('macro','macro_rules'):
                    need(False,'unsupported production macro definition: '+path)
                # Macro full path/scope/uniqueness was validated against the
                # original stream by _eph_direct_items before any token erasure.
                if value=='type':
                    end=_rust_item_end(tokens,at,groups)
                    if end is not None:
                        need(not _EPH_PROTECTED.intersection(_token_values(tokens[at:end+1])),
                             'protected declaration alias: '+path)
            need(constructors==({'Envelope':3,'ObjectRef':3} if path==_EPH_CODEC else {'Envelope':0,'ObjectRef':0}),'protected constructor inventory: '+path)
            need(guard_declarations==(1 if path==_EPH_PARENT else 0),'require helper multiplicity')
            need(version_declarations==(1 if path==_EPH_SCHEMA else 0),'VERSION multiplicity')
            pack_fixture_attributes = _eph_pack_fixture_attributes(tokens, path)
            for ai in range(len(tokens)-2):
                if tokens[ai][1]!='#':continue
                bi=ai+2 if tokens[ai+1][1]=='!' else ai+1
                if tokens[bi][1]!='[':continue
                words=_token_values(tokens[bi+1:groups[bi]])
                need((bool(words) and words[0] in {'derive','serde'})
                     or _eph_reviewed_save_policy_cfg(tokens, groups, ai, path)
                     or _eph_reviewed_visit_phase_repr(tokens, groups, ai, path)
                     or _eph_reviewed_diagnostic_attribute(tokens, groups, ai, path)
                     or _eph_reviewed_object_inspection(tokens, groups, ai, path)
                     or ai in pack_fixture_attributes,
                     'unsupported production attribute: '+path)
                if words and words[0]=='derive':
                    allowed={'Clone','Copy','Debug','Default','Eq','PartialEq','Ord','PartialOrd','Serialize','Deserialize'}
                    need(all(t[0]!='identifier' or t[1] in allowed for t in tokens[bi+2:groups[bi]]),
                         'unreviewed derive macro: '+path)
            if path==_EPH_PARENT:
                need(len(modules)==len(_EPH_MODULES) and set(modules)==_EPH_MODULES,
                     'parent module closure drift')
            elif path==_EPH_CODEC:
                need(modules==['binary','projection_commitment','resident_trace'], 'codec module closure drift')
            for item in records[path]:
                words=_token_values(item['head'])
                if item['kind']=='mod':
                    diagnostic = (path==_EPH_CODEC and words==['mod','resident_trace',';']
                                  and _eph_tokens(item['attributes'])==_EPH_NATIVE_RESIDENT_MODULE[:-3])
                    need(not item['attributes'].strip() or diagnostic,'conditional/path module edge')
                if item['kind']=='use':
                    if '*' in words:
                        allowed=(path in {_EPH_SCHEMA,_EPH_CODEC} and words==['use','super',':',':','*',';']) or (path==_EPH_PARENT and words==['use','schema',':',':','*',';'])
                        need(allowed,'unreviewed glob import: '+path)
                    elif _EPH_PROTECTED.intersection(words):
                        need((path==_EPH_SCHEMA and words==_eph_tokens('use serde::{Deserialize,Serialize};')) or (path==_EPH_CODEC and words==_eph_tokens('use serde::{Serialize,de::DeserializeOwned};')) or (path==_EPH_SCHEMA and words==_eph_tokens('use db::{AssetId,AssetRevisionId,BlobId,ChangeSetId,ProjectId};')) or (path==_EPH_CODEC and words==_eph_tokens('use db::{BlobId,ProjectId};')),
                             'protected import/rebinding: '+path)
        schema_items=records[_EPH_SCHEMA]
        role=_eph_one(schema_items,'enum','Role')
        envelope=_eph_one(schema_items,'struct','Envelope')
        reference=_eph_one(schema_items,'struct','ObjectRef')
        need(_token_values(role['head'])==['enum','Role'],'Role header shape')
        need(_eph_attributes(role['attributes'],['serde','(','rename_all','=','"snake_case"',')']),
             'Role must use exact snake_case Serde with actual derives')
        rt=_rust_tokens(role['body'])
        need(len(rt)%2==0 and bool(rt) and all(rt[i][0]=='identifier' and rt[i+1][1]==',' for i in range(0,len(rt)-1,2)),
             'Role must be a closed direct unit-variant enum')
        if len(rt)%2==0 and rt:
            variants=[rt[i][1] for i in range(0,len(rt),2)]
        need(len(variants)==len(set(variants)) and variants.count('RawBody')==1,'Role/raw exception inventory')
        need(all(re.fullmatch(r'(?:[A-Z][a-z0-9]+)+',v) for v in variants),'unsupported Role naming rule')
        need(_token_values(envelope['head'])==['struct','Envelope','<','T','>'],'exact Envelope<T> declaration')
        for record,name in [(envelope,'Envelope'),(reference,'ObjectRef')]:
            need(_eph_attributes(record['attributes'],['serde','(','deny_unknown_fields',')']),name+' strict Serde attributes')
        for name,typ in [('role','Role'),('version','u32'),('project','ProjectId'),('payload','T')]:
            need(_mandatory_direct_field(envelope,name,typ),'mandatory direct Envelope field '+name)
        need(_eph_tokens(envelope['body'])==_eph_tokens('pub role:Role,pub version:u32,pub project:ProjectId,pub payload:T,'),
             'Envelope field inventory must be exact')
        for name,typ in [('role','Role'),('version','u32'),('project','ProjectId'),('digest','BlobId'),('length','u64')]:
            need(_mandatory_direct_field(reference,name,typ),'mandatory ObjectRef field '+name)
        version=_eph_one(schema_items,'const','VERSION')
        need(not version['attributes'].strip() and _token_values(version['head'])==_eph_tokens('const VERSION:u32=1;'),
             'actual direct VERSION1 constant')
        # Duplicate/hidden protected type declarations cannot supply this binding.
        for name in ['Envelope','Role','ObjectRef']:
            for path,text in texts.items():
                all_types=all_production_types(text)
                need((name in all_types and all_types[name] is not None) if path==_EPH_SCHEMA else name not in all_types,
                     'duplicate/hidden protected type '+name+': '+path)
        selected={'require':_eph_one(records[_EPH_PARENT],'fn','require'),
                  'ObjectRef.check':_eph_method(schema_items,'ObjectRef','check'),
                  'ObjectBatch.put':_eph_method(records[_EPH_CODEC],'ObjectBatch','put'),
                  'ObjectBatch.raw':_eph_method(records[_EPH_CODEC],'ObjectBatch','raw'),
                  'read_raw':_eph_one(records[_EPH_CODEC],'fn','read_raw'),
                  'read':_eph_one(records[_EPH_CODEC],'fn','read'),
                   'decode_envelope':_eph_one(records[_EPH_CODEC],'fn','decode_envelope'),
                   'decode':_eph_one(records[_EPH_CODEC],'fn','decode'),
                  'read_with_context':_eph_one(records[_EPH_CODEC],'fn','read_with_context'),
                  'derive_image':_eph_one(records[_EPH_PARENT],'fn','derive_image'),
                  'derive_change':_eph_one(records[_EPH_PARENT],'fn','derive_change'),
                  'derive_domain_allocation':_eph_one(records[_EPH_PARENT],'fn','derive_domain_allocation'),
                  'required_option':_eph_one(schema_items,'fn','required_option'),
                  'Budget.visit':_eph_method(records[_EPH_CODEC],'Budget','visit'),
                  'Budget.maintenance_slice':_eph_method(records[_EPH_CODEC],'Budget','maintenance_slice'),
                  'Budget.resident':_eph_method(records[_EPH_CODEC],'Budget','resident'),
                  'Budget.note_decode':_eph_method(records[_EPH_CODEC],'Budget','note_decode'),
                  'Budget.stage':_eph_method(records[_EPH_CODEC],'Budget','stage'),
                  'Budget.with_escrow':_eph_method(records[_EPH_CODEC],'Budget','with_escrow'),
                  'Budget.take_allowance':_eph_method(records[_EPH_CODEC],'Budget','take_allowance'),
                  'profile':_eph_one(records[_EPH_CODEC],'fn','profile'),
                  'encode':_eph_one(records[_EPH_CODEC],'fn','encode'),
                  'measure_payload_for_role':_eph_one(records[_EPH_CODEC],'fn','measure_payload_for_role'),
                  'encode_object':_eph_one(records[_EPH_CODEC],'fn','encode_object'),
                  'encode_profile':_eph_one(records[_EPH_CODEC],'fn','encode_profile')}
        for name in ('read_raw_with_context', 'read_loose_record', 'read_control_plan', 'pack_source',
                     'object_length', 'read_raw_with_pending', 'read_packed_resource'):
            selected[name] = _eph_one(records[_EPH_CODEC], 'fn', name)
        for name in ('bind_pack', 'pack_is_bound'):
            selected['Budget.' + name] = _eph_method(records[_EPH_CODEC], 'Budget', name)
        for name,item in selected.items():
            expected=_EPH_METHOD_PROFILE[name]
            attrs_ok = (_eph_tokens(item['attributes']) == expected['attributes']
                        if name in _EPH_DIAGNOSTIC_METHOD_TOKENS else not item['attributes'].strip())
            need(attrs_ok and _token_values(item['head'])==expected['head']
                 and _eph_tokens(item['body'])==expected['body'],
                 'reviewed parameter/construction/guard token shape drift: '+name)
    except (ValueError,KeyError,IndexError,TypeError) as e:
        errors.append('enum parameter source profile failed closed: '+str(e))
    return tuple(errors),tuple(variants)


def _eph_load(root):
    texts=[]
    for path in [_EPH_PARENT,_EPH_SCHEMA,_EPH_CODEC]:
        file=root/path
        file.resolve().relative_to(root.resolve())
        texts.append(file.read_text())
    return _eph_source_profile(*texts)


def enum_parameter_header_errors(root, row):
    errors=[]
    def need(ok,message):
        if not ok:errors.append('enum parameter header: '+message)
    b=row.get('enum_parameter_header')
    keys={'mode','role_source','role_type','role_variant','raw_variant','codec_source','guard_source','writer','reader','reference_validator','raw_reader','raw_writer'}
    if not isinstance(b,dict) or set(b)!=keys:
        return ['enum parameter header: invalid closed metadata shape']
    fixed={'mode':'reference-enum-parameter-v1','role_source':_EPH_SCHEMA,'role_type':'Role','raw_variant':'RawBody',
           'codec_source':_EPH_CODEC,'guard_source':_EPH_PARENT,'writer':'ObjectBatch.put','reader':'read',
           'reference_validator':'ObjectRef.check','raw_reader':'read_raw','raw_writer':'ObjectBatch.raw'}
    need(all(b.get(k)==v for k,v in fixed.items()),'source/selector metadata escape')
    allowed={'schema_id','schema_version','owner','type','identity_mode','identity_field','wire_role','version_field',
             'version_constant','constant_source','codec_sources','enum_parameter_header','status','decode_policy'}
    need(set(row)<=allowed,'unsupported row metadata / competing binding')
    need(row.get('owner')==_EPH_SCHEMA and row.get('type')=='Envelope','only reviewed new Envelope owner may opt in')
    need(row.get('identity_mode')=='fixed_role' and row.get('identity_field') is None,'no fabricated wire identity')
    need(row.get('version_field')=='version' and row.get('version_constant')=='VERSION'
         and row.get('constant_source')==_EPH_SCHEMA and type(row.get('schema_version')) is int and row['schema_version']==1,
         'exact version declaration binding')
    paths=row.get('codec_sources')
    need(isinstance(paths,list) and len(paths)==3 and all(isinstance(p,str) for p in paths) and set(paths)==_EPH_SOURCES,'exact reviewed three sources required')
    try:source_errors,variants=_eph_load(root)
    except (OSError,ValueError,KeyError,IndexError,TypeError) as e:
        return errors+['enum parameter source read failed closed: '+str(e)]
    errors.extend(source_errors)
    variant=b.get('role_variant')
    need(isinstance(variant,str) and variant in variants and variant!='RawBody','unknown/unregistered typed Role')
    if isinstance(variant,str):
        wire=re.sub(r'(?<!^)(?=[A-Z])','_',variant).lower()
        need(row.get('wire_role')==wire and row.get('schema_id')=='cell.project.reference.'+wire,
             'Role variant/wire/family mismatch')
    return errors


def enum_parameter_header_inventory_errors(root, rows, registry=None):
    if not rows and not (root/_EPH_SCHEMA).is_file():return []
    if not rows:return ['enum parameter header: new Envelope source needs typed-role inventory']
    errors=[]
    for row in rows:errors.extend(enum_parameter_header_errors(root,row))
    try:source_errors,variants=_eph_load(root)
    except (OSError,ValueError,KeyError,IndexError,TypeError) as e:
        return errors+['enum parameter inventory source failed: '+str(e)]
    errors.extend(source_errors)
    declared=[r.get('enum_parameter_header',{}).get('role_variant') for r in rows if isinstance(r.get('enum_parameter_header'),dict)]
    if not all(isinstance(v,str) for v in declared):
        return list(dict.fromkeys(errors+['enum parameter header: invalid role variant metadata']))
    wanted=set(variants)-{'RawBody'}
    if len(declared)!=len(set(declared)) or set(declared)!=wanted:
        errors.append('enum parameter header: every typed Role must have exactly one family; RawBody is bytes-only')
    if registry is not None:
        if any(x.get('owner')==_EPH_SCHEMA and x.get('type')=='Envelope' for x in registry.get('non_envelope_version_types',[])):
            errors.append('enum parameter header: Envelope cannot be hidden as a non-envelope DTO')
    return list(dict.fromkeys(errors))


_PIN_SHAPE_SOURCE = 'editor/blueprint/src/incremental_adapter/pin_shape.rs'
_PROPERTY_BIRTH_SOURCE = 'editor/blueprint/src/property_pin_birth.rs'
_PROPERTY_ADAPTER_SOURCE = 'editor/blueprint/src/project_adapter.rs'
_PROPERTY_OLD_TOPOLOGY_SOURCE = 'editor/blueprint/src/incremental_adapter/topology.rs'
_NODE_DELETE_SOURCE = 'editor/blueprint/src/incremental_adapter/node_delete.rs'
_NODE_DELETE_WORKING_SOURCE = 'editor/blueprint/src/incremental_adapter.rs'


def node_delete_binding_errors(sources):
    """Closed current nested DTO/decoder binding, not Rust/data-flow proof."""
    errors = []
    def need(ok, message):
        if not ok: errors.append('LocalNodeDelete binding: ' + message)
    def tokens(text):
        return _token_values(_rust_tokens(text))
    def find(items, kind, name):
        found = [item for item in items if item['kind'] == kind and item['name'] == name]
        need(len(found) == 1, 'unique ' + kind + ' ' + name)
        return found[0] if len(found) == 1 else dict(body='', attributes='')
    def contains(actual, expected):
        a, b = tokens(actual), tokens(expected)
        return any(a[i:i + len(b)] == b for i in range(len(a)))
    try:
        items = _direct_rust_items(sources[_NODE_DELETE_SOURCE])
        declarations = {
            'DeleteNodeImage': 'pub(crate) node: NodeData, pub(crate) presentation: Option<NodePresentation>,',
            'NodeRun': 'pub(crate) left: Option<NodeId>, pub(crate) right: Option<NodeId>, pub(crate) nodes: Vec<DeleteNodeImage>,',
            'HandlerRun': 'pub(crate) left: Option<HandlerId>, pub(crate) right: Option<HandlerId>, pub(crate) handlers: Vec<EventHandlerDeclaration>,',
            'CommentChange': 'pub(crate) id: PresentationId, pub(crate) before: CommentBox, pub(crate) after: CommentBox,',
            'GroupChange': 'pub(crate) id: PresentationId, pub(crate) before: CollapsedGroup, pub(crate) after: Option<CollapsedGroup>,',
            'EventEntryChange': 'pub(crate) id: EventId, pub(crate) before: EventDeclaration, pub(crate) after: EventDeclaration,',
            'DeletePatch': '''pub(crate) request: SemanticActionRequest,
                pub(crate) before_graph_nodes: usize, pub(crate) before_definition_pins: usize,
                pub(crate) before_handlers: usize, pub(crate) before_group_pin_entries: usize,
                pub(crate) node_runs: Vec<NodeRun>, pub(super) wires: WireRemoval,
                pub(crate) comments: Vec<CommentChange>, pub(crate) groups: Vec<GroupChange>,
                pub(super) group_pins: Vec<pin_shape::GroupPinChange>,
                pub(crate) events: Vec<EventEntryChange>, pub(crate) handler_runs: Vec<HandlerRun>,''',
            'LocalNodeDelete': '''schema_version: u32, pub(crate) asset: AssetId,
                pub(crate) graph: SemanticRef, pub(crate) node_delete: DeletePatch,''',
        }
        attributes = tokens('#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)]')
        for name, expected in declarations.items():
            record = find(items, 'struct', name)
            need(tokens(record['attributes']) == attributes, name + ' exact strict Serde attributes')
            need(tokens(record['body']) == tokens(expected), name + ' exact current fields')
        decode = find(items, 'fn', 'decode')
        need(tokens(decode['body']) == tokens('''
            if !raw.is_object() { return Err(invalid("LocalNodeDelete1 must be an object")); }
            let delta: LocalNodeDelete = serde_json::from_value(raw.clone()).map_err(|e| invalid(e.to_string()))?;
            if serde_json::to_value(&delta).map_err(|e| invalid(e.to_string()))? != *raw {
                return Err(invalid("LocalNodeDelete1 is not canonical typed object shape",));
            }
            delta.validate(asset)?; Ok(delta)
        '''), 'object-only current canonical typed decoder and original validation')
        validator = find(items, 'fn', 'validate_persisted')
        need(tokens(validator['body']) == tokens('decode(asset, raw).map(|_| ())'), 'persistent reader delegates exact current decoder')
        local_impls = [item for item in items if item['kind'] == 'impl'
                       and _token_values(item['head']) == tokens('impl LocalNodeDelete')]
        need(len(local_impls) == 1, 'unique LocalNodeDelete validation owner')
        methods = _direct_rust_items(local_impls[0]['body']) if len(local_impls) == 1 else []
        validate = find(methods, 'fn', 'validate')
        need(contains(validate['body'], 'if asset != self.asset || self.schema_version != 1 {'), 'current schema1/owner guard')
        producer_impls = [item for item in items if item['kind'] == 'impl'
                          and _token_values(item['head']) == tokens('impl Working')]
        need(len(producer_impls) == 1, 'unique Working producer owner')
        methods = _direct_rust_items(producer_impls[0]['body']) if len(producer_impls) == 1 else []
        plan = find(methods, 'fn', 'plan_node_delete')
        need(contains(plan['body'], 'let delta = LocalNodeDelete { schema_version: 1, asset: self.base.asset, graph: graph_semantic_ref(self.base.asset.into_raw(), target), node_delete: patch, };'), 'current schema1 producer')
        adapter = production_rust_source(sources[_PROPERTY_ADAPTER_SOURCE])
        descriptors = [adapter[a:b] for a, b, name in _rust_function_spans(adapter) if name == 'persistence_descriptor']
        need(len(descriptors) == 1 and contains(descriptors[0], 'delta_version: 1,'), 'current standalone descriptor1')
        need(contains(adapter, 'crate::program_adapter::incremental::node_delete::validate_persisted(asset, delta)?;'), 'owning Adapter current persisted validator')
        working = _direct_rust_items(sources[_NODE_DELETE_WORKING_SOURCE])
        record_methods = [method for item in working if item['kind'] == 'impl'
                          and _token_values(item['head']) == tokens('impl Working')
                          for method in _direct_rust_items(item['body'])]
        transition_record = find(record_methods, 'fn', 'transition_record')
        need(contains(transition_record['body'], '''if delta.get("node_delete").is_some() {
            let delta = node_delete::decode(self.base.asset, delta)?;
            return self.apply_node_delete(&delta, reverse);
        }'''), 'Working current decoder/transition dispatch')
        transition_methods = [method for item in working if item['kind'] == 'impl'
                              and _token_values(item['head']) == tokens('impl ProjectDomainWorkingState for Working')
                              for method in _direct_rust_items(item['body'])]
        transition = find(transition_methods, 'fn', 'transition')
        need(tokens(transition['body']) == tokens('''
            if self.indexed_definition()
                && matches!(delta.get("topology").and_then(serde_json::Value::as_str),
                            Some("pin_connect" | "pin_disconnect" | "nodes_delete"))
            { return Err(invalid("standalone topology wire variant is not current")); }
            if delta.get("topology").is_some() {
                topology::validate_persisted(self.base.asset, delta)?;
                let delta = serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
                return self.apply_topology(&delta, reverse);
            }
            Ok(Arc::new(self.transition_record(delta, reverse)?))
        '''), 'trait transition delegates current records and rejects old standalone topology')
    except (KeyError, ValueError, TypeError, IndexError) as error:
        errors.append('LocalNodeDelete binding: source scan failed closed: ' + str(error))
    return errors


def node_delete_binding_self_test(root=ROOT):
    paths = (_NODE_DELETE_SOURCE, _PROPERTY_ADAPTER_SOURCE, _NODE_DELETE_WORKING_SOURCE)
    sources = {path: (root/path).read_text() for path in paths}
    assert not node_delete_binding_errors(sources), node_delete_binding_errors(sources)
    cases = [
        ('optional schema', _NODE_DELETE_SOURCE, 'schema_version: u32,', 'schema_version: Option<u32>,'),
        ('strict DTO removed', _NODE_DELETE_SOURCE, '#[serde(deny_unknown_fields)]', ''),
        ('default anchor', _NODE_DELETE_SOURCE, 'pub(crate) left: Option<NodeId>,', '#[serde(default)] pub(crate) left: Option<NodeId>,'),
        ('whole graph payload', _NODE_DELETE_SOURCE, 'pub(crate) node_runs: Vec<NodeRun>,', 'pub(crate) node_runs: Vec<NodeRun>, graph_image: GraphData,'),
        ('canonical shape omitted', _NODE_DELETE_SOURCE, 'if serde_json::to_value(&delta).map_err(|e| invalid(e.to_string()))? != *raw {', 'if false {'),
        ('version guard drift', _NODE_DELETE_SOURCE, 'self.schema_version != 1', 'self.schema_version != 2'),
        ('producer version drift', _NODE_DELETE_SOURCE, 'schema_version: 1,', 'schema_version: 2,'),
        ('persistent validation omitted', _NODE_DELETE_SOURCE, 'decode(asset, raw).map(|_| ())', 'Ok(())'),
        ('descriptor downgrade', _PROPERTY_ADAPTER_SOURCE, 'delta_version: 1,', 'delta_version: 7,'),
        ('transition skips decoder', _NODE_DELETE_WORKING_SOURCE, 'node_delete::decode(self.base.asset, delta)?', 'pin_shape::decode(self.base.asset, delta, true)?'),
        ('record reducer ignores reverse', _NODE_DELETE_WORKING_SOURCE, 'return self.apply_node_delete(&delta, reverse);', 'return self.apply_node_delete(&delta, false);'),
        ('trait transition skips record reducer', _NODE_DELETE_WORKING_SOURCE, 'Ok(Arc::new(self.transition_record(delta, reverse)?))', 'Ok(Arc::new(self.clone()))'),
        ('old topology delete dispatch', _NODE_DELETE_WORKING_SOURCE, 'Some("pin_connect" | "pin_disconnect" | "nodes_delete")', 'Some("pin_connect" | "pin_disconnect")'),
    ]
    for label, path, before, after in cases:
        assert before in sources[path], 'actual source mutation missing: ' + label
        changed = dict(sources); changed[path] = changed[path].replace(before, after, 1)
        assert node_delete_binding_errors(changed), 'accepted LocalNodeDelete mutation: ' + label
    changed = dict(sources); changed[_NODE_DELETE_SOURCE] = '/* schema_version: 1, delta_version: 1, */\n' + changed[_NODE_DELETE_SOURCE]
    assert not node_delete_binding_errors(changed), 'comments must not change actual binding'


def pin_shape_binding_errors(sources):
    """Closed current PinShape custom DTO binding; not Rust/data-flow proof.

    The legacy version inventory still covers the actual outer and local Fields
    declarations. These extra checks scope the reviewed custom Deserialize paths
    instead of exempting a directory or treating Option as required by default.
    """
    errors = []
    def need(ok, message):
        if not ok: errors.append('PinShape binding: ' + message)
    def values(text):
        return _token_values(_rust_tokens(text))
    def item(items, kind, name):
        found = [i for i in items if i['kind'] == kind and i['name'] == name]
        need(len(found) == 1, 'missing/duplicate ' + kind + ' ' + name)
        return found[0] if len(found) == 1 else dict(body='', attributes='')
    def body(actual, expected, label):
        need(values(actual) == values(expected), label)
    def decoder(items, typ):
        found = [i for i in items if i['kind'] == 'impl'
                 and _token_values(i['head']) == values("impl<'de> Deserialize<'de> for " + typ)]
        need(len(found) == 1, 'missing/duplicate custom Deserialize for ' + typ)
        if len(found) != 1: return dict(body='')
        return item(_direct_rust_items(found[0]['body']), 'fn', 'deserialize')
    def fields(method, expected, label):
        record = all_production_types(method['body']).get('Fields')
        need(record is not None, label + ' unique local Fields')
        if record is not None:
            body(record['attributes'], '#[derive(Deserialize)] #[serde(deny_unknown_fields)]', label + ' strict Fields attributes')
            body(record['body'], expected, label + ' exact mandatory Fields')
    try:
        source = sources[_PIN_SHAPE_SOURCE]
        items = _direct_rust_items(source)
        image = item(items, 'struct', 'PinImage')
        body(image['attributes'], '#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)]', 'strict Pin image attributes')
        body(image['body'], '''#[serde(deserialize_with = "object")] pub(super) node: NodeData,
            #[serde(deserialize_with = "required_option")] pub(super) presentation: Option<NodePresentation>,''', 'mandatory target image fields')
        group = item(items, 'struct', 'GroupPinChange')
        body(group['attributes'], '#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)] #[serde(deny_unknown_fields)]', 'strict group row attributes')
        body(group['body'], '''pub(super) group: PresentationId,
            #[serde(deserialize_with = "required_option")] pub(super) before: Option<Vec<blueprint_definition::GroupPin>>,
            #[serde(deserialize_with = "required_option")] pub(super) after: Option<Vec<blueprint_definition::GroupPin>>,''', 'mandatory group row fields')
        outer = item(items, 'struct', 'PinShapeDelta')
        body(outer['attributes'], '#[derive(Clone, Debug, PartialEq, Serialize)] #[serde(deny_unknown_fields)]', 'outer strict attributes')
        body(outer['body'], 'schema_version: u32, asset: AssetId, graph: SemanticRef, pin_shape: Patch,',
             'exact outer fields')
        outer_decode = decoder(items, 'PinShapeDelta')
        fields(outer_decode, '''schema_version: u32, asset: AssetId,
            #[serde(deserialize_with = "strict_ref")] graph: SemanticRef,
            #[serde(deserialize_with = "object")] pin_shape: Patch,''', 'outer')
        outer_tokens = values(outer_decode['body'])
        for expected in ['let f: Fields = object(d)?;', 'if f.schema_version != 1 {']:
            expected_tokens = values(expected)
            need(any(outer_tokens[i:i + len(expected_tokens)] == expected_tokens for i in range(len(outer_tokens))),
                 'outer object/version binding: ' + expected)
        patch = item(items, 'struct', 'Patch')
        body(patch['attributes'], '#[derive(Clone, Debug, PartialEq, Serialize)]', 'patch has no Serde wire override')
        body(patch['body'], 'request: SemanticActionRequest, birth: Option<PropertyPinBirth>, before: PinImage, after: PinImage, before_pin_count: usize, before_group_pin_count: usize, removal: WireRemoval, group_pins: Vec<GroupPinChange>,',
             'exact patch fields')
        patch_decode = decoder(items, 'Patch')
        fields(patch_decode, '''#[serde(deserialize_with = "strict_request")] request: SemanticActionRequest,
            #[serde(deserialize_with = "required_birth")] birth: Option<PropertyPinBirth>,
            #[serde(deserialize_with = "object")] before: PinImage,
            #[serde(deserialize_with = "object")] after: PinImage,
            before_pin_count: usize, before_group_pin_count: usize,
            #[serde(deserialize_with = "object")] removal: WireRemoval,
            group_pins: Vec<GroupPinChange>,''', 'patch')
        fields(item(items, 'fn', 'strict_request'), '''request_id: cell_semantics::SemanticRequestId,
            #[serde(deserialize_with = "strict_ref")] target: SemanticRef,
            operation: cell_semantics::SemanticName,
            arguments: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
            expected_revision: u64, dry_run: bool,''', 'request')
        fields(item(items, 'fn', 'strict_ref'), '''kind: cell_semantics::SemanticName,
            #[serde(deserialize_with = "object")] identity: Identity,''', 'reference')
        body(item(items, 'fn', 'required_birth')['body'], '''
            struct Birth;
            impl<'de> Visitor<'de> for Birth {
                type Value = Option<PropertyPinBirth>;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("null or strict property Pin birth object")
                }
                fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> { Ok(None) }
                fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> { Ok(None) }
                fn visit_some<D: Deserializer<'de>>(self, decoder: D) -> Result<Self::Value, D::Error> {
                    PropertyPinBirth::deserialize(decoder).map(Some)
                }
            }
            decoder.deserialize_option(Birth)
            ''', 'required-nullable birth visitor')
        birth_items = _direct_rust_items(sources[_PROPERTY_BIRTH_SOURCE])
        birth = item(birth_items, 'struct', 'PropertyPinBirth')
        need('serde' not in values(birth['attributes']), 'birth has no Serde wire override')
        body(birth['body'], 'pub(crate) command_id: ProjectCommandId, pub(crate) source_cursor: ProjectEditCursor,',
             'exact birth producer fields')
        body(item(birth_items, 'fn', 'object')['body'], '''
            struct Object<T>(PhantomData<T>);
            impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
                type Value = T;
                fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("strict object") }
                fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
                    T::deserialize(MapAccessDeserializer::new(map))
                }
            }
            decoder.deserialize_map(Object(PhantomData))
            ''', 'object helper map-only boundary')
        birth_decode = decoder(birth_items, 'PropertyPinBirth')
        fields(birth_decode, '''command_id: ProjectCommandId,
            #[serde(deserialize_with = "cursor")] source_cursor: ProjectEditCursor,''', 'birth')
        cursors = [birth_decode['body'][a + 1:b - 1] for a, b, name in _rust_function_spans(birth_decode['body']) if name == 'cursor']
        need(len(cursors) == 1, 'unique local cursor function')
        cursor = dict(body=cursors[0] if len(cursors) == 1 else '')
        cursor_record = all_production_types(cursor['body']).get('Cursor')
        need(cursor_record is not None, 'unique local Cursor')
        body(cursor_record['attributes'] if cursor_record else '', '#[derive(Deserialize)] #[serde(deny_unknown_fields)]', 'strict Cursor attributes')
        body(cursor_record['body'] if cursor_record else '', 'session: ProjectEditSessionId, seq: u64,', 'exact cursor fields')
        for method, expected, label in [(birth_decode, 'let fields: Fields = object(decoder)?;', 'birth'),
                                        (cursor, 'let cursor: Cursor = object(decoder)?;', 'cursor'),
                                        (patch_decode, 'let f: Fields = object(d)?;', 'patch')]:
            actual_tokens, expected_tokens = values(method['body']), values(expected)
            need(any(actual_tokens[i:i + len(expected_tokens)] == expected_tokens for i in range(len(actual_tokens))),
                 label + ' object delegation')
        adapter = production_rust_source(sources[_PROPERTY_ADAPTER_SOURCE])
        descriptors = [adapter[a:b] for a, b, name in _rust_function_spans(adapter) if name == 'persistence_descriptor']
        descriptor_tokens = values(descriptors[0]) if len(descriptors) == 1 else []
        need(sum(descriptor_tokens[i:i + 4] == ['delta_version', ':', '1', ',']
                 for i in range(len(descriptor_tokens))) == 1,
             'current standalone descriptor1')
        old = all_production_types(sources[_PROPERTY_OLD_TOPOLOGY_SOURCE]).get('TopologyDelta')
        need(old is not None and not re.search(r'\bproperty\s*:', _syntax_words(old['body'])),
             'old Topology.property is not current')
    except (ValueError, KeyError, IndexError, TypeError) as error:
        errors.append('PinShape binding: source scan failed closed: ' + str(error))
    return errors


_V4_PROOF = 'project/src/reference_import_proof.rs'
_V4_LAYOUT = 'db/src/project_layout.rs'


def reference_v4_contract_errors(sources):
    """Reviewed reset 1.0 field/binding presence; no runtime/closure credit."""
    errors = []
    def need(ok, message):
        if not ok: errors.append('Reference1 contract: ' + message)
    def has(source, snippet):
        actual = _eph_tokens(production_rust_source(source)); expected = _eph_tokens(snippet)
        return any(actual[i:i+len(expected)] == expected for i in range(len(actual)))
    try:
        schema, proof, layout, codec = (sources[p] for p in (_EPH_SCHEMA, _V4_PROOF, _V4_LAYOUT, _EPH_CODEC))
        need(has(schema, 'const VERSION:u32=1;'), 'CAS and ObjectRef version1')
        need(has(layout, 'const PROJECT_FORMAT_VERSION:u32=1;'), 'Bootstrap/Manifest current version1')
        need(has(layout, 'format_version: PROJECT_FORMAT_VERSION,'), 'actual Manifest producer uses shared version')
        need(has(layout, 'self.format_version != PROJECT_FORMAT_VERSION'), 'actual Manifest reader uses shared version')
        records = all_production_types(schema)
        need(_mandatory_direct_field(records.get('ResourceContentProof'), 'blob_role', 'String'),
             'ResourceContentProof mandatory logical blob role')
        proof_record = records.get('ResourceContentProof')
        need(proof_record is not None and has(proof_record['body'],
             '#[serde(deserialize_with = "required_option")] pub revision: Option<AssetRevisionId>,'),
             'ResourceContentProof mandatory nullable revision')
        for typ in ('Image', 'AuthorOwner'):
            record = records.get(typ)
            prefix = _eph_tokens('pub pinned_content: Vec<db::BlobReference>, pub auxiliary: Vec<db::BlobReference>,')
            need(record is not None and _eph_tokens(record['body'])[:len(prefix)] == prefix
                 and _marker_attribute(record['attributes'], 'deny_unknown_fields'), typ + ' exact mandatory reference fields')
        need(has(schema, 'Import { manifest: ObjectRef, }'), 'Import allocation typed proof reference')
        need(has(schema, 'pub(crate) const CONTROL_BYTES:u64=1024*1024;'), 'ImportProof unchanged1MiB control cap')
        need(has(schema, '''match self {
            Self::RawBody => 512 * 1024 * 1024,
            Self::Settings => 256 * 1024,
            Self::Folders | Self::ResourceArchive => crate::PROJECT_FOLDERS_OBJECT_BYTES,
            Self::Delta | Self::Diff | Self::Catalog | Self::Request => DATA_BYTES,
            _ => CONTROL_BYTES,
        }'''), 'exact Role caps keep ImportProof at control limit')
        need(has(codec, '''if role == Role::ImportProof {
            let native = (bytes.len() as u64).checked_mul(32)
                .and_then(|n| n.checked_add(65536))
                .ok_or_else(|| budget("ImportProof decode native upper"))?;
            b.work(native)?; b.stage(native)?;
            b.resident(native).map_err(decode_error)?;
        }'''), 'ImportProof exact original native decode reservation')
        types = all_production_types(proof)
        for typ in ('ImportProof', 'SourceIdentity'):
            record = types.get(typ)
            need(record is not None and _strict_serde_declaration(record['attributes'], ['serde', '(', 'deny_unknown_fields', ')']), typ + ' strict DTO')
        need(has(proof, '#[serde(deserialize_with = "required_option")] pub package_project: Option<ProjectId>,'), 'mandatory nullable package_project')
        need(has(proof, '#[serde(deserialize_with = "required_option")] pub revision: Option<AssetRevisionId>,'), 'mandatory nullable source revision')
        need(has(proof, 'self.schema_version == 1'), 'independent payload schema1 validation')
        need(has(proof, 'schema_version: 1,'), 'independent payload schema1 producer')
    except (KeyError, ValueError, TypeError) as error:
        errors.append('Reference1 contract: source scan failed closed: ' + str(error))
    return errors


def reference_head_contract_errors(sources):
    """Bind the separate HEAD profile gate to creation, publication and collection."""
    errors = []

    def need(ok, message):
        if not ok:
            errors.append('Reference HEAD contract: ' + message)

    def has(source, snippet):
        expected = _eph_tokens(snippet)
        return any(source[i:i+len(expected)] == expected for i in range(len(source)))

    try:
        schema = _eph_direct_items(sources[REFERENCE_HEAD_SOURCE], REFERENCE_HEAD_SOURCE)
        head = _eph_one(schema, 'struct', 'Head')
        need(_eph_attributes(head['attributes'], ['serde', '(', 'deny_unknown_fields', ')']),
             'legacy reader exclusion needs the strict HEAD envelope')
        need(has(_eph_tokens(head['body']), '''
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub reader_protocol: Option<ReaderProtocol>,
        '''), 'legacy HEAD omits the reader marker')
        protocol = _eph_one(schema, 'enum', 'ReaderProtocol')
        need(_eph_attributes(protocol['attributes'], ['serde', '(', 'rename_all', '=', '"snake_case"', ')'])
             and _eph_tokens(protocol['body']) == _eph_tokens('PackedV1,'),
             'closed packed_v1 reader protocol')
        support = _eph_method(schema, 'Head', 'supports_object_collection')
        need(_eph_tokens(support['body']) == _eph_tokens('''
            self.version == HEAD_COLLECTION_VERSION
                && self.reader_protocol == Some(ReaderProtocol::PackedV1)
        '''), 'object collection needs both current HEAD fields')
        validate = _eph_method(schema, 'Head', 'validate')
        guard = _eph_tokens('''
            require(self.format == FORMAT && self.supports_object_collection(),
                "unsupported project HEAD format or reader protocol",)?;
        ''')
        need(_eph_tokens(validate['body'])[:len(guard)] == guard,
             'only the packed profile and format may pass the first gate')
        same = _eph_method(schema, 'Head', 'same_reader_protocol')
        need(_eph_tokens(same['body']) == _eph_tokens('''
            self.version == other.version && self.reader_protocol == other.reader_protocol
        '''), 'publication profile equality includes version and marker')
        creation = _eph_tokens(production_rust_source(sources[REFERENCE_HEAD_CREATION]))
        need(has(creation, '''let head = Head {
            format: FORMAT.into(), version: HEAD_COLLECTION_VERSION,
            reader_protocol: Some(ReaderProtocol::PackedV1),
        '''), 'new project producer must write the new profile')
        publication = _eph_tokens(production_rust_source(sources[REFERENCE_HEAD_PUBLICATION]))
        for snippet in ['old.same_reader_protocol(&final_head)', 'final_head.supports_object_collection()',
                        'candidate.same_reader_protocol(head)', 'source.same_reader_protocol(head)']:
            need(has(publication, snippet), 'missing preparation/restart profile guard ' + snippet)
        retention = _eph_tokens(production_rust_source(sources[REFERENCE_HEAD_RETENTION]))
        need(has(retention, '''let head = source(storage, expected_head).await?;
            require_collection_profile(&head)?; Ok(head.project)'''),
             'deletion recheck must bind the current exact HEAD and collection profile')
    except (KeyError, ValueError, TypeError) as error:
        errors.append('Reference HEAD contract: source scan failed closed: ' + str(error))
    return errors


def reference_head_contract_self_test():
    paths = (REFERENCE_HEAD_SOURCE, REFERENCE_HEAD_CREATION, REFERENCE_HEAD_PUBLICATION,
             REFERENCE_HEAD_RETENTION)
    sources = {path: (ROOT / path).read_text() for path in paths}
    assert not reference_head_contract_errors(sources)
    for path, before, after in [
        (REFERENCE_HEAD_SOURCE, 'self.format == FORMAT && self.supports_object_collection()', 'self.format == FORMAT'),
        (REFERENCE_HEAD_SOURCE, '&& self.reader_protocol == Some(ReaderProtocol::PackedV1)', ''),
        (REFERENCE_HEAD_CREATION, 'version: HEAD_COLLECTION_VERSION,', 'version: VERSION,'),
        (REFERENCE_HEAD_PUBLICATION, 'old.same_reader_protocol(&final_head)', 'true'),
        (REFERENCE_HEAD_PUBLICATION, 'source.same_reader_protocol(head)', 'true'),
        (REFERENCE_HEAD_RETENTION, 'require_collection_profile(&head)?;\n    Ok(head.project)', 'Ok(head.project)'),
    ]:
        assert before in sources[path], before
        changed = dict(sources)
        changed[path] = changed[path].replace(before, after, 1)
        assert reference_head_contract_errors(changed), 'accepted HEAD gate mutation: ' + before


def reference_v4_contract_self_test(root=ROOT):
    sources = {p: (root/p).read_text() for p in (_EPH_SCHEMA, _V4_PROOF, _V4_LAYOUT, _EPH_CODEC)}
    assert not reference_v4_contract_errors(sources)
    cases = [
        (_EPH_SCHEMA, 'const VERSION: u32 = 1;', 'const VERSION: u32 = 3;'),
        (_EPH_SCHEMA, 'const VERSION: u32 = 1;', 'const VERSION: u32 = 5;'),
        (_V4_LAYOUT, 'PROJECT_FORMAT_VERSION: u32 = 1;', 'PROJECT_FORMAT_VERSION: u32 = 3;'),
        (_EPH_SCHEMA, 'pub auxiliary: Vec<db::BlobReference>,', '#[serde(default)] pub auxiliary: Vec<db::BlobReference>,'),
        (_EPH_SCHEMA, 'pub pinned_content: Vec<db::BlobReference>,', ''),
        (_EPH_SCHEMA, 'manifest: ObjectRef,', 'manifest: Option<ObjectRef>,'),
        (_EPH_SCHEMA, 'pub blob_role: String,', ''),
        (_EPH_SCHEMA, 'pub blob_role: String,', 'pub blob_role: Option<String>,'),
        (_EPH_SCHEMA, 'pub blob_role: String,', '#[serde(default)] pub blob_role: String,'),
        (_EPH_SCHEMA, 'pub owner: AssetId,\n    #[serde(deserialize_with = "required_option")]\n    pub revision: Option<AssetRevisionId>,\n    pub content: ObjectRef,',
         'pub owner: AssetId, pub revision: Option<AssetRevisionId>, pub content: ObjectRef,'),
        (_EPH_SCHEMA, 'CONTROL_BYTES: u64 = 1024 * 1024;', 'CONTROL_BYTES: u64 = 2 * 1024 * 1024;'),
        (_EPH_CODEC, 'if role == Role::ImportProof {', 'if role == Role::RawBody {'),
        (_EPH_CODEC, 'b.resident(native).map_err(decode_error)?;', 'b.resident(0).map_err(decode_error)?;'),
        (_EPH_CODEC, '.checked_mul(32)', '.checked_mul(16)'),
        (_EPH_CODEC, '.checked_add(65536)', '.checked_add(0)'),
        (_EPH_CODEC, 'b.work(native)?;', 'b.work(0)?;'),
        (_EPH_CODEC, 'b.stage(native)?;', 'b.stage(0)?;'),
        (_EPH_CODEC, 'b.resident(native).map_err(decode_error)?;', ''),
        (_EPH_CODEC, 'b.resident(native).map_err(decode_error)?;', 'b.resident(native).map_err(decode_error).unwrap_or(());'),
        (_EPH_CODEC, 'b.stage(native)?;\n        b.resident(native).map_err(decode_error)?;',
         'b.resident(native).map_err(decode_error)?;\n        b.stage(native)?;'),
        (_V4_PROOF, '#[serde(deny_unknown_fields)]', ''),
        (_V4_PROOF, '#[serde(deny_unknown_fields)]', '#[serde(deny_unknown_fields, default)]'),
        (_V4_PROOF, '#[serde(deserialize_with = "required_option")]\n    pub package_project', 'pub package_project'),
        (_V4_PROOF, '#[serde(deserialize_with = "required_option")]\n    pub revision', 'pub revision'),
        (_V4_PROOF, 'self.schema_version == 1', 'self.schema_version == 2'),
    ]
    for path, before, after in cases:
        assert before in sources[path], 'actual Reference1 mutation missing: ' + before
        changed = dict(sources); changed[path] = changed[path].replace(before, after, 1)
        assert reference_v4_contract_errors(changed), 'accepted Reference1 mutation: ' + before
    registry = json.loads((root/'docs/architecture/format-baseline-registry.json').read_text())
    bootstrap = next(r for r in registry['formats'] if r['schema_id'] == 'cell-packed-project')
    for change in ({'schema_version': 3}, {'schema_version': 5}, {'supported_versions': [3,4]},
                   {'constant_source': _EPH_SCHEMA}):
        assert not registry_version_policy(dict(bootstrap, **change)), 'accepted Reference1 registry mutation'
    print(f'Reference1 actual-source checks passed: {len(cases)} old/unknown version, nullable/ref, cap and native-admission negatives; no runtime proof.')
    print('Reference1 registry-policy checks passed: 4 old/future/dual-version/constant-source negatives.')


def check(root=ROOT, registry_path=REGISTRY):
    registry = json.loads(registry_path.read_text())
    errors = []
    def require(condition, message):
        if not condition: errors.append(message)
    @lru_cache(maxsize=None)
    def headers(path):
        try:
            return current_structs(path)
        except ValueError as error:
            errors.append(f'Rust header scan failed: {path.relative_to(root)}: {error}')
            return {}
    @lru_cache(maxsize=None)
    def all_types(path):
        try:
            return all_production_types(path.read_text())
        except ValueError as error:
            errors.append(f'Rust nested type scan failed: {path.relative_to(root)}: {error}')
            return {}
    require(registry.get('schema_id') == 'cell.format_registry' and registry.get('schema_version') == 1, 'registry identity/version drift')
    formats = registry['formats']
    require(sum(row['schema_id'] == REFERENCE_HEAD_FAMILY for row in formats) == 1,
            'missing or duplicate Reference HEAD profile registration')
    try:
        errors.extend(reference_head_contract_errors({p: (root/p).read_text() for p in (
            REFERENCE_HEAD_SOURCE, REFERENCE_HEAD_CREATION, REFERENCE_HEAD_PUBLICATION,
            REFERENCE_HEAD_RETENTION)}))
    except OSError as error:
        errors.append('Reference HEAD contract: source read failed closed: ' + str(error))
    try:
        errors.extend(reference_v4_contract_errors({p: (root/p).read_text() for p in (_EPH_SCHEMA, _V4_PROOF, _V4_LAYOUT, _EPH_CODEC)}))
    except OSError as error:
        errors.append('Reference1 contract: source read failed closed: ' + str(error))
    try:
        errors.extend(pin_shape_binding_errors({path: (root / path).read_text() for path in (
            _PIN_SHAPE_SOURCE, _PROPERTY_BIRTH_SOURCE, _PROPERTY_ADAPTER_SOURCE, _PROPERTY_OLD_TOPOLOGY_SOURCE)}))
    except OSError as error:
        errors.append('PinShape binding: source read failed closed: ' + str(error))
    try:
        errors.extend(node_delete_binding_errors({path: (root/path).read_text() for path in (
            _NODE_DELETE_SOURCE, _PROPERTY_ADAPTER_SOURCE, _NODE_DELETE_WORKING_SOURCE)}))
    except OSError as error:
        errors.append('LocalNodeDelete binding: source read failed closed: ' + str(error))
    ids = [row['schema_id'] for row in formats]
    require(len(ids) == len(set(ids)), 'duplicate format family ID')
    covered = set()
    explicit_approved_rows = []
    enum_rows = [row for row in formats if row.get('enum_parameter_header') is not None]
    errors.extend(enum_parameter_header_inventory_errors(root, enum_rows, registry))
    for row in formats:
        key = row['schema_id']
        path = root / row['owner']
        require(path.is_file(), f'{key}: missing owner {row["owner"]}')
        if not path.is_file(): continue
        source = path.read_text()
        version = row['schema_version']
        require(registry_version_policy(row), f'{key}: invalid strict registry version/capability policy')
        typ = row.get('type')
        if row.get('enum_parameter_header') is not None:
            binding_errors = enum_parameter_header_errors(root, row)
            errors.extend(f'{key}: {message}' for message in binding_errors)
            if binding_errors: continue
            covered.add((row['owner'], typ))
        elif row.get('explicit_header_binding') is not None:
            try:
                binding_errors = explicit_header_binding_errors(root,row)
            except (ValueError,KeyError,IndexError,TypeError) as error:
                binding_errors = ['explicit production binding scan failed: '+str(error)]
            for message in binding_errors:require(False,f'{key}: {message}')
            if binding_errors: continue
            explicit_approved_rows.append(row)
            binding=row.get('explicit_header_binding')
            if not binding_errors and isinstance(binding,dict):
                covered.add((row['owner'],typ))
                covered.add((binding['header_source'],binding['type']))
        elif row.get('nested_header') is not None:
            for message in nested_header_errors(source, row):
                require(False, f'{key}: {message}')
            nested = row.get('nested_header')
            if isinstance(nested, dict):
                if all_types(path).get(typ) is not None:
                    covered.add((row['owner'], typ))
                if all_types(path).get(nested.get('type')) is not None:
                    covered.add((row['owner'], nested['type']))
        elif typ:
            body = headers(path).get(typ)
            require(body is not None, f'{key}: missing version-bearing type {typ}')
            if body is not None:
                covered.add((row['owner'], typ))
                require(explicit_wire_field(body, row['version_field'], 'u32'), f'{key}: version wire field must be explicit u32 without a Serde default')
                identity = row.get('identity_field')
                if identity: require(explicit_wire_field(body, identity, 'String'), f'{key}: identity wire field must be explicit String without a Serde default')
        if row.get('identity_field'):
            identity_source = (root / row.get('identity_source', row['owner'])).read_text()
            # Named Python wire producers prove the exact identity with AST below;
            # Python single/double quote spelling is not a Rust string-literal check.
            if not (path.suffix == '.py' and row.get('producer_variable') is not None):
                require('"'+key+'"' in identity_source, f'{key}: actual identity spelling absent from owner/codec')
        else:
            require(row.get('identity_mode') == 'fixed_role', f'{key}: no wire identity must have an explicit fixed role')
        const = row.get('version_constant')
        literal_source = row.get('version_source')
        require(literal_source is None or (const is None and path.suffix == '.rs'
                and literal_source in row.get('codec_sources', [])),
                f'{key}: literal version source must be a reviewed Rust codec')
        if const:
            const_source = (root / row.get('constant_source', row['owner'])).read_text()
            constant_type = row.get('version_constant_type', 'u32')
            require(constant_type == 'u32' or (constant_type == 'u16' and typ is None
                    and row.get('identity_mode') == 'fixed_role'
                    and row.get('wire_encoding') == 'binary_little_endian'),
                    f'{key}: unsupported version constant type/role')
            require(constant_version_matches(const_source, const, version, constant_type),
                    f'{key}: actual version constant {const} drift')
        else:
            require(row.get('version_literal') == version, f'{key}: missing version source')
            if path.suffix == '.py':
                if row.get('producer_variable') is not None:
                    require(typ is None and row.get('identity_mode') == 'wire_field'
                            and row.get('identity_field') is not None,
                            f'{key}: named Python producer requires explicit wire identity')
                    require(python_named_wire_producers_match(source, row),
                            f'{key}: actual named Python identity/version producer missing')
                else:
                    require(typ is None and row.get('identity_mode') == 'fixed_role',
                            f'{key}: Python literal check only supports an explicit fixed-role file')
                    require(python_producer_version_matches(source, row.get('producer_function'),
                                                           row['version_field'], version),
                            f'{key}: actual Python producer integer version literal missing')
            else:
                if literal_source in row.get('codec_sources', []):
                    literal_path = root / literal_source
                    source = literal_path.read_text() if literal_path.is_file() else ''
                literal_guard = re.search(r'\b'+row['version_field']+r'\"?\s*(?::|!=|==)\s*'+re.escape(str(version))+r'\b', source)
                require(literal_guard is not None, f'{key}: actual literal version assignment/guard missing')
        for related in row.get('related_types', []):
            body = headers(root / related['owner']).get(related['type'])
            require(body is not None, f'{key}: missing related codec header {related}')
            if body is not None:
                require(explicit_wire_field(body, row['version_field'], 'u32'), f'{key}: related codec version must be explicit u32: {related}')
                if row.get('identity_field'):
                    identity_type = related.get('identity_type', 'String')
                    require(identity_type in ('String', '&str'), f'{key}: unsupported related identity type: {related}')
                    require(explicit_wire_field(body, row['identity_field'], identity_type), f'{key}: related codec identity must be explicit {identity_type}: {related}')
                covered.add((related['owner'], related['type']))
        for codec in row.get('codec_sources', []): require((root/codec).is_file(), f'{key}: missing codec {codec}')
    explicit_inventory=explicit_source_inventory(root,explicit_approved_rows)
    errors.extend(explicit_inventory['errors'])
    exclusion_rows = registry.get('non_envelope_version_types', [])
    exclusions={(v['owner'],v['type']):v['reason'] for v in exclusion_rows}
    require(len(exclusions) == len(exclusion_rows), 'duplicate non-envelope review')
    for item in exclusion_rows:
        if 'version_fields' in item:
            record = all_types(root / item['owner']).get(item['type'])
            fields = item['version_fields']
            require(isinstance(fields, list) and bool(fields) and len(fields) == len(set(fields))
                    and all(isinstance(field, str) and re.fullmatch(r'[A-Za-z_]\w*', field) for field in fields),
                    f'invalid explicit nested DTO version fields: {item["owner"]}::{item["type"]}')
            require(record is not None and all(explicit_wire_field(record['body'], field, 'u32') for field in fields),
                    f'stale explicit nested DTO version fields: {item["owner"]}::{item["type"]}')
    nested_dto_exclusions=set()
    for item in exclusion_rows:
        if 'nested_header_fields' not in item:
            continue
        owner=item['owner'];typ=item['type'];fields=item['nested_header_fields']
        record=all_types(root/owner).get(typ)
        shape=(owner in explicit_inventory['sources'] and isinstance(fields,list) and bool(fields)
               and all(isinstance(f,dict) and set(f)=={'field','type','header_source'}
                       and isinstance(f['field'],str) and re.fullmatch(r'[A-Za-z_]\w*',f['field'])
                       and f['type']=='PayloadHeaderV1' and f['header_source']==EXPLICIT_PAYLOAD_PARENT for f in fields))
        require(shape, f'invalid explicit nested Header DTO review: {owner}::{typ}')
        valid=shape and len({f['field'] for f in fields})==len(fields) and all(
            _mandatory_direct_field(record,f['field'],f['type']) for f in fields)
        require(valid, f'stale explicit nested Header DTO review: {owner}::{typ}')
        if valid:nested_dto_exclusions.add((owner,typ))
    for (owner,typ),reason in exclusions.items():
        require(bool(reason.strip()), f'unexplained non-envelope version type: {owner}::{typ}')
        explicit = any(item['owner'] == owner and item['type'] == typ and 'version_fields' in item for item in exclusion_rows)
        require((owner,typ) in nested_dto_exclusions or typ in headers(root/owner) or (explicit and all_types(root/owner).get(typ) is not None),
                f'stale non-envelope review: {owner}::{typ}')
        require((owner,typ) not in covered, f'envelope cannot also be excluded as internal DTO: {owner}::{typ}')
        require((owner,typ) not in explicit_inventory['codec_types'], f'codec impl cannot be excluded as non-envelope DTO: {owner}::{typ}')
    audit={(v['owner'],v['format']) for v in registry.get('codec_entrypoint_audit', [])}
    for owner in (_PIN_SHAPE_SOURCE, _PROPERTY_BIRTH_SOURCE):
        require((owner, 'cell.blueprint_program') in audit,
                f'missing PinShape custom Deserialize/object entrypoint review: {owner}')
    registered_families = set(ids)
    for item in registry.get('codec_entrypoint_audit', []):
        require(item.get('format') in registered_families,
                f'unknown codec-entrypoint format reference: {item.get("format")}')
    for item in registry.get('serialization_boundary_audit', []):
        references = item.get('families', [])
        valid_references = (isinstance(references, list)
                            and all(isinstance(value, str) for value in references)
                            and len(references) == len(set(references)))
        require(valid_references, 'invalid serialization-boundary family references')
        if valid_references:
            for family in references:
                require(family in registered_families,
                        f'unknown serialization-boundary format reference: {family}')
    for row in formats: require((row['owner'],row['schema_id']) in audit, f'missing serialization-boundary review: {row["schema_id"]}')
    # Arena experiments remain excluded except explicit registered format owners
    # and codec helpers. Their new current envelopes receive the same checks;
    # unrelated experiment/report serializers do not become production formats.
    registered_codecs = {path for row in formats for path in [row['owner'], *row.get('codec_sources', [])]}
    def production_codec(rel, path):
        parts = Path(rel).parts
        return (path.is_file() and 'tests' not in parts and 'tests' not in path.name
                and 'examples' not in parts and not rel.startswith('examples/')
                and not rel.startswith('vendor/')
                and (not rel.startswith('arena/') or rel in registered_codecs))
    # Cover every production version-bearing Rust header, including read-only projections of
    # an existing format and separately reviewed internal DTOs. No marker field controls coverage.
    result = subprocess.run(['git','ls-files','-z','--cached','--others','--exclude-standard','--','*.rs'], cwd=root, capture_output=True, check=True)
    for raw in result.stdout.split(b'\0'):
        if not raw: continue
        rel = raw.decode(); path = root/rel
        if not production_codec(rel, path): continue
        errors.extend(initial_baseline_source_errors(path.read_text(), rel))
        for typ in headers(path):
            require((rel,typ) in covered or (rel,typ) in exclusions,
                    f'unregistered versioned header/possible envelope: {rel}::{typ}')
        nested_header_types = {row['nested_header']['type'] for row in formats
                               if row['owner'] == rel and isinstance(row.get('nested_header'), dict)
                               and isinstance(row['nested_header'].get('type'), str)}
        nested_header_types |= {row['explicit_header_binding']['type'] for row in formats
                                if rel in [row['owner'],*row.get('codec_sources',[])] and isinstance(row.get('explicit_header_binding'),dict)
                                and isinstance(row['explicit_header_binding'].get('type'),str)}
        # Only explicit nested-header owners receive this additional inventory;
        # existing direct envelopes and other Rust enums retain their old scope.
        if nested_header_types:
            for typ, record in all_types(path).items():
                if record is None:
                    continue
                nested_candidate = record['kind'] == 'struct' and any(
                    re.search(r'\bheader\s*:[^,;]*\b' + re.escape(header) + r'\b', record['body'])
                    for header in nested_header_types)
                internal_version = re.search(r'\b(?:[A-Za-z_]\w*_version|version)\s*:\s*u32\b', record['body'])
                if nested_candidate or internal_version:
                    require((rel,typ) in covered or (rel,typ) in exclusions,
                            f'unregistered nested header/enum version DTO: {rel}::{typ}')
    for rel in explicit_inventory['available_sources']:
        for typ,record in all_types(root/rel).items():
            if shared_header_candidate(record,{'PayloadHeaderV1'}):
                require((rel,typ) in covered or (rel,typ) in exclusions,
                        f'unregistered shared header type candidate: {rel}::{typ}')
    declared_explicit_sources={rel for row in explicit_approved_rows
                               for rel in [row['owner'],*row.get('codec_sources',[])]}
    explicit_sources=explicit_inventory['sources']
    legacy_sources={rel for row in formats if row not in explicit_approved_rows
                    for rel in [row['owner'],*row.get('codec_sources',[])]}
    # Audit-only owners are old policy too; equal observed counts do not grant opt-in.
    legacy_sources |= {row['owner'] for row in registry.get('serialization_boundary_audit',[])
                       if (row['owner'],row['function'],row['serde_call']) not in EXPLICIT_PAYLOAD_FREE_CALLS}
    require(not declared_explicit_sources.intersection(legacy_sources),
            'explicit scanner closure cannot override any legacy owner/codec source')
    reviewed={(v['owner'],v['function'],v['serde_call']):v['count'] for v in registry.get('serialization_boundary_audit',[])}
    require(len(reviewed) == len(registry.get('serialization_boundary_audit',[])), 'duplicate serialization-boundary review')
    observed={}
    for raw in result.stdout.split(b'\0'):
        if not raw: continue
        rel=raw.decode();path=root/rel
        if not production_codec(rel, path): continue
        try:
            calls = (token_serialization_calls if rel in explicit_sources and rel not in legacy_sources else serialization_calls)(path.read_text())
        except (ValueError,OSError) as error:
            errors.append(f'Rust cfg/item scan failed: {rel}: {error}')
            continue
        for (fn, call), count in calls.items():
            observed[(rel, fn, call)] = count
    for key,count in observed.items(): require(reviewed.get(key)==count, f'unreviewed JSON serialization boundary/change: {key} ({count} calls)')
    for key in reviewed: require(key in observed, f'stale JSON serialization boundary review: {key}')
    # This is a reviewed call-site allowlist, not Rust data-flow proof. A new/changed Serde call
    # requires envelope/nested/third-party review; codec behavior is independently tested.
    # The public automation inventory must include this exact checked JSON, not a copied table.
    automation = (root/'app/cell_editor/src/format_registry.rs').read_text()
    require('include_str!' in automation and 'docs/architecture/format-baseline-registry.json' in automation, 'automation registry is not the shared source')
    schema = (root/'app/cell_editor/src/automation/schema.rs').read_text()
    require('crate::format_registry::current_inventory()' in schema, 'automation capabilities omit the shared registry')
    return errors, len(formats), len(covered)

def pin_shape_binding_self_test(root=ROOT):
    """Mutate actual current sources, never fabricate parallel format DTOs."""
    sources = {path: (root / path).read_text() for path in (
        _PIN_SHAPE_SOURCE, _PROPERTY_BIRTH_SOURCE, _PROPERTY_ADAPTER_SOURCE, _PROPERTY_OLD_TOPOLOGY_SOURCE)}
    assert not pin_shape_binding_errors(sources)
    cases = [
        ('outer field omission', _PIN_SHAPE_SOURCE, '    schema_version: u32,', ''),
        ('old schema reader', _PIN_SHAPE_SOURCE, 'f.schema_version != 1', 'f.schema_version != 2'),
        ('custom outer decoder missing', _PIN_SHAPE_SOURCE,
         "Deserialize<'de> for PinShapeDelta", "Deserialize<'de> for OtherDelta"),
        ('unknown fields allowed', _PIN_SHAPE_SOURCE, '#[serde(deny_unknown_fields)]', ''),
        ('outer wire override', _PIN_SHAPE_SOURCE, 'pub(crate) struct PinShapeDelta',
         '#[serde(rename_all = "camelCase")]\npub(crate) struct PinShapeDelta'),
        ('container default', _PIN_SHAPE_SOURCE, '#[serde(deny_unknown_fields)]', '#[serde(deny_unknown_fields, default)]'),
        ('missing birth accepted', _PIN_SHAPE_SOURCE,
         '#[serde(deserialize_with = "required_birth")]', '#[serde(default, deserialize_with = "required_birth")]'),
        ('birth skipped in serialization', _PIN_SHAPE_SOURCE,
         '    birth: Option<PropertyPinBirth>,', '    #[serde(skip_serializing_if = "Option::is_none")]\n    birth: Option<PropertyPinBirth>,'),
        ('optional birth bypass', _PIN_SHAPE_SOURCE,
         '#[serde(deserialize_with = "required_birth")]', ''),
        ('birth object decoder bypass', _PIN_SHAPE_SOURCE,
         'PropertyPinBirth::deserialize(decoder).map(Some)', 'Ok(None)'),
        ('missing Pin count', _PIN_SHAPE_SOURCE, '    before_pin_count: usize,', ''),
        ('missing group count', _PIN_SHAPE_SOURCE, '    before_group_pin_count: usize,', ''),
        ('missing wire closure', _PIN_SHAPE_SOURCE, '    removal: WireRemoval,', ''),
        ('missing group closure', _PIN_SHAPE_SOURCE, '    group_pins: Vec<GroupPinChange>,', ''),
        ('optional request revision', _PIN_SHAPE_SOURCE, 'expected_revision: u64,', 'expected_revision: Option<u64>,'),
        ('sequence object helper', _PROPERTY_BIRTH_SOURCE, 'decoder.deserialize_map(Object(PhantomData))',
         'decoder.deserialize_any(Object(PhantomData))'),
        ('birth cursor default', _PROPERTY_BIRTH_SOURCE,
         '#[serde(deserialize_with = "cursor")]', '#[serde(default, deserialize_with = "cursor")]'),
        ('birth producer field drift', _PROPERTY_BIRTH_SOURCE,
         'pub(crate) command_id: ProjectCommandId,', 'pub(crate) original_command_id: ProjectCommandId,'),
        ('cursor identity omitted', _PROPERTY_BIRTH_SOURCE, 'session: ProjectEditSessionId,', ''),
        ('descriptor downgrade', _PROPERTY_ADAPTER_SOURCE, 'delta_version: 1,', 'delta_version: 7,'),
        ('comment cannot supply descriptor', _PROPERTY_ADAPTER_SOURCE, 'delta_version: 1,', 'delta_version: 7, // delta_version: 1,'),
        ('old property reader restored', _PROPERTY_OLD_TOPOLOGY_SOURCE, '    topology: String,',
         '    topology: String,\n    property: Option<SemanticActionRequest>,'),
    ]
    for label, path, before, after in cases:
        assert before in sources[path], 'actual source mutation missing: ' + label
        changed = dict(sources)
        changed[path] = changed[path].replace(before, after, 1)
        assert pin_shape_binding_errors(changed), 'accepted PinShape mutation: ' + label
    spaced = {path: '// harmless syntax trivia\n' + source for path, source in sources.items()}
    assert not pin_shape_binding_errors(spaced)
    print(f'PinShape actual-source checks passed: {len(cases)} strict field/birth/object/descriptor/old-reader negatives; current and comment-trivia positives. No Rust/data-flow proof.')


def initial_baseline_source_self_test():
    current = 'pub const CURRENT_VERSION: u32 = 1; struct Head { schema_version: u32 }'
    assert not initial_baseline_source_errors(current, 'current.rs')
    names = sorted(INITIAL_BASELINE_FORBIDDEN_IDENTIFIERS | {
        'ProjectFormatMigrationProof', 'execute_desktop_format_migration',
        'preflight_with_migration_admission',
    })
    for name in names:
        assert initial_baseline_source_errors(f'fn {name}() {{}}', 'compat.rs'), name
    for source in [
        '// ProjectFormatMigrationProof\n' + current,
        'const EXAMPLE: &str = "required_capabilities ProjectFormatMigrationProof";',
        '#[cfg(test)] mod tests { fn format_migration_fixture() {} }\n' + current,
        '#[cfg(test)] fn format_migration_fixture() {}\n' + current,
        'fn migrate_cache_index() {}',
    ]:
        assert not initial_baseline_source_errors(source, 'current.rs'), source
    for source in [
        'fn r#format_migration() {}',
        '#[cfg(any(test, feature="compat"))] fn format_migration() {}',
        'const EXAMPLE: &str = "unterminated',
    ]:
        assert initial_baseline_source_errors(source, 'compat.rs'), source
    project_field = 'struct ProjectHead { required_capabilities: Vec<String> }'
    assert initial_baseline_source_errors(project_field, 'project/src/publication.rs')
    assert not initial_baseline_source_errors(
        'struct RuntimeContract { required_capabilities: Vec<String> }', 'release/src/manifest.rs')
    print(f'Initial baseline compatibility checks passed: {len(names)} removed-entrypoint mutations, '
          '5 current/comment/test-only positives, 3 raw/cfg/malformed refusals and '
          'project/runtime capability-field separation; no data-flow proof.')


def negative_checks():
    current=json.loads(REGISTRY.read_text())
    cases=[('missing schema identity',lambda d:d.pop('schema_id')),
           ('wrong family',lambda d:d.update(schema_id='cell.scene')),
           ('unknown version',lambda d:d['formats'][0].update(schema_version=2)),
           ('non-current author version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.blueprint_program').update(schema_version=next(v['schema_version'] for v in d['formats'] if v['schema_id']=='cell.blueprint_program') + 1)),
           ('Prefab version mismatch',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.prefab').update(schema_version=next(v['schema_version'] for v in d['formats'] if v['schema_id']=='cell.prefab') + 1)),
           ('unknown reference bootstrap version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell-packed-project').update(schema_version=2)),
           ('old reference3 forbidden',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell-packed-project').update(schema_version=3)),
           ('future reference5 forbidden',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell-packed-project').update(schema_version=5)),
           ('reference constant source drift',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell-packed-project').update(constant_source='project/src/reference_format/schema.rs')),
           ('ImportProof role missing',lambda d:d.update(formats=[v for v in d['formats'] if v['schema_id']!='cell.project.reference.import_proof'])),
           ('removed format negotiation',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.project_head').update(capability_sets={'1':None,'2':['cell.future']})),
           ('retired compatibility family',lambda d:d['formats'][0].update(status='retired')),
           ('removed migration identity',lambda d:d['formats'][0].update(schema_id='cell.project.format_migration_result')),
           ('silent reference creation default',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell-packed-project').update(default_write_version=2)),
           ('foreign schema dual-version opt-in',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.prefab').update(supported_versions=[1,2])),
           ('semantic Diff zero version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.semantic_diff').update(schema_version=0)),
           ('semantic Diff future version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.semantic_diff').update(schema_version=3)),
           ('semantic Diff dual-version opt-in',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.semantic_diff').update(supported_versions=[1,2])),
           ('semantic Diff owner drift',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.semantic_diff').update(owner='semantics/src/lib.rs')),
           ('semantic Diff constant drift',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.semantic_diff').update(version_constant='SEMANTIC_SCHEMA_VERSION')),
           ('semantic Diff constant source drift',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.semantic_diff').update(constant_source='semantics/src/action.rs')),
           ('semantic Diff identity source drift',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.semantic_diff').update(identity_source='semantics/src/action.rs')),
           ('runtime UI zero version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.ui_runtime').update(schema_version=0)),
           ('runtime UI future version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.ui_runtime').update(schema_version=3)),
           ('wrong version field',lambda d:d['formats'][0].update(version_field='bogus_version')),
           ('fake constant',lambda d:d['formats'][0].update(version_constant='NOT_ACTUAL')),
           ('registered Arena header',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.render_job_snapshot').update(type='MissingSnapshotEnvelope')),
           ('registered Arena serialization',lambda d:d.update(serialization_boundary_audit=[v for v in d['serialization_boundary_audit'] if v['owner']!='arena/raytrace/src/snapshot.rs'])),
           ('unregistered versioned header',lambda d:d.update(formats=[v for v in d['formats'] if v['schema_id']!='cell.blueprint_breakpoints'])),
           ('unreviewed internal versioned DTO',lambda d:d.update(non_envelope_version_types=[v for v in d['non_envelope_version_types'] if not (v['owner']==P3_CODEC_OWNER and v['type']=='ObjectRef')])),
           ('unreviewed PinShape DTO',lambda d:d.update(non_envelope_version_types=[v for v in d['non_envelope_version_types'] if not (v['owner']==_PIN_SHAPE_SOURCE and v['type']=='PinShapeDelta')])),
           ('unreviewed actual PinShape local Fields',lambda d:d.update(non_envelope_version_types=[v for v in d['non_envelope_version_types'] if not (v['owner']==_PIN_SHAPE_SOURCE and v['type']=='Fields')])),
           ('missing property custom Deserialize review',lambda d:d.update(codec_entrypoint_audit=[v for v in d['codec_entrypoint_audit'] if v['owner']!=_PIN_SHAPE_SOURCE])),
           ('missing birth object helper review',lambda d:d.update(codec_entrypoint_audit=[v for v in d['codec_entrypoint_audit'] if v['owner']!=_PROPERTY_BIRTH_SOURCE])),
           ('duplicate serialization review',lambda d:d['serialization_boundary_audit'].append(dict(d['serialization_boundary_audit'][0]))),
           ('missing nested family',lambda d:d.update(formats=[v for v in d['formats'] if v['schema_id']!='cell.project.history.entry'])),
           ('missing actual nested type',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.project.history.entry').update(type=None)),
           ('wrong nested wire role',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.project.history.entry').update(wire_role='effect')),
           ('nested WAL version drift',lambda d:next(v for v in d['formats'] if v['schema_id']==P3_WAL_FAMILY).update(schema_version=2)),
           ('nested WAL fake constant',lambda d:next(v for v in d['formats'] if v['schema_id']==P3_WAL_FAMILY).update(version_constant='OBJECT_SCHEMA_VERSION')),
           ('missing nested serializer audit',lambda d:d.update(serialization_boundary_audit=[v for v in d['serialization_boundary_audit'] if not (v['owner']==P3_CODEC_OWNER and v['function']=='encode')])),
           ('unreviewed nested BodyRef DTO',lambda d:d.update(non_envelope_version_types=[v for v in d['non_envelope_version_types'] if not (v['owner']==P3_CODEC_OWNER and v['type']=='BodyRef')])),
           ('shared header cannot be excluded',lambda d:d['non_envelope_version_types'].append(dict(owner=P3_CODEC_OWNER,type='ObjectHeader',reason='invalid duplicate exclusion'))),
           ('dangling codec family reference',lambda d:d['codec_entrypoint_audit'][0].update(format='cell.unregistered_codec_family')),
           ('dangling serialization family reference',lambda d:d['serialization_boundary_audit'][0].update(families=['cell.unregistered_boundary_family']))]
    for label,mutate in cases:
        changed=json.loads(json.dumps(current));mutate(changed)
        with tempfile.TemporaryDirectory() as directory:
            path=Path(directory)/'registry.json';path.write_text(json.dumps(changed))
            errors,_,_=check(registry_path=path)
            if not errors: raise AssertionError(f'registry negative check accepted {label}')
    print(f'Registry negative checks passed: {len(cases)} missing identity, foreign family, unknown version, header/DTO coverage and serialization audit cases.')

def source_filter_self_test():
    """Positive production evidence and negative exclusion/over-skip cases."""
    cases = [
        ('middle external test module',
         'fn first() { serde_json::to_vec(&x); }\n#[cfg(test)]\n#[path = "test.rs"]\nmod tests;\nfn last() { serde_json::from_slice(x); }\n',
         {('first', 'serde_json::to_vec'): 1, ('last', 'serde_json::from_slice'): 1}),
        ('inline compound test module',
         '#[cfg(all(test, not(target_arch = "wasm32")))] mod tests { fn hidden() { serde_json::from_value(x); } }\nfn live() { serde_json::to_value(x); }\n',
         {('live', 'serde_json::to_value'): 1}),
        ('adjacent attributes',
         '#[allow(dead_code)] #[cfg(test)] pub(crate) fn hidden() { serde_json::from_str(x); }\nfn live() { ron::to_string(x); }\n',
         {('live', 'ron::to_string'): 1}),
        ('static initializer and literal delimiters',
         '#[cfg(test)] static DATA: &str = { let x = r##"{; #[cfg(test)] }"##; x };\nfn live() { serde_json::to_writer(x); }\n',
         {('live', 'serde_json::to_writer'): 1}),
        ('comments chars raw strings and lifetimes',
         '#[cfg(test)] fn hidden<\'a>(x: &\'a str) { let c = \'}\'; let s = "}"; let raw = br#"{;}"#; /* outer /* inner } */ */ serde_json::to_vec(x); }\nfn live() { serde_json::from_value(x); }\n',
         {('live', 'serde_json::from_value'): 1}),
        ('typed fields and parameters cannot eat production',
         'struct Data { #[cfg(test)] extra: fn(&str), value: u32 }\nfn live(#[cfg(test)] extra: &str, value: &str) { serde_json::from_str(value); }\nfn after() { serde_json::to_vec(x); }\n',
         {('live', 'serde_json::from_str'): 1, ('after', 'serde_json::to_vec'): 1}),
        ('const generic header is not the function body',
         '#[cfg(test)] fn hidden<const N: usize = { if 3 > 1 { 3 } else { 1 } }>(x: &[u8; N]) -> [u8; { 1 + 1 }] { serde_json::to_value(x); [0; 2] }\nfn live() { serde_json::to_vec_pretty(x); }\n',
         {('live', 'serde_json::to_vec_pretty'): 1}),
        ('inner cfg is confined to its module',
         'mod hidden { #![allow(dead_code)] #![cfg(test)] fn fixture() { serde_json::to_vec(x); } }\nfn live() { serde_json::from_slice(x); }\n',
         {('live', 'serde_json::from_slice'): 1}),
        ('inner file cfg excludes only that file',
         '#![cfg(test)] fn fixture() { serde_json::to_vec(x); }\n',
         {}),
        ('unknown non-test possibilities remain visible',
         '#[cfg(any(test, feature = "optional"))] fn optional() { serde_json::to_value(x); }\n#[cfg(not(test))] fn normal() { serde_json::from_value(x); }\n#[cfg_attr(test, cfg(test))] fn uncertain() { serde_json::to_vec(x); }\n',
         {('optional', 'serde_json::to_value'): 1, ('normal', 'serde_json::from_value'): 1, ('uncertain', 'serde_json::to_vec'): 1}),
        ('any of test-only branches is test-only',
         '#[cfg(any(all(test, unix), all(test, windows)))] fn hidden() { serde_json::to_value(x); }\nfn live() { serde_json::from_value(x); }\n',
         {('live', 'serde_json::from_value'): 1}),
        ('cfg text in comments or strings is not an attribute',
         '/* #[cfg(test)] */ const LABEL: &str = r#"#[cfg(test)]"#;\nfn live() { let quote = \'}\'; serde_json::from_str(x); }\n',
         {('live', 'serde_json::from_str'): 1}),
        ('misplaced inner attribute does not hide surrounding production',
         'fn live() { let previous = 1; #![cfg(test)] serde_json::from_value(x); }\nfn after() { serde_json::to_vec(x); }\n',
         {('live', 'serde_json::from_value'): 1, ('after', 'serde_json::to_vec'): 1}),
        ('unsupported cfg expression cannot erase production',
         '#[cfg(custom(test))] fn live() { serde_json::to_value(x); }\n',
         {('live', 'serde_json::to_value'): 1}),
        ('nested impl and local fn return to actual containing body',
         'fn outer() { serde_json::to_vec(x); struct Sink; impl Sink { fn write(&self) { serde_json::to_string(x); } fn flush(&self) {} } serde_json::to_writer(x); fn local() { serde_json::from_slice(x); } serde_json::to_value(x); }\nfn next() { serde_json::from_str(x); }\n',
         {('outer', 'serde_json::to_vec'): 1, ('write', 'serde_json::to_string'): 1,
          ('outer', 'serde_json::to_writer'): 1, ('local', 'serde_json::from_slice'): 1,
          ('outer', 'serde_json::to_value'): 1, ('next', 'serde_json::from_str'): 1}),
        ('fn pointer and bodyless trait cannot capture module initializer',
         'type Callback = fn(&str); trait T { fn declared(&self, cb: fn()); }\nconst VALUE: u8 = { serde_json::to_value(x); 0 };\nfn live(cb: fn()) { serde_json::from_str(x); }\n',
         {('<module>', 'serde_json::to_value'): 1, ('live', 'serde_json::from_str'): 1}),
        ('const generic and return array groups cannot become function body',
         'fn live<const N: usize = { if 3 > 1 { 3 } else { 1 } }>(x: &[u8; N]) -> [u8; { 1 + 1 }] where [u8; { 1 + 1 }]: Sized { serde_json::to_vec(x); [0; 2] }\nconst AFTER: u8 = { serde_json::from_value(x); 0 };\nfn valid<T>() { serde_json::to_string(x); }\n',
         {('live', 'serde_json::to_vec'): 1, ('<module>', 'serde_json::from_value'): 1,
          ('valid', 'serde_json::to_string'): 1}),
        ('fn names in literal or comment do not alter body owner',
         'fn outer() { let label = "fn shadow() {}"; /* fn ignored() {} */ serde_json::to_string(x); }\n',
         {('outer', 'serde_json::to_string'): 1}),
        ('local extern and higher ranked fn pointers have no body scope',
         'fn outer() { let cb: for<\'a> fn(&\'a str) -> usize = work; extern "C" { fn external(cb: fn()); } serde_json::to_vec(x); }\n',
         {('outer', 'serde_json::to_vec'): 1}),
    ]
    for label, source, expected in cases:
        filtered = production_rust_source(source)
        if len(filtered) != len(source) or filtered.count('\n') != source.count('\n'):
            raise AssertionError(f'Rust source offsets changed: {label}')
        observed = serialization_calls(source)
        if observed != expected:
            raise AssertionError(f'Rust cfg/item filter failed {label}: {observed!r} != {expected!r}')
    malformed = ['#[cfg(test)] fn broken() {', '/* unclosed',
                 'const S: &str = r#"unclosed',
                 'fn broken<T(x: T) { serde_json::to_vec(x); }']
    for source in malformed:
        try:
            production_rust_source(source)
            serialization_calls(source)
        except ValueError:
            pass
        else:
            raise AssertionError('malformed Rust source was silently accepted')
    print(f'Rust cfg/item scanner checks passed: {len(cases)} production/exclusion/offset cases and {len(malformed)} malformed-source refusals.')


def header_inventory_self_test():
    cases = [
        ('named envelope', 'struct Envelope { schema_id: String, schema_version: u32, payload: Value }', {'Envelope'}),
        ('fixed-role envelope', 'struct Header { schema_version: u32, state: State }', {'Header'}),
        ('transport version', 'struct Reply { protocol: u32, value: Value }', {'Reply'}),
        ('missing version stays visible', 'struct Broken { schema_id: String, payload: Value }', {'Broken'}),
        ('internal versioned DTO stays visible', 'struct DomainOperation { version: u32, args: Value }', {'DomainOperation'}),
        ('runtime generations are not file versions', 'struct Lease { generation: u64, pause_generation: u64 }', set()),
        ('test-only header excluded', '#[cfg(test)] struct Fixture { schema_version: u32 }\nstruct Live { format_version: u32 }', {'Live'}),
        ('post-test header retained', '#[cfg(test)] mod tests;\nstruct Live { schema_version: u32 }', {'Live'}),
    ]
    for label, source, expected in cases:
        if set(versioned_structs(source)) != expected:
            raise AssertionError(f'versioned header inventory failed: {label}')
    fields = [
        ('schema_id: String, schema_version: u32', 'schema_id', 'String', True),
        ('schema_id: String, schema_version: u32', 'schema_version', 'u32', True),
        ('schema_version: u32', 'schema_id', 'String', False),
        ('schema_id: String', 'schema_version', 'u32', False),
        ('#[serde(default)] schema_id: String', 'schema_id', 'String', False),
        ('#[serde(default = "old_version")] schema_version: u32', 'schema_version', 'u32', False),
        ("schema_id: &'a str", 'schema_id', '&str', True),
        ('pub(crate) schema_version: u32', 'schema_version', 'u32', True),
    ]
    for body, name, wire_type, expected in fields:
        if explicit_wire_field(body, name, wire_type) != expected:
            raise AssertionError(f'explicit schema field check failed: {body}')
    print(f'Header inventory checks passed: {len(cases)} envelope/DTO/production cases and {len(fields)} explicit-field cases.')

def nested_header_self_test():
    source = r'''#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryRecord { pub header: ObjectHeader, pub payload: Vec<u8> }
#[serde(deny_unknown_fields)]
pub struct ObjectHeader { pub role: ObjectRole, pub schema_version: u32, pub project: ProjectId }
#[serde(rename_all = "snake_case")]
pub enum ObjectRole { Entry, WalFrame, }
impl ObjectRole {
    pub const fn schema_version(self) -> u32 {
        match self { Self::WalFrame => WAL_SCHEMA_VERSION, _ => OBJECT_SCHEMA_VERSION, }
    }
}
macro_rules! object {
    ($type:ident, $role:ident) => {
        impl HistoryObject for $type {
            const ROLE: ObjectRole = ObjectRole::$role;
            fn validate_shape(&self) { self.header.validate(Self::ROLE); }
        }
    };
}
object!(EntryRecord, Entry, this, limits, { Ok(()) });
'''
    row = dict(schema_id='cell.project.history.entry', schema_version=1, owner=P3_CODEC_OWNER,
               type='EntryRecord', version_field='header.schema_version', identity_field=None,
               identity_mode='fixed_role', wire_role='entry', version_constant='OBJECT_SCHEMA_VERSION',
               nested_header=dict(field='header', type='ObjectHeader', version_field='schema_version',
                                  role_field='role', role_type='ObjectRole', role_variant='Entry', binding_macro='object'))
    assert not nested_header_errors(source, row)
    cases = [
        ('missing top type', source.replace('struct EntryRecord', 'struct MissingEntry')),
        ('missing nested header field', source.replace('pub header: ObjectHeader,', '')),
        ('wrong nested header type', source.replace('pub header: ObjectHeader,', 'pub header: OtherHeader,')),
        ('optional nested header', source.replace('pub header: ObjectHeader,', 'pub header: Option<ObjectHeader>,')),
        ('missing nested header type', source.replace('struct ObjectHeader', 'struct MissingHeader')),
        ('top field default', source.replace('pub header:', '#[serde(default)] pub header:')),
        ('top container default', source.replace('pub struct EntryRecord', '#[serde(default)] pub struct EntryRecord')),
        ('top field skip', source.replace('pub header:', '#[serde(skip)] pub header:')),
        ('top field flatten', source.replace('pub header:', '#[serde(flatten)] pub header:')),
        ('top field rename', source.replace('pub header:', '#[serde(rename="other")] pub header:')),
        ('nested missing version', source.replace('pub schema_version: u32,', '')),
        ('nested wrong version type', source.replace('pub schema_version: u32,', 'pub schema_version: u64,')),
        ('nested default version', source.replace('pub schema_version:', '#[serde(default)] pub schema_version:')),
        ('nested renamed version', source.replace('pub schema_version:', '#[serde(rename="schema")] pub schema_version:')),
        ('nested skipped version', source.replace('pub schema_version:', '#[serde(skip_deserializing)] pub schema_version:')),
        ('nested missing role', source.replace('pub role: ObjectRole,', '')),
        ('nested wrong role type', source.replace('pub role: ObjectRole,', 'pub role: String,')),
        ('nested default role', source.replace('pub role:', '#[serde(default)] pub role:')),
        ('nested flattened role', source.replace('pub role:', '#[serde(flatten)] pub role:')),
        ('nested renamed role', source.replace('pub role:', '#[serde(rename="kind")] pub role:')),
        ('role enum mapping drift', source.replace('rename_all = "snake_case"', 'rename_all = "camelCase"')),
        ('comment cannot replace role mapping attribute', source.replace('#[serde(rename_all = "snake_case")]', '// #[serde(rename_all = "snake_case")]')),
        ('comment cannot override actual role mapping', source.replace('#[serde(rename_all = "snake_case")]', '#[serde(rename_all = "UPPERCASE")]\n// #[serde(rename_all = "snake_case")]')),
        ('role variant rename', source.replace('enum ObjectRole { Entry,', 'enum ObjectRole { #[serde(rename="other")] Entry,')),
        ('comment cannot declare variant', source.replace('enum ObjectRole { Entry,', 'enum ObjectRole { /* Entry, */')),
        ('wrong role binding', source.replace('object!(EntryRecord, Entry,', 'object!(EntryRecord, WalFrame,')),
        ('comment cannot bind role', source.replace('object!(EntryRecord, Entry, this, limits, { Ok(()) });', '// object!(EntryRecord, Entry, this, limits, { Ok(()) });')),
        ('literal cannot bind role', source.replace('object!(EntryRecord, Entry, this, limits, { Ok(()) });', 'const FAKE: &str = "object!(EntryRecord, Entry, this, limits, { Ok(()) });";')),
        ('role trait binding missing', source.replace('const ROLE: ObjectRole = ObjectRole::$role;', 'const OTHER: ObjectRole = ObjectRole::$role;')),
        ('role validation missing', source.replace('self.header.validate(Self::ROLE)', 'self.header.validate(Other::ROLE)')),
        ('role version dispatch drift', source.replace('WalFrame => WAL_SCHEMA_VERSION', 'WalFrame => OBJECT_SCHEMA_VERSION')),
    ]
    for label, candidate in cases:
        if not nested_header_errors(candidate, row):
            raise AssertionError(f'nested-header source mutation accepted: {label}')
    for mutate in [lambda d:d.update(type=None), lambda d:d.update(identity_field='schema_id'),
                   lambda d:d.update(version_field='schema_version'), lambda d:d.update(wire_role='other'),
                   lambda d:d['nested_header'].update(role_variant='Missing')]:
        candidate = json.loads(json.dumps(row)); mutate(candidate)
        assert nested_header_errors(source, candidate)
    all_types = all_production_types(source + '\n#[cfg(test)] struct Fixture { header: ObjectHeader }')
    assert all_types['EntryRecord']['kind'] == 'struct' and all_types['ObjectRole']['kind'] == 'enum'
    assert 'Fixture' not in all_types
    # The original direct-header discovery remains independent and unchanged.
    assert 'ObjectHeader' in versioned_structs(source) and 'EntryRecord' not in versioned_structs(source)
    print(f'Nested header checks passed: {len(cases)} source mutations, 5 registry shape cases and production/direct-inventory assertions.')


def python_producer_self_test():
    cases = [
        ('single quotes', "def publish_install():\n    manifest = {'schema_version': 1}\n", True),
        ('double quotes', 'def publish_install():\n    return {"schema_version": 1}\n', True),
        ('actual expansion', "def publish_install():\n    manifest = {**build, 'schema_version': 1, 'managed_by': MANAGER}\n", True),
        ('wrong integer', "def publish_install():\n    return {'schema_version': 2}\n", False),
        ('boolean', "def publish_install():\n    return {'schema_version': True}\n", False),
        ('float', "def publish_install():\n    return {'schema_version': 1.0}\n", False),
        ('exponent', "def publish_install():\n    return {'schema_version': 1e0}\n", False),
        ('string', "def publish_install():\n    return {'schema_version': '1'}\n", False),
        ('name', "def publish_install():\n    return {'schema_version': VERSION}\n", False),
        ('comment only', "def publish_install():\n    # {'schema_version': 1}\n    pass\n", False),
        ('string only', 'def publish_install():\n    return "schema_version: 1"\n', False),
        ('other function', "def other():\n    return {'schema_version': 1}\ndef publish_install():\n    pass\n", False),
        ('nested function', "def publish_install():\n    def other():\n        return {'schema_version': 1}\n", False),
        ('nested class', "def publish_install():\n    class Other:\n        manifest = {'schema_version': 1}\n", False),
        ('duplicate literal', "def publish_install():\n    return {'schema_version': 2, 'schema_version': 1}\n", False),
        ('different field', "def publish_install():\n    return {'version': 1}\n", False),
        ('duplicate producer', "def publish_install():\n    return {'schema_version': 1}\ndef publish_install():\n    pass\n", False),
        ('malformed', 'def publish_install(:', False),
    ]
    for label, source, expected in cases:
        if python_producer_version_matches(source, 'publish_install', 'schema_version', 1) != expected:
            raise AssertionError(f'Python fixed-role producer literal check failed: {label}')
    print(f'Python fixed-role producer checks passed: {len(cases)} literal/scope/malformed cases; no data-flow claim.')

    good = "SCHEMA = 'cell.qa.test'\ndef producer():\n    other = dict(schema_version=9)\n    result = dict(schema_id=SCHEMA, schema_version=1)\n"
    named_cases = [
        ('exact named producer', good, True),
        ('wrong identity', good.replace("'cell.qa.test'", "'cell.qa.other'"), False),
        ('boolean version', good.replace('schema_version=1', 'schema_version=True'), False),
        ('wrong version', good.replace('schema_version=1', 'schema_version=2'), False),
        ('named version', good.replace('schema_version=1', 'schema_version=VERSION'), False),
        ('dict alias', good.replace('result = dict(', 'result = factory('), False),
        ('dict spread', good.replace('schema_version=1)', 'schema_version=1, **extra)'), False),
        ('duplicate assignment', good + '    result = dict(schema_id=SCHEMA, schema_version=1)\n', False),
        ('duplicate constant', good + "SCHEMA = 'cell.qa.test'\n", False),
        ('nested only', good.replace('    result =', '    def nested():\n        result ='), False),
        ('wrong producer', good.replace('def producer', 'def other'), False),
        ('duplicate producer', good + 'def producer():\n    pass\n', False),
        ('missing variable', good.replace('    result =', '    absent ='), False),
    ]
    for label, source, expected in named_cases:
        actual = python_named_wire_producer_matches(source, 'producer', 'result', 'schema_id',
                                                    'cell.qa.test', 'schema_version', 1)
        if actual != expected:
            raise AssertionError(f'Python named wire producer check failed: {label}')
    print(f'Python named wire producer checks passed: {len(named_cases)} exact AST/scope cases; no data-flow claim.')

    row = dict(producer_function='producer', producer_variable='result', identity_field='schema_id',
               schema_id='cell.qa.test', version_field='schema_version', schema_version=1,
               additional_python_producers=[dict(function='alternate', variable='result')])
    multi = good + "def alternate():\n    result = dict(schema_id=SCHEMA, schema_version=1)\n"
    assert python_named_wire_producers_match(multi, row)
    for bad in [dict(function='missing', variable='result'),
                dict(function='producer', variable='result'),
                dict(function='alternate', variable='result', ignored=True)]:
        candidate = dict(row, additional_python_producers=[bad])
        assert not python_named_wire_producers_match(multi, candidate)
    assert not python_named_wire_producers_match(multi.replace('schema_version=1)', 'schema_version=2)'), row)
    assert not python_named_wire_producers_match(multi, dict(row, additional_python_producers='alternate'))
    print('Python multiple named producer checks passed: 6 exact-family/duplicate/shape cases.')




def explicit_header_binding_self_test(root=ROOT, registry_path=REGISTRY):
    """Portable source-only suite; caller controls TMPDIR as for old self-tests."""
    import importlib.util
    import types
    import unittest
    path = root / 'scripts/check_format_explicit_bindings_tests.py'
    spec = importlib.util.spec_from_file_location('_cell_explicit_format_tests', path)
    tests = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(tests)
    with tempfile.TemporaryDirectory(prefix='cell-explicit-format-') as scratch:
        suite = tests.configured_suite(types.SimpleNamespace(**globals()),
                                       json.loads(registry_path.read_text()),
                                       root=root, temp_root=Path(scratch))
        result = unittest.TextTestRunner(verbosity=2).run(suite)
        if not result.wasSuccessful():
            raise AssertionError('explicit header source inventory tests failed')


def enum_parameter_profile_self_test(root=ROOT, registry_path=REGISTRY):
    """Run fixed-profile source tests against current actual repository sources."""
    import importlib.util
    import types
    # Exactly one reviewed budget helper joined the existing import. Keep the
    # literal declaration profile closed; reject removal, alias and extra names.
    sources = [(root / p).read_text() for p in (_EPH_PARENT, _EPH_SCHEMA, _EPH_CODEC)]
    reviewed = 'use history_ledger::{HistoryLedger, reserve_reuse_tree_insert};'
    assert reviewed in sources[0]
    assert not _eph_source_profile(*sources)[0]
    for changed in (
        'use history_ledger::HistoryLedger;',
        'use history_ledger::{HistoryLedger, reserve_reuse_tree_insert, extra};',
        'use history_ledger::{HistoryLedger, reserve_reuse_tree_insert as require};',
        'use foreign::{HistoryLedger, reserve_reuse_tree_insert};',
    ):
        assert _eph_source_profile(sources[0].replace(reviewed, changed, 1), *sources[1:])[0]
    print('Reference reviewed reuse import: current positive and 4 exact closure/rebinding negatives passed.')
    saved_export = 'use load::{CleanSavedEntrypointSource, verify_resource_archive_context};'
    assert saved_export in sources[0]
    for changed in (
        'use load::verify_resource_archive_context;',
        'use load::{CleanSavedEntrypointSource, verify_resource_archive_context, extra};',
        'use load::{CleanSavedEntrypointSource as Role, verify_resource_archive_context};',
    ):
        assert _eph_source_profile(sources[0].replace(saved_export, changed, 1), *sources[1:])[0]
    for original, changed in (
        ('HOT_WORK_UNITS: u64 = 512 << 20', 'HOT_WORK_UNITS: u64 = 256 << 20'),
        ('COLD_RESIDENT_BYTES: u64 = 2048 << 20', 'COLD_RESIDENT_BYTES: u64 = 512 << 20'),
        ('work: 64 << 30,', 'work: 32 << 30,'),
        ('staged: 8 << 30,', 'staged: 4 << 30,'),
    ):
        assert original in sources[2]
        assert _eph_source_profile(*sources[:2], sources[2].replace(original, changed, 1))[0]
    print('Reference saved entrypoint and Hot/Cold caps: 7 exact export/rebinding/cap negatives passed.')
    path = root / 'scripts/tests/format_enum_parameter/run_tests.py'
    spec = importlib.util.spec_from_file_location('_cell_enum_parameter_suite', path)
    suite = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(suite)
    result = suite.run(root=root, registry_path=registry_path,
                       checker=types.SimpleNamespace(**globals()))
    if result['status'] != 'PASS':
        raise AssertionError('enum parameter source profile tests failed')


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--check',action='store_true');parser.add_argument('--self-test',action='store_true');args=parser.parse_args()
    errors,count,types=check()
    if errors:
        print('\n'.join(errors));return 1
    if args.self_test:
        source_filter_self_test()
        initial_baseline_source_self_test()
        header_inventory_self_test()
        nested_header_self_test()
        python_producer_self_test()
        pin_shape_binding_self_test()
        node_delete_binding_self_test()
        reference_v4_contract_self_test()
        reference_head_contract_self_test()
        negative_checks()
        explicit_header_binding_self_test()
        enum_parameter_profile_self_test()
    print(f'Current Cell baseline verified: {count} format families, {types} envelope/codec header types; schema identity, current version and automation inventory agree.')
    return 0
if __name__=='__main__':raise SystemExit(main())
