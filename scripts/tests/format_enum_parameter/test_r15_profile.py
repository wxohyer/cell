"""Reviewed r15 declaration/field changes; no runtime or future Saved-wire claim."""
import tempfile,unittest
from pathlib import Path
PARENT='project/src/reference_format.rs';SCHEMA='project/src/reference_format/schema.rs';CODEC='project/src/reference_format/codec.rs'
CHECKER=None;ROOT=None;ROWS=None
CFG='''#[cfg(feature = "memory-first-authoring")]
impl From<crate::ProjectSessionSaveHistory> for SavePolicy {
    fn from(value: crate::ProjectSessionSaveHistory) -> Self {
        match value {
            crate::ProjectSessionSaveHistory::Checkpoint => Self::Checkpoint,
            crate::ProjectSessionSaveHistory::Preserve => Self::Preserve,
        }
    }
}'''
MERGE='''impl ObjectBatch {
    pub(crate) fn merge(&mut self, other: Self, b: &mut Budget) -> Result<()> {
        self.check_compatible(&other, b)?;
        self.merge_verified(other);
        Ok(())
    }

    fn merge_verified(&mut self, other: Self) {
        self.ledger_facts.extend(other.ledger_facts);
        self.objects.extend(other.objects);
        self.refs.extend(other.refs);
        self.index_nodes.extend(other.index_nodes);
        self.history_nodes.extend(other.history_nodes);
    }
}'''
def configured_suite(checker,artifact_root,rows):
 global CHECKER,ROOT,ROWS
 CHECKER=checker;ROOT=Path(artifact_root);ROWS=rows
 return unittest.defaultTestLoader.loadTestsFromTestCase(R15ProfileTests)
