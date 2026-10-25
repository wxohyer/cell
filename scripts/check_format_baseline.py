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

P1_ENVELOPES = {"cell-project", "cell.project_head"}
P1_CAPABILITY = "cell.project.ui-author-delta.v1"
P3_WAL_FAMILY = "cell.project.history.wal_frame"
P3_CODEC_OWNER = "project/src/history_objects.rs"


def registry_version_policy(row):
    """Keep creation default v1; independent exact families retain their own version."""
    version = row.get('schema_version')
    expected = 2 if row['schema_id'] in {'cell.ui_runtime', 'cell.project_ui_author_delta_migration_journal', P3_WAL_FAMILY} else 1
    if type(version) is not int or version != expected:
        return False
    if row['schema_id'] == P3_WAL_FAMILY:
        if (row.get('owner') != P3_CODEC_OWNER or row.get('type') != 'WalFrameV2'
                or row.get('version_constant') != 'WAL_SCHEMA_VERSION'
                or row.get('constant_source') != P3_CODEC_OWNER
                or row.get('wire_role') != 'wal_frame' or not row.get('nested_header')):
            return False
    if row['schema_id'] in P1_ENVELOPES:
        return (row.get('supported_versions') == [1, 2]
                and all(type(v) is int for v in row.get('supported_versions', []))
                and row.get('capability_sets') == {'1': None, '2': [P1_CAPABILITY]}
                and type(row.get('default_write_version')) is int
                and row.get('default_write_version') == 1)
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


def serialization_calls(text):
    if not re.search(r'\b(?:serde_json|ron)::', text):
        return {}
    text = production_rust_source(text)
    functions = list(re.finditer(r'\bfn\s+(\w+)', text))
    observed = {}
    for match in re.finditer(r'\b(serde_json|ron)::(from_slice|from_str|from_value|to_vec|to_vec_pretty|to_string|to_string_pretty|to_value|to_writer|to_writer_pretty)\b', text):
        before = [fn for fn in functions if fn.start() < match.start()]
        function = before[-1][1] if before else '<module>'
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
    ids = [row['schema_id'] for row in formats]
    require(len(ids) == len(set(ids)), 'duplicate format family ID')
    envelope_source = (root / 'db/src/project_layout.rs').read_text()
    require(constant_version_matches(envelope_source, 'PROJECT_CAPABILITY_FORMAT_VERSION', 2), 'P1 envelope capability version drift')
    require('pub const UI_AUTHOR_DELTA_CAPABILITY: &str = "'+P1_CAPABILITY+'"' in envelope_source, 'P1 required capability spelling drift')
    require('validate_envelope_capabilities' in envelope_source and 'values.len() == 1' in envelope_source, 'P1 closed capability validator missing')
    covered = set()
    explicit_approved_rows = []
    for row in formats:
        key = row['schema_id']
        path = root / row['owner']
        require(path.is_file(), f'{key}: missing owner {row["owner"]}')
        if not path.is_file(): continue
        source = path.read_text()
        version = row['schema_version']
        require(registry_version_policy(row), f'{key}: invalid strict registry version/capability policy')
        typ = row.get('type')
        if row.get('explicit_header_binding') is not None:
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
                literal_guard = re.search(r'\b'+row['version_field']+r'\"?\s*(?::|!=|==)\s*'+re.escape(str(version))+r'\b', source)
                json_assignment = re.search(r'\["'+re.escape(row['version_field'])+r'"\]\s*=\s*serde_json::json!\('+re.escape(str(version))+r'\)', source)
                require(literal_guard is not None or (key == 'cell.project.format_migration_result' and json_assignment is not None), f'{key}: actual literal version assignment/guard missing')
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

