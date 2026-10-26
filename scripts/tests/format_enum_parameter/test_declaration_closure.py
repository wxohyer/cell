"""r2 additions; r1's nine groups are preserved; independent mutation bytes rebase onto actual source."""
import ast,json,tempfile,unittest
from pathlib import Path
PARENT='project/src/reference_format.rs'
SCHEMA='project/src/reference_format/schema.rs'
CODEC='project/src/reference_format/codec.rs'
CHECKER=None;ROOT=None;ROWS=None

def configured_suite(checker,artifact_root,rows):
 global CHECKER,ROOT,ROWS
 CHECKER=checker;ROOT=Path(artifact_root);ROWS=rows
 return unittest.defaultTestLoader.loadTestsFromTestCase(DeclarationClosureTests)

class DeclarationClosureTests(unittest.TestCase):
 def setUp(self):
  (ROOT/'tmp').mkdir(exist_ok=True)
  self.tmp=tempfile.TemporaryDirectory(dir=ROOT/'tmp',prefix='closure-')
  self.root=Path(self.tmp.name)
  self.original={p:(ROOT/'fixture'/p).read_text() for p in [PARENT,SCHEMA,CODEC]}
  self.reset()
 def tearDown(self):self.tmp.cleanup()
 def reset(self):
  for p,text in self.original.items():
   f=self.root/p;f.parent.mkdir(parents=True,exist_ok=True);f.write_text(text)
 def errors(self):return CHECKER.enum_parameter_header_inventory_errors(self.root,ROWS,{'formats':ROWS,'non_envelope_version_types':[]})
 def append(self,path,addition):
  self.reset();(self.root/path).write_text(self.original[path]+addition)
 def test_10_four_independent_original_mutations_rejected_unchanged(self):
  evidence=json.loads((ROOT/'independent-original/probe-results-initial.json').read_text())
  cases=[x for x in evidence['cases'] if x['case']!='baseline']
  self.assertEqual(len(cases),4)
  for case in cases:
   with self.subTest(case=case['case']):
    self.assertTrue(case['accepted'],'preserve the independently observed r1 failure')
    self.append(case['mutated_source'],case['added_source'])
    for p in self.original:
     old_base=(ROOT/'independent-original/cases/baseline'/p).read_text()
     addition=case['added_source'] if p==case['mutated_source'] else ''
     self.assertEqual(old_base+addition,(ROOT/'independent-original/cases'/case['case']/p).read_text())
     self.assertEqual(self.original[p]+addition,(self.root/p).read_text())
    self.assertTrue(self.errors())
 def test_11_value_namespace_and_import_closure(self):
  additions=[
   'const require: fn(bool, &str) -> Result<()> = |_, _| Ok(());',
   'static require: fn(bool, &str) -> Result<()> = |_, _| Ok(());',
   'const require: &str = "decoy";',
   'static VERSION: u32 = 99;',
   'use foreign as db;', 'use foreign as serde;', 'use foreign as std;',
   'use foreign as cell_storage;', 'use foreign as cell_id;',
   'extern crate foreign as db;', 'extern crate foreign as serde;',
   'use foreign::{require};', 'type Result<T> = foreign::Result<T>;',
   'mod db {}', 'struct serde;', 'fn extra() {}',
   'const UNREVIEWED: u32 = 1;',
  ]
  for p in [PARENT,SCHEMA,CODEC]:
   for addition in additions:
    with self.subTest(path=p,addition=addition):
     self.append(p,'\n'+addition+'\n');self.assertTrue(self.errors())
 def test_12_impl_owners_members_and_nested_items(self):
  additions=[
   'impl<T> Envelope<T> { fn extra(project:ProjectId,payload:T)->Self { Self {role:Role::RawBody,version:99,project,payload} } }',
   'impl<T> foreign::Make for Envelope<T> {}',
   'impl<T> ObjectRef { fn extra()->Self { todo!() } }',
   'impl Role { const EXTRA:u32=1; }',
  ]
  for addition in additions:
   with self.subTest(addition=addition):
    self.append(SCHEMA,'\n'+addition+'\n');self.assertTrue(self.errors())
  self.reset()
  text=self.original[CODEC].replace('impl ObjectBatch {','impl ObjectBatch {\n fn extra(&self) {}',1)
  (self.root/CODEC).write_text(text);self.assertTrue(self.errors())
  for nested in ['impl<T> Envelope<T> {}','use foreign as db;','const require:fn(bool,&str)->Result<()>=|_,_|Ok(());','type Alias = Envelope<u32>;']:
   with self.subTest(nested=nested):
    self.reset()
    old='pub fn cold() -> Self {';self.assertIn(old,self.original[CODEC])
    (self.root/CODEC).write_text(self.original[CODEC].replace(old,old+'\n'+nested,1))
    self.assertTrue(self.errors())
 def test_13_runtime_profiles_are_literals_no_generation_or_writes(self):
  # AST proof of the expected-data origin in BOTH executable checker copies.
  for filename in ['check_format_baseline.py']:
   with self.subTest(file=filename):
    tree=ast.parse((ROOT/filename).read_text());assignments={}
    for node in tree.body:
     if isinstance(node,ast.Assign):
      for target in node.targets:
       if isinstance(target,ast.Name):assignments[target.id]=node.value
    self.assertEqual(ast.literal_eval(assignments['_EPH_METHOD_PROFILE']),json.loads((ROOT/'reviewed-token-shapes.json').read_text()))
    self.assertEqual(ast.literal_eval(assignments['_EPH_DECLARATION_PROFILE']),json.loads((ROOT/'reviewed-declaration-shapes.json').read_text()))
    names=assignments['_EPH_BOUND_NAMES'];self.assertIsInstance(names,ast.Call)
    self.assertEqual(names.func.id,'frozenset');self.assertEqual(ast.literal_eval(names.args[0]),json.loads((ROOT/'reviewed-bound-names.json').read_text()))
    for node in ast.walk(tree):
     if isinstance(node,ast.Constant) and isinstance(node.value,str):self.assertNotIn('build_prototype',node.value)
    relevant=[n for n in tree.body if isinstance(n,(ast.FunctionDef,ast.AsyncFunctionDef)) and (n.name.startswith('_eph') or n.name.startswith('enum_parameter_header'))]
    for fn in relevant:
     for node in ast.walk(fn):
      if isinstance(node,ast.Call):
       name=node.func.attr if isinstance(node.func,ast.Attribute) else node.func.id if isinstance(node.func,ast.Name) else ''
       self.assertNotIn(name,{'exec','eval','compile','write_text','write_bytes','dump','system','run','Popen','import_module','spec_from_file_location'})
      if isinstance(node,(ast.Assign,ast.AugAssign,ast.AnnAssign)):
       targets=node.targets if isinstance(node,ast.Assign) else [node.target]
       for target in targets:
        self.assertFalse(any(isinstance(t,ast.Name) and t.id in {'_EPH_METHOD_PROFILE','_EPH_DECLARATION_PROFILE','_EPH_BOUND_NAMES'} for t in ast.walk(target)))
  runner=(ROOT/'portable_runner.py').read_text()
  self.assertNotIn('build_prototype',runner)
  self.assertFalse((ROOT/'build_prototype.py').exists())
  self.assertFalse((ROOT/'enum_parameter_header_helper.py').exists())
  # The formal checker is the only executable validator. No duplicate helper
  # or authoring generator is distributed/refreshed by this portable suite.
  for node in ast.walk(ast.parse(runner)):
   if isinstance(node,ast.Call):
    name=node.func.attr if isinstance(node.func,ast.Attribute) else node.func.id if isinstance(node.func,ast.Name) else ''
    self.assertNotIn(name,{'exec','eval','system','Popen','check_call','check_output'})
 def test_14_reviewed_imports_whitespace_and_safe_literal_positive(self):
  self.assertEqual(self.errors(),[])
  self.append(CODEC,'\nconst UNIQUE_LITERAL_DECOY:&str="use foreign as db; const require:bad;";\n')
  self.assertEqual(self.errors(),[])
  self.reset()
  (self.root/SCHEMA).write_text(self.original[SCHEMA].replace('use db::{','use /* reviewed root */ db :: {',1))
  self.assertEqual(self.errors(),[])