class R15ProfileTests(unittest.TestCase):
 def setUp(self):
  self.tmp=tempfile.TemporaryDirectory(dir=ROOT/'tmp',prefix='r15-');self.root=Path(self.tmp.name)
  self.original={p:(ROOT/'fixture'/p).read_text() for p in [PARENT,SCHEMA,CODEC]};self.reset()
 def tearDown(self):self.tmp.cleanup()
 def reset(self):
  for p,s in self.original.items():
   f=self.root/p;f.parent.mkdir(parents=True,exist_ok=True);f.write_text(s)
 def errors(self):return CHECKER.enum_parameter_header_inventory_errors(self.root,ROWS,{'formats':ROWS,'non_envelope_version_types':[]})
 def replace(self,path,old,new):
  self.reset();self.assertIn(old,self.original[path]);(self.root/path).write_text(self.original[path].replace(old,new,1))
 def test_21_r15_actual_baseline_and_whitespace_are_accepted(self):
  self.assertEqual(self.errors(),[])
  self.assertIn(CFG,self.original[SCHEMA]);self.assertIn(MERGE,self.original[CODEC])
  self.assertEqual(set(CHECKER._EPH_METHOD_PROFILE)-{'Budget.visit','Budget.maintenance_slice'},
                   {'require','ObjectRef.check','ObjectBatch.put','ObjectBatch.raw','read_raw','read','decode','decode_envelope','read_with_context','derive_image','derive_change','derive_domain_allocation','required_option','Budget.resident','Budget.stage','Budget.note_decode','Budget.with_escrow','Budget.take_allowance','profile','encode','measure_payload_for_role','encode_object','encode_profile','read_raw_with_context','read_loose_record','read_control_plan','pack_source','object_length','read_raw_with_pending','read_packed_resource','Budget.bind_pack','Budget.pack_is_bound'})
  self.assertEqual(len(CHECKER._EPH_METHOD_PROFILE),34)
  self.replace(SCHEMA,'pub image: ImageId,','pub /* same field */ image : ImageId,');self.assertEqual(self.errors(),[])
  self.replace(SCHEMA,'#[cfg(feature = "memory-first-authoring")]','#[cfg ( feature = "memory-first-authoring" )]');self.assertEqual(self.errors(),[])
 def test_22_feature_cfg_is_one_exact_direct_conversion_only(self):
  variants=[CFG.replace('memory-first-authoring','other'),CFG.replace('Self::Checkpoint,','Self::Preserve,'),CFG.replace('#[cfg(feature = "memory-first-authoring")]\n',''),CFG+'\n'+CFG,CFG.replace('impl From','#[cfg(feature="extra")]\nimpl From')]
  for replacement in variants:
   with self.subTest(replacement=replacement):self.replace(SCHEMA,CFG,replacement);self.assertTrue(self.errors())
  for needle in ['pub(crate) struct Envelope<T> {','pub(crate) struct SavedOwner {','    pub image: ImageId,']:
   with self.subTest(conditional=needle):self.replace(SCHEMA,needle,'#[cfg(feature = "memory-first-authoring")]\n'+needle);self.assertTrue(self.errors())
  self.replace(CODEC,'pub fn cold() -> Self {','pub fn cold() -> Self {\n'+CFG);self.assertTrue(self.errors())
 def test_23_two_ObjectBatch_impls_do_not_allow_extra_or_duplicate_methods(self):
  for addition in ['\nimpl ObjectBatch {}','\n'+MERGE,'\nconst require:fn(bool,&str)->Result<()>=|_,_|Ok(());','\nuse foreign as db;','\nimpl<T> Envelope<T>{fn hidden(project:ProjectId,payload:T)->Self{Self{role:Role::RawBody,version:99,project,payload}}}']:
   with self.subTest(addition=addition):
    self.reset();(self.root/CODEC).write_text(self.original[CODEC]+addition);self.assertTrue(self.errors())
  self.replace(CODEC,MERGE,MERGE.replace('pub(crate) fn merge','pub(crate) fn put'));self.assertTrue(self.errors())
  self.replace(CODEC,MERGE,MERGE.replace('    pub(crate) fn merge','    fn extra() {}\n    pub(crate) fn merge'));self.assertTrue(self.errors())
  self.replace(CODEC,MERGE,MERGE.replace('impl ObjectBatch','impl Foreign'));self.assertTrue(self.errors())
 def test_24_module_edges_and_aliases_remain_closed(self):
  for name in ['history_ledger','result_budget','wal_budget','save_replay','save_witness']:
   for replacement in ['',f'mod {name}_other;',f'#[cfg(feature="memory-first-authoring")] mod {name};',f'mod {name} {{}}']:
    with self.subTest(module=name,replacement=replacement):self.replace(PARENT,f'mod {name};',replacement);self.assertTrue(self.errors())
  for addition in ['\nmod unknown;','\nuse foreign as serde;','\nstatic require:fn(bool,&str)->Result<()>=|_,_|Ok(());','\ninclude!("extra.rs");']:
   with self.subTest(addition=addition):
    self.reset();(self.root/PARENT).write_text(self.original[PARENT]+addition);self.assertTrue(self.errors())
 def test_25_wire_payload_field_changes_require_future_review(self):
  changes=[('pub(crate) struct SavedOwner {','pub(crate) struct SavedOwner {\n pub raw_body:ObjectRef,'),('pub outcome: TerminalOutcome,','pub status: crate::ProjectSessionEditStatus,'),('pub save: Option<SaveCompletion>,','#[serde(default)] pub save: Option<SaveCompletion>,'),('pub save_proof: Option<ObjectRef>,','pub save_proof: ObjectRef,'),('frozen_saved: Vec<SavedOwner>,','frozen_saved: Vec<AuthorOwner>,'),('pub(crate) enum RequestDataBorrowed<\'a> {','pub(crate) enum RequestDataBorrowed<\'a> {\n Other { value: &\'a str },')]
  for old,new in changes:
   with self.subTest(old=old):self.replace(SCHEMA,old,new);self.assertTrue(self.errors())
  self.replace(CODEC,'pub(crate) ledger_facts: Vec<(history_ledger::Key, history_ledger::Fact)>,','pub(crate) ledger_facts: Vec<(Role, ObjectRef)>,');self.assertTrue(self.errors())