def negative_checks():
    current=json.loads(REGISTRY.read_text())
    cases=[('missing schema identity',lambda d:d.pop('schema_id')),
           ('wrong family',lambda d:d.update(schema_id='cell.scene')),
           ('unknown version',lambda d:d['formats'][0].update(schema_version=2)),
           ('non-current author version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.blueprint_program').update(schema_version=next(v['schema_version'] for v in d['formats'] if v['schema_id']=='cell.blueprint_program') + 1)),
           ('Prefab version mismatch',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.prefab').update(schema_version=next(v['schema_version'] for v in d['formats'] if v['schema_id']=='cell.prefab') + 1)),
           ('unknown envelope version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell-project').update(supported_versions=[1,2,3])),
           ('unknown required capability',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.project_head').update(capability_sets={'1':None,'2':['cell.future']})),
           ('silent v2 creation default',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell-project').update(default_write_version=2)),
           ('foreign schema dual-version opt-in',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.prefab').update(supported_versions=[1,2])),
           ('runtime UI downgrade',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.ui_runtime').update(schema_version=1)),
           ('runtime UI future version',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.ui_runtime').update(schema_version=3)),
           ('wrong version field',lambda d:d['formats'][0].update(version_field='bogus_version')),
           ('fake constant',lambda d:d['formats'][0].update(version_constant='NOT_ACTUAL')),
           ('registered Arena header',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.render_job_snapshot').update(type='MissingSnapshotEnvelope')),
           ('registered Arena serialization',lambda d:d.update(serialization_boundary_audit=[v for v in d['serialization_boundary_audit'] if v['owner']!='arena/raytrace/src/snapshot.rs'])),
           ('unregistered versioned header',lambda d:d.update(formats=[v for v in d['formats'] if v['schema_id']!='cell.blueprint_breakpoints'])),
           ('unreviewed internal versioned DTO',lambda d:d.update(non_envelope_version_types=[v for v in d['non_envelope_version_types'] if not (v['owner']==P3_CODEC_OWNER and v['type']=='ObjectRef')])),
           ('duplicate serialization review',lambda d:d['serialization_boundary_audit'].append(dict(d['serialization_boundary_audit'][0]))),
           ('missing nested family',lambda d:d.update(formats=[v for v in d['formats'] if v['schema_id']!='cell.project.history.entry'])),
           ('missing actual nested type',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.project.history.entry').update(type=None)),
           ('wrong nested wire role',lambda d:next(v for v in d['formats'] if v['schema_id']=='cell.project.history.entry').update(wire_role='effect')),
           ('nested WAL version drift',lambda d:next(v for v in d['formats'] if v['schema_id']==P3_WAL_FAMILY).update(schema_version=1)),
           ('nested WAL fake constant',lambda d:next(v for v in d['formats'] if v['schema_id']==P3_WAL_FAMILY).update(version_constant='OBJECT_SCHEMA_VERSION')),
           ('missing nested serializer audit',lambda d:d.update(serialization_boundary_audit=[v for v in d['serialization_boundary_audit'] if not (v['owner']==P3_CODEC_OWNER and v['function']=='encode')])),
           ('unreviewed nested BodyRef DTO',lambda d:d.update(non_envelope_version_types=[v for v in d['non_envelope_version_types'] if not (v['owner']==P3_CODEC_OWNER and v['type']=='BodyRef')])),
           ('shared header cannot be excluded',lambda d:d['non_envelope_version_types'].append(dict(owner=P3_CODEC_OWNER,type='ObjectHeader',reason='invalid duplicate exclusion')))]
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
    ]
    for label, source, expected in cases:
        filtered = production_rust_source(source)
        if len(filtered) != len(source) or filtered.count('\n') != source.count('\n'):
            raise AssertionError(f'Rust source offsets changed: {label}')
        observed = serialization_calls(source)
        if observed != expected:
            raise AssertionError(f'Rust cfg/item filter failed {label}: {observed!r} != {expected!r}')
    for source in ['#[cfg(test)] fn broken() {', '/* unclosed', 'const S: &str = r#"unclosed']:
        try:
            production_rust_source(source)
        except ValueError:
            pass
        else:
            raise AssertionError('malformed Rust source was silently accepted')
    print(f'Rust cfg/item scanner checks passed: {len(cases)} production/exclusion/offset cases and 3 malformed-source refusals.')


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


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--check',action='store_true');parser.add_argument('--self-test',action='store_true');args=parser.parse_args()
    errors,count,types=check()
    if errors:
        print('\n'.join(errors));return 1
    if args.self_test:
        source_filter_self_test()
        header_inventory_self_test()
        nested_header_self_test()
        python_producer_self_test()
        negative_checks()
        explicit_header_binding_self_test()
    print(f'Current Cell baseline verified: {count} format families, {types} envelope/codec header types; schema identity, current version and automation inventory agree.')
    return 0
if __name__=='__main__':raise SystemExit(main())
