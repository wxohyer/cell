"""Actual-source ID-module and exact ID-helper macro boundaries, no Rust claims."""
import tempfile,unittest
from pathlib import Path
PARENT='project/src/reference_format.rs';SCHEMA='project/src/reference_format/schema.rs';CODEC='project/src/reference_format/codec.rs'
CHECKER=None;ROOT=None;ROWS=None
MACRO='cell_id::define_id!(pub struct ImageId("authorimage"));'
MODULE='mod image_identity {\n    use std::result::Result;\n    '+MACRO+'\n}'

def configured_suite(checker,artifact_root,rows):
 global CHECKER,ROOT,ROWS
 CHECKER=checker;ROOT=Path(artifact_root);ROWS=rows
 return unittest.defaultTestLoader.loadTestsFromTestCase(ActualSourceMacroTests)
class ActualSourceMacroTests(unittest.TestCase):
 def setUp(self):
  self.tmp=tempfile.TemporaryDirectory(dir=ROOT/'tmp',prefix='actual-macro-');self.root=Path(self.tmp.name)
  self.original={p:(ROOT/'fixture'/p).read_text() for p in [PARENT,SCHEMA,CODEC]};self.reset()
 def tearDown(self):self.tmp.cleanup()
 def reset(self):
  for p,s in self.original.items():
   f=self.root/p;f.parent.mkdir(parents=True,exist_ok=True);f.write_text(s)
 def errors(self):return CHECKER.enum_parameter_header_inventory_errors(self.root,ROWS,{'formats':ROWS,'non_envelope_version_types':[]})
 def replace(self,path,old,new):
  self.reset();self.assertIn(old,self.original[path]);(self.root/path).write_text(self.original[path].replace(old,new,1))
 def test_19_isolated_module_exact_members_import_path_uniqueness(self):
  self.assertIn(MODULE,self.original[SCHEMA]);self.assertEqual(self.errors(),[])
  variants=[
   MODULE.replace('use std::result::Result;','use super::Result;'),
   MODULE.replace('use std::result::Result;','use foreign as std; use std::result::Result;'),
   MODULE.replace('use std::result::Result;',''),
   MODULE.replace('use std::result::Result;','use std::result::Result; use super::*;'),
   MODULE.replace('use std::result::Result;','type Result<T> = super::Result<T>;'),
   MODULE.replace(MACRO,'#[allow(dead_code)] '+MACRO),
   '#[allow(dead_code)] '+MODULE,
   MODULE.replace(MACRO,MACRO+'\nconst require:fn(bool,&str)->Result<(),()> = |_,_|Ok(());'),
   MODULE.replace(MACRO,MACRO+'\nmod nested {}'),
   MODULE.replace(MACRO,'mod nested {'+MACRO+'}'),
   MODULE.replace(MACRO,'fn hidden(){'+MACRO+'}'),
   MODULE+'\n'+MODULE,
   MODULE.replace('mod image_identity','mod other_identity'),
   'pub '+MODULE,
   MACRO,
  ]
  for v in variants:
   with self.subTest(module=v):self.replace(SCHEMA,MODULE,v);self.assertTrue(self.errors())
  for replacement in ['pub use foreign::ImageId;','pub use image_identity::ImageId as Alias;','use image_identity::*;','']:
   with self.subTest(reexport=replacement):self.replace(SCHEMA,'pub use image_identity::ImageId;',replacement);self.assertTrue(self.errors())
  self.replace(SCHEMA,MODULE,'mod image_identity { /* exact */ use std :: result :: Result ; '+MACRO+' }');self.assertEqual(self.errors(),[])
 def test_20_only_two_whole_body_fixed_id_helpers_allow_format(self):
  self.assertEqual(self.errors(),[])
  for old,new in [
   ('format!(', 'std::format!('),('format!(', 'crate::format!('),
   ('"reference-image/1/{}/{}/{}/{}"','"reference-change/1/{}/{}/{}/{}"'),
   ('"reference-change/1/{}/{}/{}/{}"','"other/{}/{}/{}/{}"'),
   ('request.command_id, binding, owner, before','request.command_id, binding, owner, owner'),
   ('pub(crate) fn derive_image(', 'pub(crate) fn other_image('),
   ('pub(crate) fn derive_change(', 'pub(crate) fn other_change('),
   ('cell_id::NamespacedIdGenerator::new(project.into_raw())','cell_id::NamespacedIdGenerator::new(owner.into_raw())'),
  ]:
   with self.subTest(old=old,new=new):self.replace(PARENT,old,new);self.assertTrue(self.errors())
  for needle in ['pub(crate) fn invalid(text: impl Into<String>) -> ProjectCommandError {','pub(crate) fn descriptor_matches(actual: &CodecIdentity, expected: &CodecIdentity) -> Result<()> {']:
   with self.subTest(unreviewed_function=needle):self.replace(PARENT,needle,needle+'\nlet ignored=format!("unreviewed");');self.assertTrue(self.errors())
  self.replace(SCHEMA,'pub fn validate(&self) -> Result<()> {','pub fn validate(&self) -> Result<()> {\nlet ignored=format!("unreviewed");');self.assertTrue(self.errors())
  for addition in ['\nuse foreign::format;','\nmacro_rules! format { ($($x:tt)*) => { "bad" } }','\nfn format(){}','\nfn other(){let x=format!("unreviewed");}']:
   with self.subTest(addition=addition):
    self.reset();(self.root/PARENT).write_text(self.original[PARENT]+addition);self.assertTrue(self.errors())
  self.replace(PARENT,'format!(', 'format /* exact reviewed invocation */ ! (');self.assertEqual(self.errors(),[])
