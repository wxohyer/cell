"""Portable narrow declaration-profile tests. No Rust/compiler/runtime claims."""
import copy,json,tempfile,unittest
from pathlib import Path
SCHEMA='project/src/reference_format/schema.rs'
CODEC='project/src/reference_format/codec.rs'
PARENT='project/src/reference_format.rs'
CHECKER=None;SOURCE=None;ROWS=None;WORK=None

def configured_suite(checker,source_root,rows,*,temp_root):
    global CHECKER,SOURCE,ROWS,WORK
    CHECKER=checker;SOURCE=Path(source_root);ROWS=rows;WORK=Path(temp_root)
    WORK.mkdir(parents=True,exist_ok=True)
    return unittest.defaultTestLoader.loadTestsFromTestCase(EnumParameterHeaderTests)

class EnumParameterHeaderTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory(dir=WORK,prefix='enum-header-')
        self.root=Path(self.tmp.name)
        self.original={p:(SOURCE/p).read_text() for p in [PARENT,SCHEMA,CODEC]}
        self.reset()
    def tearDown(self):self.tmp.cleanup()
    def reset(self):
        for p,text in self.original.items():
            f=self.root/p;f.parent.mkdir(parents=True,exist_ok=True);f.write_text(text)
    def errors(self,rows=None,extra=None):
        rows=ROWS if rows is None else rows
        registry={'formats':rows,'non_envelope_version_types':extra or []}
        return CHECKER.enum_parameter_header_inventory_errors(self.root,rows,registry)
    def mutate(self,path,old,new):
        self.assertIn(old,self.original[path]);(self.root/path).write_text(self.original[path].replace(old,new,1))
    def mutate_read_raw_guard(self,replacement):
        # 库存预检也调用同名guard；负例必须命中真正受保护的read_raw入口。
        original=self.original[CODEC]
        start_marker='async fn read_raw_with_context<'
        end_marker='async fn read_loose_record<'
        self.assertEqual(original.count(start_marker),1)
        self.assertEqual(original.count(end_marker),1)
        start=original.index(start_marker);end=original.index(end_marker,start)
        span=original[start:end];guard='reference.check(project, role)?;'
        self.assertEqual(span.count(guard),1)
        changed=span.replace(guard,replacement,1)
        self.assertEqual(changed.count(replacement),1)
        mutated=original[:start]+changed+original[end:]
        self.assertEqual(mutated[:start],original[:start])
        self.assertEqual(mutated[start+len(changed):],original[end:])
        (self.root/CODEC).write_text(mutated)
    def test_01_real_envelope_and_all22_typed_roles(self):
        self.assertEqual(len(ROWS),22);self.assertEqual(self.errors(),[])
        self.assertEqual(sum(row['enum_parameter_header']['role_variant']=='Folders' for row in ROWS),1)
        self.assertEqual(sum(row['enum_parameter_header']['role_variant']=='ResourceArchive' for row in ROWS),1)
        self.assertEqual(sum(row['enum_parameter_header']['role_variant']=='ImportProof' for row in ROWS),1)
        for row in ROWS:self.assertEqual(CHECKER.enum_parameter_header_errors(self.root,row),[])
    def test_02_header_role_and_constant_adversaries(self):
        cases=[
          ('missingrole','pub(crate) struct Envelope<T> {\n    pub role: Role,','pub(crate) struct Envelope<T> {'),
          ('optionalrole','pub(crate) struct Envelope<T> {\n    pub role: Role,','pub(crate) struct Envelope<T> {\n    pub role: Option<Role>,'),
          ('defaultversion','pub(crate) struct Envelope<T> {\n    pub role: Role,\n    pub version: u32,','pub(crate) struct Envelope<T> {\n    pub role: Role,\n    #[serde(default)] pub version: u32,'),
          ('skipproject','pub(crate) struct Envelope<T> {\n    pub role: Role,\n    pub version: u32,\n    pub project: ProjectId,','pub(crate) struct Envelope<T> {\n    pub role: Role,\n    pub version: u32,\n    #[serde(skip)] pub project: ProjectId,'),
          ('optionalpayload','pub payload: T,','pub payload: Option<T>,'),
          ('payloadalias','pub payload: T,','#[serde(alias="other")] pub payload: T,'),
          ('extrapayloadfield','pub payload: T,','pub payload:T, pub other:u32,'),
          ('fakeversionliteral','const VERSION: u32 = 1;','const VERSION:u32=2;\nconst FAKE:&str="const VERSION:u32=1;";'),
          ('zeroversion','const VERSION: u32 = 1;','const VERSION: u32 = 0;'),
          ('oldversion2','const VERSION: u32 = 1;','const VERSION: u32 = 2;'),
          ('oldversion3','const VERSION: u32 = 1;','const VERSION: u32 = 3;'),
          ('futureversion5','const VERSION: u32 = 1;','const VERSION: u32 = 5;'),
          ('rolewire','#[serde(rename_all = "snake_case")]','#[serde(rename_all="camelCase")]'),
          ('rolevariantattr','    RawBody,','    #[serde(rename="other")] RawBody,'),
          ('missingraw','    RawBody,',''),
          ('extraenumrole','    Catalog,','    ExtraNewRole,\n    Catalog,'),
          ('rolepayload','    Catalog,','    Catalog { value:u32 },'),
          ('missingactualEnvelope','pub(crate) struct Envelope<T>','pub(crate) struct Different<T>'),
          ('testonlyEnvelope','pub(crate) struct Envelope<T>','#[cfg(test)] pub(crate) struct Envelope<T>'),
          ('unknowncfgEnvelope','pub(crate) struct Envelope<T>','#[cfg(feature="future")] pub(crate) struct Envelope<T>'),
        ]
        for label,old,new in cases:
            with self.subTest(case=label):
                self.reset();self.mutate(SCHEMA,old,new);self.assertTrue(self.errors(),label)
        for replacement in ['#[serde(default,deny_unknown_fields)]','#[serde(transparent)]','// #[serde(deny_unknown_fields)]']:
            with self.subTest(container=replacement):
                self.reset();self.mutate(SCHEMA,'#[serde(deny_unknown_fields)]\npub(crate) struct Envelope<T>',replacement+'\npub(crate) struct Envelope<T>');self.assertTrue(self.errors())
    def test_03_actual_parameter_guards_and_constructed_identity(self):
        cases=[
          (SCHEMA,'self.project == project && self.role == role && self.version == VERSION','true'),
          (SCHEMA,'self.version == VERSION','self.version == 2'),
          (SCHEMA,'self.role == role','true'),
          (SCHEMA,'self.project == project','true'),
          (SCHEMA,'self.length > 0 && self.length <= role.cap()','true'),
          (CODEC,'require(role != Role::RawBody, "raw body needs byte path")?;',''),
          (CODEC,'require(role != Role::RawBody, "raw body needs byte path")?;','if false { require(role != Role::RawBody, "raw body needs byte path")?; }'),
          (CODEC,'let envelope = Envelope {\n            role,','let envelope = Envelope {\n            role: Role::RawBody,'),
          (CODEC,'payload: value,','payload: None,'),
          (CODEC,'        role != Role::RawBody,\n        "raw body cannot be decoded as typed envelope",\n    )?;\n    let bytes = read_raw(storage', '        true,\n        "raw body cannot be decoded as typed envelope",\n    )?;\n    let bytes = read_raw(storage'),
          (CODEC,'reference.check(project, role)?;','// reference.check(project, role)?;'),
          (CODEC,'reference.check(project, role)?;','let fake="reference.check(project, role)?;";'),
          (CODEC,'reference.check(project, role)?;','if false { reference.check(project, role)?; }'),
          (CODEC,'.read_if_length_matches_async(path, reference.length, context)','.read_if_length_matches_async(path, 0, context)'),
          (CODEC,'.ok_or_else(|| invalid("CAS logical length"))?;','.unwrap_or_default();'),
          (CODEC,'require(reader.project == project, "packed index project identity")?;', ''),
          (CODEC,'location.length == reference.length', 'true'),
          (CODEC,'pack_store::read_record(storage, location, reference.digest, &bounded).await?', 'Vec::new()'),
          (CODEC,'bytes.len() as u64 == reference.length && BlobId::for_bytes(&bytes) == reference.digest','true'),
          (CODEC,'bytes.len() as u64 == reference.length && BlobId::for_bytes(&bytes) == reference.digest','BlobId::for_bytes(&bytes) == reference.digest'),
          (CODEC,'bytes.len() as u64 == reference.length && BlobId::for_bytes(&bytes) == reference.digest','bytes.len() as u64 == reference.length'),
          (CODEC,'envelope_role == role && envelope_project == project','true'),
          (CODEC,'envelope_project == project','true'),
          (CODEC,'let (envelope_role, envelope_project) = binary::header(bytes).map_err(binary_error)?;', 'let (envelope_role, envelope_project) = (role, project);'),
          (CODEC,'Ok(payload)','Ok(Default::default())'),
          (CODEC,'Role::RawBody,\n            version: VERSION,','Role::Catalog,\n            version: VERSION,'),
          (PARENT,'if ok { Ok(()) } else { Err(invalid(text)) }','Ok(())'),
        ]
        for path,old,new in cases:
            with self.subTest(path=path,old=old):
                self.reset()
                if path==CODEC and old=='reference.check(project, role)?;':
                    self.mutate_read_raw_guard(new)
                else:self.mutate(path,old,new)
                self.assertTrue(self.errors())
    def test_04_source_escape_and_shadowing_fail_closed(self):
        cases=[
          (CODEC,'\nmod hidden;'),(SCHEMA,'\nmod hidden { }'),
          (PARENT,'\nmod hidden;'),(CODEC,'\ninclude!("escape.rs");'),
          (CODEC,'\nfn require(_:bool,_:&str)->Result<()> { Ok(()) }'),
          (CODEC,'\nconst VERSION:u32=99;'),
          (CODEC,'\nfn local(){ type Alias = Role; }'),
          (CODEC,'\nuse foreign::Role;'),(CODEC,'\nuse foreign::*;'),
          (CODEC,'\nimpl ObjectBatch {}'),
          (SCHEMA,'\nmod hidden { struct Envelope<T>{ payload:T } }'),
          (CODEC,'\nfn hidden(){let x=Envelope {role:Role::Catalog,version:VERSION,project,payload:value};}'),
          (CODEC,'\nfn hidden(){let x=Envelope::<T>{role:Role::Catalog,version:VERSION,project,payload:value};}'),
          (CODEC,'\nunsafe fn hidden(){}'),
          (CODEC,'\n#[unreviewed] struct Hidden;'),
          (CODEC,'\n#[derive(Unreviewed)] struct Hidden;'),
        ]
        for path,addition in cases:
            with self.subTest(addition=addition):
                self.reset();(self.root/path).write_text(self.original[path]+addition);self.assertTrue(self.errors())
        self.reset();self.mutate(PARENT,'mod schema;','#[path="elsewhere.rs"] mod schema;');self.assertTrue(self.errors())
    def test_05_closed_metadata_no_legacy_optin(self):
        for field,value in [('owner','app/cell/src/bundled.rs'),('type','ObjectRef'),('wire_role','other'),('schema_version',True),('schema_id','cell.project.history.effect'),('identity_field','schema_id'),('codec_sources',[PARENT,SCHEMA,'old.rs']),('codec_sources',[PARENT,SCHEMA,{}]),('related_types',[{'owner':'old.rs','type':'OldHeader'}])]:
            with self.subTest(field=field):
                rows=copy.deepcopy(ROWS);rows[0][field]=value;self.assertTrue(self.errors(rows))
        for field,value in [('codec_source','../escape.rs'),('guard_source','old.rs'),('role_source','old.rs'),('role_variant',[]),('raw_variant','OtherRaw'),('writer','other::put')]:
            with self.subTest(metadata=field):
                rows=copy.deepcopy(ROWS);rows[0]['enum_parameter_header'][field]=value;self.assertTrue(self.errors(rows))
    def test_06_inverse_role_coverage_and_no_Envelope_DTO_exclusion(self):
        self.assertTrue(self.errors([]));self.assertTrue(self.errors(ROWS[:-1]));self.assertTrue(self.errors(ROWS+[copy.deepcopy(ROWS[0])]))
        raw=copy.deepcopy(ROWS[0]);raw['enum_parameter_header']['role_variant']='RawBody';raw['wire_role']='raw_body';raw['schema_id']='cell.project.reference.raw_body'
        self.assertTrue(self.errors(ROWS+[raw]))
        self.assertTrue(self.errors(extra=[{'owner':SCHEMA,'type':'Envelope','reason':'cannot hide actualheader'}]))
    def test_07_comments_strings_and_test_only_do_not_fabricate_or_break(self):
        for addition in ['\n// mod hidden; fn require(){ } Envelope { }\n','\nconst FAKE:&str=r#"mod hidden; Envelope {role:whatever};"#;','\n#[cfg(test)] mod hidden { fn require(){ } struct Envelope<T>{x:T} }','\n#[cfg(test)] fn hidden(){let x=Envelope {role:Role::RawBody};}']:
            with self.subTest(addition=addition):
                self.reset();(self.root/CODEC).write_text(self.original[CODEC]+addition);self.assertEqual(self.errors(),[])
        self.reset();self.mutate(SCHEMA,'pub role: Role,','pub /* comment */ role : Role,');self.assertEqual(self.errors(),[])
    def test_08_manual_reference_review_is_not_header_registration(self):
        self.assertEqual(self.errors(extra=[{'owner':SCHEMA,'type':'ObjectRef','reason':'manual nested reference DTO'}]),[])
        self.reset();self.mutate(SCHEMA,'pub payload: T,','// pub payload:T,');self.assertTrue(self.errors())
    def test_09_symlink_source_escape_rejected(self):
        outside=Path(self.tmp.name).parent/(Path(self.tmp.name).name+'-outside.rs')
        outside.write_text(self.original[SCHEMA]);self.addCleanup(outside.unlink)
        (self.root/SCHEMA).unlink();(self.root/SCHEMA).symlink_to(outside)
        self.assertTrue(self.errors())
