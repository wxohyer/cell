"""r3 narrow macro exemption regressions; actual-source module scope; previous mutation payloads preserved."""
import json,tempfile,unittest
from pathlib import Path
PARENT='project/src/reference_format.rs';SCHEMA='project/src/reference_format/schema.rs';CODEC='project/src/reference_format/codec.rs'
MACRO='cell_id::define_id!(pub struct ImageId("authorimage"));'
CHECKER=None;ROOT=None;ROWS=None

def configured_suite(checker,artifact_root,rows):
 global CHECKER,ROOT,ROWS
 CHECKER=checker;ROOT=Path(artifact_root);ROWS=rows
 return unittest.defaultTestLoader.loadTestsFromTestCase(MacroScopeTests)

class MacroScopeTests(unittest.TestCase):
 def setUp(self):
  self.tmp=tempfile.TemporaryDirectory(dir=ROOT/'tmp',prefix='macro-')
  self.root=Path(self.tmp.name);self.original={p:(ROOT/'fixture'/p).read_text() for p in [PARENT,SCHEMA,CODEC]};self.reset()
 def tearDown(self):self.tmp.cleanup()
 def reset(self):
  for p,s in self.original.items():
   f=self.root/p;f.parent.mkdir(parents=True,exist_ok=True);f.write_text(s)
 def errors(self):return CHECKER.enum_parameter_header_inventory_errors(self.root,ROWS,{'formats':ROWS,'non_envelope_version_types':[]})
 def test_15_exact_independent_r2_macro_sources_rejected(self):
  raw=ROOT/'independent-r2-original'
  cases=[x for x in json.loads((raw/'probe-results-initial.json').read_text())['cases'] if x['case'].startswith('new_nested_macro_')]
  self.assertEqual(len(cases),3)
  for case in cases:
   with self.subTest(case=case['case']):
    self.assertTrue(case['accepted'])
    self.reset()
    suffix=case['case'].removeprefix('new_nested_macro_')
    prefix={'crate':'crate::','super':'super::','unprefixed':''}[suffix]
    addition='\n'+prefix+MACRO+'\n'
    needle='pub fn validate(&self) -> Result<()> {'
    old=(raw/'cases/original_baseline'/SCHEMA).read_text()
    self.assertEqual(old.replace(needle,needle+addition,1),(raw/'cases'/case['case']/SCHEMA).read_text())
    (self.root/SCHEMA).write_text(self.original[SCHEMA].replace(needle,needle+addition,1))
    self.assertTrue(self.errors())
 def test_16_complete_path_and_scope_negative_matrix(self):
  needle='pub fn validate(&self) -> Result<()> {'
  for prefix in ['crate::','super::','parent::','::','crate::super::','']:
   for scope in ['replace_reviewed_module_macro','append_top','nested_fn','nested_block']:
    with self.subTest(prefix=prefix,scope=scope):
     if prefix=='' and scope=='replace_reviewed_module_macro':continue
     self.reset();s=self.original[SCHEMA];invocation=prefix+MACRO
     if scope=='replace_reviewed_module_macro':s=s.replace(MACRO,invocation,1)
     elif scope=='append_top':s+='\n'+invocation+'\n'
     elif scope=='nested_fn':s=s.replace(needle,needle+'\n'+invocation,1)
     else:s=s.replace(needle,needle+'\n{'+invocation+'}',1)
     (self.root/SCHEMA).write_text(s);self.assertTrue(self.errors())
 def test_17_unique_direct_item_position_arguments_attributes(self):
  for replacement in ['',MACRO+'\n'+MACRO,'#[derive(Clone)]\n'+MACRO,MACRO.replace('authorimage','other'),MACRO.replace('ImageId','OtherId'),MACRO[:-1],MACRO.replace('cell_id','other'),MACRO.replace('define_id','other')]:
   with self.subTest(replacement=replacement):
    self.reset();(self.root/SCHEMA).write_text(self.original[SCHEMA].replace(MACRO,replacement,1));self.assertTrue(self.errors())
  for placement in ['begin','end','before_previous_const','in_function_only']:
   with self.subTest(placement=placement):
    self.reset();s=self.original[SCHEMA].replace(MACRO,'',1)
    if placement=='begin':s=MACRO+'\n'+s
    elif placement=='end':s+='\n'+MACRO
    elif placement=='before_previous_const':s=s.replace('pub(crate) const HISTORY_COUNT:',MACRO+'\npub(crate) const HISTORY_COUNT:',1)
    else:s=s.replace('pub fn validate(&self) -> Result<()> {','pub fn validate(&self) -> Result<()> {\n'+MACRO,1)
    (self.root/SCHEMA).write_text(s);self.assertTrue(self.errors())
  for p in [PARENT,CODEC]:
   with self.subTest(non_schema=p):
    self.reset();(self.root/p).write_text(self.original[p]+'\n'+MACRO);self.assertTrue(self.errors())
 def test_18_comments_whitespace_and_proven_test_only_positive(self):
  self.assertEqual(self.errors(),[])
  for s in [self.original[SCHEMA].replace(MACRO,'cell_id /* reviewed path */ :: define_id ! ( pub struct ImageId ( "authorimage" ) ) ;',1),self.original[SCHEMA]+'\n// crate::'+MACRO+'\n',self.original[SCHEMA]+'\n#[cfg(test)] fn hidden(){ crate::'+MACRO+' }\n']:
   with self.subTest(source_suffix=s[-120:]):
    self.reset();(self.root/SCHEMA).write_text(s);self.assertEqual(self.errors(),[])
