"""R1a exact diagnostic repr/macro/local-const exceptions; no general Rust proof."""
import tempfile,unittest
from pathlib import Path
PARENT='project/src/reference_format.rs';SCHEMA='project/src/reference_format/schema.rs';CODEC='project/src/reference_format/codec.rs'
CHECKER=None;ROOT=None;ROWS=None

def configured_suite(checker,artifact_root,rows):
 global CHECKER,ROOT,ROWS
 CHECKER=checker;ROOT=Path(artifact_root);ROWS=rows
 return unittest.defaultTestLoader.loadTestsFromTestCase(R1aProfileTests)
class R1aProfileTests(unittest.TestCase):
 def setUp(self):
  self.tmp=tempfile.TemporaryDirectory(dir=ROOT/'tmp',prefix='r1a-profile-');self.root=Path(self.tmp.name)
  self.original={p:(ROOT/'fixture'/p).read_text() for p in [PARENT,SCHEMA,CODEC]};self.reset()
 def tearDown(self):self.tmp.cleanup()
 def reset(self):
  for p,s in self.original.items():
   f=self.root/p;f.parent.mkdir(parents=True,exist_ok=True);f.write_text(s)
 def errors(self):return CHECKER.enum_parameter_header_inventory_errors(self.root,ROWS,{'formats':ROWS,'non_envelope_version_types':[]})
 def replace(self,path,old,new):
  self.reset();self.assertIn(old,self.original[path]);(self.root/path).write_text(self.original[path].replace(old,new,1))
 def test_26_diagnostic_repr_is_one_exact_nonwire_enum(self):
  self.assertEqual(self.errors(),[])
  for old,new in [('#[repr(usize)]','#[repr(u64)]'),('pub(crate) enum VisitPhase {','pub(crate) enum VisitPhase {\nExtra,'),('pub(crate) struct Budget {','#[repr(usize)]\npub(crate) struct Budget {')]:
   with self.subTest(old=old,new=new):self.replace(CODEC,old,new);self.assertTrue(self.errors())
  self.replace(SCHEMA,'pub(crate) struct Envelope<T> {','#[repr(usize)]\npub(crate) struct Envelope<T> {');self.assertTrue(self.errors())
  self.replace(CODEC,'#[repr(usize)]','#[ repr ( usize ) ]');self.assertEqual(self.errors(),[])
 def test_27_Budget_format_exception_does_not_allow_other_macro_sites(self):
  for old,new in [('format!(', 'std::format!('),('"object visits / NeedsCold; charged={};','"changed diagnostics; charged={};'),('pub fn cold() -> Self {','pub fn cold() -> Self { let _x=format!("new");')]:
   with self.subTest(old=old,new=new):self.replace(CODEC,old,new);self.assertTrue(self.errors())
  self.replace(CODEC,'format!(', 'format /* reviewed call */ ! (');self.assertEqual(self.errors(),[])
  self.reset();(self.root/CODEC).write_text(self.original[CODEC]+'\nimpl Budget { fn extra(){let x=format!("new");} }');self.assertTrue(self.errors())
  self.replace(SCHEMA,'pub fn validate(&self) -> Result<()> {','pub fn validate(&self) -> Result<()> { crate::cell_id::define_id!(pub struct ImageId("authorimage"));');self.assertTrue(self.errors())
 def test_28_local_constants_exception_is_exact_method_not_general_inner_items(self):
  for old,new in [('const V: u64 = MAINTENANCE_SLICE_VISITS;','const V: u64 = 4096;'),('const V: u64 = MAINTENANCE_SLICE_VISITS;','const V: u64 = MAINTENANCE_SLICE_VISITS; const require:fn(bool,&str)->Result<()>=|_,_|Ok(());'),('pub fn cold() -> Self {','pub fn cold() -> Self { const V:u64=1024;'),('pub fn cold() -> Self {','pub fn cold() -> Self { use foreign as db;')]:
   with self.subTest(old=old,new=new):self.replace(CODEC,old,new);self.assertTrue(self.errors())
  for addition in ['\nimpl Budget {}','\nstatic require:fn(bool,&str)->Result<()>=|_,_|Ok(());','\nuse foreign as serde;']:
   with self.subTest(addition=addition):self.reset();(self.root/CODEC).write_text(self.original[CODEC]+addition);self.assertTrue(self.errors())
  self.replace(CODEC,'const V: u64 = MAINTENANCE_SLICE_VISITS;','const /* exact */ V : u64 = MAINTENANCE_SLICE_VISITS ;');self.assertEqual(self.errors(),[])
 def test_29_R1a_modules_and_count_only_metadata_cannot_open_optin(self):
  for name in ['control_reservation','quota_set','retained_reservation','wal_projection','wal_reservation']:
   for replacement in ['',f'mod {name}_foreign;',f'#[cfg(feature="memory-first-authoring")] mod {name};']:
    with self.subTest(name=name,replacement=replacement):self.replace(PARENT,f'mod {name};',replacement);self.assertTrue(self.errors())
  self.replace(CODEC,'const MAINTENANCE_SLICE_VISITS: u64 = 1024;','const MAINTENANCE_SLICE_VISITS: u64 = 2048;');self.assertTrue(self.errors())
  row=dict(ROWS[0]);row['owner']='project/src/reference_format/control_reservation.rs';row['type']='ControlReservation'
  self.reset();self.assertTrue(CHECKER.enum_parameter_header_errors(self.root,row))
  self.replace(SCHEMA,'pub(crate) struct SavedOwner {','pub(crate) struct SavedOwner {\npub raw_body:ObjectRef,');self.assertTrue(self.errors())
