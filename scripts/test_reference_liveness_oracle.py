"""独立声明图 oracle 回归；期望值手算，不调用生产 HistoryLedger。"""
import copy
import importlib.util
import json
from pathlib import Path
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location('reference_liveness_oracle', Path(__file__).with_name('reference_liveness_oracle.py'))
M = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(M)
QA = Path('/Volumes/App/codex/cell-p5-graph-oracle-20261029/qa')
PROJECT = 'project:01a18316-ebe5-74e1-b2d3-e72c8fe21160'
OTHER = 'project:01a18316-ebe5-74e1-b2d3-e72c8fe21161'


def ref(n, role='raw_body', length=10, project=PROJECT):
    return dict(role=role, version=3, project=project, digest='blob:' + f'{n:064x}', length=length)


def target(n, role='raw_body', context='current', **kw):
    return dict(ref=ref(n, role, **kw), context=context)


def edge(t, strength='strong', reason='body', verification_dependency=False):
    return dict(target=t, strength=strength, reason=reason, verification_dependency=verification_dependency)


def node(t, *edges):
    return dict(**t, edges=list(edges))


def graph(nodes, roots):
    return dict(schema_version=1, nodes=nodes, roots=roots)


class OracleTests(unittest.TestCase):
    def closed(self, result):
        self.assertEqual(result['root_coverage'], 'BLOCKED')
        self.assertIs(result['deletion_authorized'], False)
        for forbidden in ('deletable', 'orphans', 'sweep', 'quarantine', 'deletion_candidates'):
            self.assertNotIn(forbidden, result)

    def compute(self, g, **kw):
        result = M.compute_retained_union(g, **kw)
        self.closed(result)
        return result

    def fail(self, g, **kw):
        result = self.compute(g, **kw)
        self.assertEqual(result['oracle_status'], 'FAIL', result)
        self.assertTrue(result['blockers'])
        for field in ('retained_nodes','physical_retained','reason_atoms','weak_commitments'):
            self.assertEqual(result[field],[])
        return result

    def test_reference_format3_accepts_only_exact_version_and_keeps_graph_schema1(self):
        t = target(1)
        original = graph([node(t)], [edge(t)])
        self.assertEqual(original['schema_version'], 1)
        self.assertEqual(self.compute(original)['oracle_status'], 'PASS')
        for version in [True, 1, 2, 4, '3', None]:
            bad = copy.deepcopy(original)
            bad['nodes'][0]['ref']['version'] = version
            with self.subTest(version=version):
                self.fail(bad)

    def test_strict_json(self):
        for text in ('{"x":1,"x":2}', '{"x":NaN}', '{"x":Infinity}', '{"x":1e999}', '{"x":-1e999}'):
            with self.subTest(text=text), self.assertRaises(M.OracleError):
                M.parse_graph(text)

    def test_schema_and_full_identity_validation(self):
        t = target(1)
        g = graph([node(t)], [edge(t)])
        for changes in (dict(schema_version=True), dict(schema_version=2), dict(nodes={}), dict(roots=None), dict(extra=0)):
            with self.subTest(changes=changes):
                self.fail(dict(g, **changes))
        for changes in (dict(version=True), dict(version=2), dict(length=True), dict(length=0), dict(role='unknown'), dict(project='escape'), dict(digest='blob:BAD'), dict(extra=0)):
            bad = copy.deepcopy(g)
            bad['nodes'][0]['ref'].update(changes)
            with self.subTest(changes=changes):
                self.fail(bad)
        for field in ('ref', 'context', 'edges'):
            bad = copy.deepcopy(g)
            del bad['nodes'][0][field]
            self.fail(bad)

    def test_edge_types_and_required_weak_contradiction(self):
        a,b = target(1),target(2)
        g = graph([node(a,edge(b)),node(b)], [edge(a)])
        for changes in (dict(strength='guess'), dict(reason=''), dict(verification_dependency=1), dict(extra=True), dict(strength='weak_commitment',verification_dependency=True)):
            bad = copy.deepcopy(g)
            bad['nodes'][0]['edges'][0].update(changes)
            self.fail(bad)

    def test_same_project_digest_conflicting_length_rejected(self):
        a,b = target(1),target(1,length=11,context='saved')
        self.fail(graph([node(a),node(b)], [edge(a)]))

    def test_missing_required_and_unknown_context_rejected(self):
        a,b = target(1),target(2)
        self.fail(graph([node(a,edge(b))], [edge(a)]))
        self.fail(graph([node(a)], [edge(dict(ref=a['ref'],context='missing'))]))

    def test_budgets_and_integer_types(self):
        a,b = target(1),target(2)
        g = graph([node(a,edge(b)),node(b)], [edge(a)])
        for kw in (dict(max_nodes=1),dict(max_edges=1),dict(max_visits=1),dict(max_input_bytes=1),dict(max_nodes=True),dict(max_edges=0),dict(max_visits=200001),dict(max_input_bytes=8*1024*1024+1)):
            with self.subTest(kw=kw):
                self.fail(g, **kw)
        with self.assertRaises(M.OracleError):
            M.parse_graph(' '*(8*1024*1024+1))

    def test_invalid_text_and_unknown_map_reject_before_json_encoding(self):
        a = target(1)
        base = graph([node(a)], [edge(a)])
        cases = []
        bad = copy.deepcopy(base)
        bad['roots'][0]['reason'] = 'r' * 4097
        cases.append(bad)
        bad = copy.deepcopy(base)
        bad['nodes'][0]['context'] = 'c' * 4097
        cases.append(bad)
        bad = copy.deepcopy(base)
        bad.update({f'unknown_{i}': None for i in range(512)})
        cases.append(bad)
        for bad in cases:
            with self.subTest(fields=len(bad)), patch('json.JSONEncoder.iterencode', side_effect=AssertionError('invalid input encoded before validation')):
                self.fail(bad)

    def test_source_api_never_reads_files_or_executes_commands(self):
        a = target(1)
        g = graph([node(a)], [edge(a)])
        with patch('builtins.open', side_effect=AssertionError('unexpected open')), patch('pathlib.Path.read_bytes', side_effect=AssertionError('unexpected read')), patch('pathlib.Path.read_text', side_effect=AssertionError('unexpected read')), patch('os.open', side_effect=AssertionError('unexpected os.open')), patch('os.system', side_effect=AssertionError('unexpected command')), patch('subprocess.run', side_effect=AssertionError('unexpected command')), patch('subprocess.Popen', side_effect=AssertionError('unexpected command')):
            result = self.compute(g)
            self.assertEqual(result['oracle_status'], 'PASS', result)

    def check_union(self, g, expected, bytes_total):
        result = self.compute(g)
        self.assertEqual(result['oracle_status'], 'PASS', result)
        actual = {(p['project'],p['digest'],p['length']) for p in result['physical_retained']}
        wanted = {(t['ref']['project'],t['ref']['digest'],t['ref']['length']) for t in expected}
        self.assertEqual(actual,wanted)
        self.assertEqual(result['counts']['physical_union_bytes'],bytes_total)
        self.assertEqual(result['cas_validation'],'NOT_PERFORMED')
        return result

    def reasons(self, result, t):
        rows = [n for n in result['retained_nodes'] if n['ref']==t['ref'] and n['context']==t['context']]
        self.assertEqual(len(rows),1)
        return {v['atom_id']:v['strength'] for v in rows[0]['reasons']}

    def test_shallow_then_strong_upgrade_and_all_root_reasons(self):
        a,b,c = target(1),target(2),target(3)
        g = graph([node(a,edge(b)),node(b,edge(c)),node(c)], [edge(a,'shallow','proof'),edge(a,'strong','current')])
        r = self.check_union(g,[a,b,c],30)
        self.assertEqual(self.reasons(r,a),{'root:0':'shallow','root:1':'strong'})
        self.assertNotIn('root:0',self.reasons(r,b))
        self.assertEqual(self.reasons(r,c)['root:1'],'strong')

    def test_late_second_root_reason_propagates_through_expanded_descendants(self):
        a,b,c,d = [target(i) for i in range(1,5)]
        g = graph([node(a,edge(b)),node(b,edge(c)),node(c),node(d,edge(a))], [edge(a,reason='first'),edge(d,reason='late')])
        r = self.check_union(g,[a,b,c,d],40)
        self.assertEqual(self.reasons(r,c)['root:0'],'strong')
        self.assertEqual(self.reasons(r,c)['root:1'],'strong')

    def test_weak_missing_target_does_not_retain(self):
        a,b = target(1),target(2)
        r = self.check_union(graph([node(a,edge(b,'weak_commitment','sibling'))],[edge(a)]),[a],10)
        self.assertEqual(len(r['weak_commitments']),1)
        self.assertIs(r['weak_commitments'][0]['target_declared'],False)

    def test_required_verification_follows_from_shallow_only_explicit_edge(self):
        a,b,c,d = [target(i) for i in range(1,5)]
        g = graph([node(a,edge(b,reason='required parent',verification_dependency=True),edge(d)),node(b,edge(c)),node(c),node(d)], [edge(a,'shallow','proof header')])
        r = self.check_union(g,[a,b,c],30)
        self.assertEqual(self.reasons(r,c)['root:0'],'strong')
        self.assertTrue(any(x['verification_dependency'] for x in r['reason_atoms']))

    def test_same_physical_different_roles_contexts_keep_distinct_bases(self):
        old = target(1,'image',context='archive old')
        current = target(1,'index_node',context='current index')
        b,c = target(2,context='old base'),target(3,context='current base')
        g = graph([node(old,edge(b)),node(current,edge(c)),node(b),node(c)],[edge(old,reason='archive'),edge(current,reason='current')])
        r = self.check_union(g,[old,b,c],30)
        self.assertEqual(r['counts']['retained_contexts'],4)
        self.assertEqual(r['counts']['retained_identities'],4)
        self.assertEqual(len(next(x for x in r['physical_retained'] if x['digest']==old['ref']['digest'])['identities']),2)
        self.assertNotIn('root:1',self.reasons(r,b))
        self.assertNotIn('root:0',self.reasons(r,c))

    def test_same_exact_identity_different_contexts_deduplicates_bytes_only(self):
        a,b = target(1,'image',context='logical'),target(1,'image',context='physical')
        old,new = target(2),target(3)
        r = self.check_union(graph([node(a,edge(old)),node(b,edge(new)),node(old),node(new)],[edge(a),edge(b)]),[a,old,new],30)
        self.assertEqual(r['counts']['retained_contexts'],4)
        self.assertEqual(r['counts']['retained_identities'],3)
        self.assertNotIn('root:1',self.reasons(r,old))
        self.assertNotIn('root:0',self.reasons(r,new))

    def test_cross_project_same_digest_is_two_physical_objects(self):
        a,b = target(1),target(1,project=OTHER)
        self.check_union(graph([node(a),node(b)],[edge(a),edge(b)]),[a,b],20)

    def test_baseline_credit_does_not_remove_live_raw(self):
        body,meta = target(1),target(2,'folders')
        self.check_union(graph([node(body),node(meta)],[edge(body,reason='baseline raw zero ledger charge'),edge(meta,reason='metadata')]),[body,meta],20)

    def test_archive_exact_old_image_never_resolves_current_alias(self):
        archive,old,new,body = target(1,'resource_archive'),target(2,'image',context='exact revision old'),target(3,'image',context='same owner latest'),target(4)
        g = graph([node(archive,edge(old)),node(old,edge(body)),node(new),node(body)],[edge(archive)])
        self.check_union(g,[archive,old,body],30)

    def test_logical_physical_saved_and_expired_details_other_roots_union(self):
        logical,physical,terminal,request,diff,raw1,raw2 = [target(i,r) for i,r in enumerate(('saved_owner','saved_owner','terminal_result','request','diff','raw_body','raw_body'),1)]
        g = graph([node(logical,edge(raw1)),node(physical,edge(raw2)),node(terminal,edge(request,'weak_commitment','expired detail'),edge(diff,'weak_commitment','expired detail')),node(request,edge(diff)),node(diff),node(raw1),node(raw2)],[edge(logical,reason='logical saved'),edge(physical,reason='physical published'),edge(terminal,reason='terminal fact'),edge(request,reason='history origin')])
        r = self.check_union(g,[logical,physical,terminal,request,diff,raw1,raw2],70)
        self.assertEqual(self.reasons(r,diff)['root:3'],'strong')
        self.assertNotIn('root:2',self.reasons(r,diff))

    def test_domain_full_cause_and_exact_images_keep_only_required_shallow_headers(self):
        # An explicit declaration oracle, not a parser of the production Effect.
        # Full has before/after/creation-Saved images and paired Diff, but no Delta.
        entry, effect, request = target(1, 'history_entry'), target(2, 'effect'), target(3, 'request')
        before, after, saved = target(4, 'image'), target(5, 'image'), target(6, 'image')
        old_raw, new_raw, saved_raw = target(7), target(8), target(9)
        forward, reverse = target(10, 'diff'), target(11, 'diff')
        source, history, publication = target(12, 'state_root'), target(13, 'history_root'), target(14, 'published_commit')
        unrelated, unrelated_raw, unused_delta = target(15, 'author_owner'), target(16), target(17, 'delta')
        g = graph([
            node(entry, edge(effect, reason='original Full cause'), edge(request, reason='original CID request')),
            node(effect, edge(before), edge(after), edge(saved), edge(forward), edge(reverse),
                 edge(source, 'shallow', 'mandatory source header'),
                 edge(history, 'shallow', 'source history header'),
                 edge(publication, 'shallow', 'actual publication generation')),
            node(request), node(before, edge(old_raw)), node(after, edge(new_raw)), node(saved, edge(saved_raw)),
            node(old_raw), node(new_raw), node(saved_raw), node(forward), node(reverse),
            node(source, edge(unrelated)),
            node(history, edge(publication, 'shallow', 'required publication header', verification_dependency=True)),
            node(publication, edge(unrelated)), node(unrelated, edge(unrelated_raw)), node(unrelated_raw), node(unused_delta),
        ], [edge(entry, reason='retained Full entry'), edge(saved, reason='independent Saved selection')])
        result = self.check_union(g, [entry, effect, request, before, after, saved, old_raw, new_raw,
                                     saved_raw, forward, reverse, source, history, publication], 140)
        self.assertEqual(self.reasons(result, publication)['root:0'], 'shallow')
        self.assertEqual(self.reasons(result, history)['root:0'], 'shallow')
        self.assertEqual(self.reasons(result, saved_raw), {'root:0': 'strong', 'root:1': 'strong'})
        self.assertNotIn('root:1', self.reasons(result, new_raw))
        # Removing the actual header read is incomplete even though unrelated trees remain.
        missing = copy.deepcopy(g)
        missing['nodes'] = [n for n in missing['nodes'] if n['ref'] != publication['ref']]
        self.fail(missing)

    def test_bounded_cycle_terminates_with_all_root_reasons(self):
        a,b = target(1),target(2)
        r = self.check_union(graph([node(a,edge(b)),node(b,edge(a))],[edge(a),edge(b)]),[a,b],20)
        for t in (a,b):
            self.assertEqual(self.reasons(r,t)['root:0'],'strong')
            self.assertEqual(self.reasons(r,t)['root:1'],'strong')
        self.assertLess(r['counts']['visits'],50)


if __name__ == '__main__':
    unittest.main()
