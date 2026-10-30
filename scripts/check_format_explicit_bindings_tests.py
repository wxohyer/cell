"""Artifact-only source declaration adversaries; no Rust compiler/runtime claim."""
import copy,json,tempfile,unittest
from pathlib import Path
# Configured by the caller; no private-worktree/artifact absolute path is embedded.
WORK=None
PRIVATE=None
PARENT='project/src/history_payloads.rs'
ORIGIN='project/src/history_payloads/origin.rs'
SEQUENCE='project/src/history_payloads/sequence.rs'
AUTH='project/src/history_payloads/auth.rs'
BOUNDED='project/src/history_payloads/bounded.rs'
FILES=[PARENT,ORIGIN,SEQUENCE,AUTH,BOUNDED]
PROTOTYPE=None
REGISTRY=None

def configured_suite(module,registry,*,root,temp_root):
    global PROTOTYPE,REGISTRY,PRIVATE,WORK
    PROTOTYPE=module;REGISTRY=registry;PRIVATE=Path(root);WORK=Path(temp_root)
    WORK.mkdir(parents=True,exist_ok=True)
    return unittest.defaultTestLoader.loadTestsFromTestCase(ExplicitBindings)

class ExplicitBindings(unittest.TestCase):
    def setUp(self):
        self.temp=tempfile.TemporaryDirectory(dir=WORK,prefix='explicit-fixture-')
        self.root=Path(self.temp.name)
        self.source={name:(PRIVATE/name).read_text()for name in FILES}
        for name,text in self.source.items():
            p=self.root/name;p.parent.mkdir(parents=True,exist_ok=True);p.write_text(text)
        self.rows=[r for r in REGISTRY['formats'] if r['schema_id'] in PROTOTYPE.EXPLICIT_PAYLOAD_BINDINGS]
        self.row=copy.deepcopy(next(r for r in self.rows if r['schema_id']=='cell.project.history.entry_with_origin'))
    def tearDown(self):self.temp.cleanup()
    def errors(self,row=None):return PROTOTYPE.explicit_header_binding_errors(self.root,row or self.row)
    def mutate(self,name,old,new):
        self.assertIn(old,self.source[name]);(self.root/name).write_text(self.source[name].replace(old,new,1))
    def reset(self):
        for name,text in self.source.items():(self.root/name).write_text(text)
    def test_four_actual_cross_file_bindings(self):
        for row in self.rows:
            with self.subTest(type=row['type']):self.assertEqual(self.errors(row),[])
    def test_comment_literal_and_test_only_do_not_fabricate_source(self):
        for label,path,old,new in [
            ('missing actual owner',ORIGIN,'pub struct EntryWithOriginV1','pub struct OtherEntry'),
            ('commented field',ORIGIN,'pub header: PayloadHeaderV1,','// pub header: PayloadHeaderV1,'),
            ('missing field',ORIGIN,'pub header: PayloadHeaderV1,',''),
            ('wrong field',ORIGIN,'pub header: PayloadHeaderV1,','pub header: OtherHeader,'),
            ('optional field',ORIGIN,'pub header: PayloadHeaderV1,','pub header: Option<PayloadHeaderV1>,'),
            ('field default',ORIGIN,'pub header: PayloadHeaderV1,','#[serde(default)] pub header: PayloadHeaderV1,'),
            ('field skip',ORIGIN,'pub header: PayloadHeaderV1,','#[serde(skip)] pub header: PayloadHeaderV1,'),
            ('field deserialization skip',ORIGIN,'pub header: PayloadHeaderV1,','#[serde(skip_deserializing)] pub header: PayloadHeaderV1,'),
            ('field rename',ORIGIN,'pub header: PayloadHeaderV1,','#[serde(rename="other")] pub header: PayloadHeaderV1,'),
            ('field alias',ORIGIN,'pub header: PayloadHeaderV1,','#[serde(alias="other")] pub header: PayloadHeaderV1,'),
            ('field flatten',ORIGIN,'pub header: PayloadHeaderV1,','#[serde(flatten)] pub header: PayloadHeaderV1,'),
            ('container default',ORIGIN,'pub struct EntryWithOriginV1','#[serde(default)] pub struct EntryWithOriginV1'),
            ('container custom from',ORIGIN,'pub struct EntryWithOriginV1','#[serde(from="Unchecked")] pub struct EntryWithOriginV1'),
            ('container custom into',ORIGIN,'pub struct EntryWithOriginV1','#[serde(into="Unchecked")] pub struct EntryWithOriginV1'),
            ('actual Deserialize derive absent',ORIGIN,'Serialize, Deserialize','Serialize'),

            ('comment fake attr',ORIGIN,'#[serde(deny_unknown_fields)]','// #[serde(deny_unknown_fields)]'),
            ('literal fake attr',ORIGIN,'#[serde(deny_unknown_fields)]','const FAKE_ATTR: &str = "#[serde(deny_unknown_fields)]";'),
            ('test-only envelope',ORIGIN,'pub struct EntryWithOriginV1','#[cfg(test)] pub struct EntryWithOriginV1'),
            ('test-only impl',ORIGIN,'impl PayloadObjectV1 for EntryWithOriginV1','#[cfg(test)] impl PayloadObjectV1 for EntryWithOriginV1'),
            ('missing actual header',PARENT,'pub struct PayloadHeaderV1','pub struct OtherHeader'),
            ('header project missing',PARENT,'pub project: ProjectId,',''),
            ('header project default',PARENT,'pub project: ProjectId,','#[serde(default)] pub project: ProjectId,'),
            ('header project skipped',PARENT,'pub project: ProjectId,','#[serde(skip)] pub project: ProjectId,'),
            ('header project wrong type',PARENT,'pub project: ProjectId,','pub project: String,'),
            ('header validator wrong role argument',PARENT,'fn validate(&self, role: PayloadRoleV1)','fn validate(&self, role: String)'),
            ('header version default',PARENT,'pub schema_version: u32,','#[serde(default)] pub schema_version: u32,'),
            ('header version skip',PARENT,'pub schema_version: u32,','#[serde(skip)] pub schema_version: u32,'),
            ('header version wrong type',PARENT,'pub schema_version: u32,','pub schema_version: u64,'),
            ('header role skip',PARENT,'pub role: PayloadRoleV1,','#[serde(skip_deserializing)] pub role: PayloadRoleV1,'),
            ('header role wrong type',PARENT,'pub role: PayloadRoleV1,','pub role: String,'),
            ('role mapping comment',PARENT,'#[serde(rename_all = "snake_case")]','// #[serde(rename_all = "snake_case")]'),
            ('role container untagged',PARENT,'pub enum PayloadRoleV1','#[serde(untagged)] pub enum PayloadRoleV1'),
            ('role container custom from',PARENT,'pub enum PayloadRoleV1','#[serde(from="String")] pub enum PayloadRoleV1'),

            ('role mapping fake comment over actual wrong attr',PARENT,'#[serde(rename_all = "snake_case")]','#[serde(rename_all="camelCase")] // #[serde(rename_all="snake_case")]'),
            ('role variant comment',PARENT,'    EntryWithOrigin,','    /* EntryWithOrigin, */'),
            ('role variant rename',PARENT,'    EntryWithOrigin,','    #[serde(rename="other")] EntryWithOrigin,'),
            ('role variant nested fake',PARENT,'    EntryWithOrigin,','    Other { EntryWithOrigin: u32 },'),
            ('version fake const comment',PARENT,'pub const PAYLOAD_SCHEMA_VERSION: u32 = 1;','// pub const PAYLOAD_SCHEMA_VERSION: u32 = 1;'),
            ('version fake const literal',PARENT,'pub const PAYLOAD_SCHEMA_VERSION: u32 = 1;','const FAKE: &str = "pub const PAYLOAD_SCHEMA_VERSION: u32 = 1;";'),
            ('wrong impl const',ORIGIN,'PayloadRoleV1::EntryWithOrigin;','PayloadRoleV1::HistorySequenceNode;'),
            ('impl const comment',ORIGIN,'const ROLE: PayloadRoleV1 = PayloadRoleV1::EntryWithOrigin;','// const ROLE: PayloadRoleV1 = PayloadRoleV1::EntryWithOrigin;'),
            ('impl const literal',ORIGIN,'const ROLE: PayloadRoleV1 = PayloadRoleV1::EntryWithOrigin;','const FAKE: &str = "const ROLE: PayloadRoleV1 = PayloadRoleV1::EntryWithOrigin;";'),
            ('wrong header return',ORIGIN,'&self.header','&self.other'),
            ('literal header return',ORIGIN,'&self.header','"&self.header"'),
            ('header method absent',ORIGIN,'fn header(&self)','fn other_header(&self)'),
            ('validator method absent',ORIGIN,'fn validate_local(&self','fn other_validator(&self'),
            ('validator wrong role',ORIGIN,'self.header.validate(Self::ROLE)?;','self.header.validate(Other::ROLE)?;'),
            ('validator commented role',ORIGIN,'self.header.validate(Self::ROLE)?;','// self.header.validate(Self::ROLE)?;'),
            ('validator role in literal',ORIGIN,'self.header.validate(Self::ROLE)?;','let fake = "self.header.validate(Self::ROLE)?;";'),
            ('validator role in nested function',ORIGIN,'self.header.validate(Self::ROLE)?;','fn unused() { self.header.validate(Self::ROLE)?; }'),
            ('validator role in conditional',ORIGIN,'self.header.validate(Self::ROLE)?;','if false { self.header.validate(Self::ROLE)?; }'),
            ('validator role in opaque macro',ORIGIN,'self.header.validate(Self::ROLE)?;','ignored!(self.header.validate(Self::ROLE)?;);'),
            ('header validator absent',PARENT,'fn validate(&self, role: PayloadRoleV1)','fn other_validate(&self, role: PayloadRoleV1)'),
            ('header role guard absent',PARENT,'require(self.role == role, "payload role")?;','require(true, "payload role")?;'),
            ('header version guard absent',PARENT,'self.schema_version == PAYLOAD_SCHEMA_VERSION,','true,'),
            ('owner module comment',PARENT,'mod origin;','// mod origin;'),
            ('owner module fake empty inline',PARENT,'mod origin;','mod origin {}'),
            ('owner module wrong path attr',PARENT,'mod origin;','#[path="other.rs"] mod origin;'),

        ]:
            with self.subTest(label=label):
                self.mutate(path,old,new);self.assertTrue(self.errors(),label);self.reset()
    def test_nested_fake_declarations_and_duplicate_bindings(self):
        header='#[serde(deny_unknown_fields)] pub struct PayloadHeaderV1 { pub role: PayloadRoleV1, pub schema_version:u32, pub project:ProjectId }'
        owner='#[serde(deny_unknown_fields)] pub struct EntryWithOriginV1 { pub header:PayloadHeaderV1 }'
        self.mutate(PARENT,'pub struct PayloadHeaderV1','pub struct OtherHeader')
        p=self.root/PARENT;p.write_text(p.read_text()+'\nmod fake { '+header+' }\n')
        self.assertTrue(self.errors());self.reset()
        self.mutate(ORIGIN,'pub struct EntryWithOriginV1','pub struct OtherEntry')
        p=self.root/ORIGIN;p.write_text(p.read_text()+'\nmod fake { '+owner+' }\n')
        self.assertTrue(self.errors());self.reset()
        p=self.root/PARENT;p.write_text(p.read_text()+'\n'+header+'\n')
        self.assertTrue(self.errors());self.reset()
        impl=self.source[ORIGIN][self.source[ORIGIN].index('impl PayloadObjectV1 for EntryWithOriginV1'):]
        p=self.root/ORIGIN;p.write_text(p.read_text()+'\n'+impl)
        self.assertTrue(self.errors());self.reset()
        p=self.root/PARENT;p.write_text(p.read_text()+'\n'+impl)
        self.assertTrue(self.errors())
    def test_registry_explicit_source_shape_is_closed(self):
        cases=[('missing source',lambda b:b.update(header_source='project/src/missing.rs')),('wrong owner',None),('wrong role source',lambda b:b.update(role_source=ORIGIN)),('wrong impl source',lambda b:b.update(impl_source=PARENT)),('wrong trait source',lambda b:b.update(trait_source=ORIGIN)),('wrong role',lambda b:b.update(role_variant='HistorySequenceRoot')),('fake macro optin',lambda b:b.update(binding_macro='object')),('wrong header path',lambda b:b.update(field='other')),('outside source',lambda b:b.update(header_source='../outside.rs'))]
        for label,mutate in cases:
            with self.subTest(label=label):
                row=copy.deepcopy(self.row)
                if mutate:mutate(row['explicit_header_binding'])
                else:row['owner']=AUTH
                self.assertTrue(self.errors(row))
        for mutate in [lambda r:r.update(schema_id='cell.scene'),lambda r:r.update(status='current'),lambda r:r.update(identity_field='schema_id'),lambda r:r.update(wire_role='other'),lambda r:r.update(version_field='schema_version'),lambda r:r['explicit_header_binding'].pop('header_source')]:
            row=copy.deepcopy(self.row);mutate(row);self.assertTrue(self.errors(row))
    def test_real_free_call_inventory_excludes_doc_associated_and_fake_calls(self):
        expected={('encode_payload','serde_json::to_writer'):1,('decode_preflighted','serde_json::from_slice'):1}
        self.assertEqual(PROTOTYPE.token_serialization_calls(self.source[PARENT]),expected)
        self.assertEqual(PROTOTYPE.token_serialization_calls(self.source[SEQUENCE]),{})
        # Legacy regex still sees module-level rustdoc text; no function body owns it.
        # The token inventory above must continue excluding this fake call entirely.
        self.assertIn(('<module>','serde_json::from_str'),PROTOTYPE.serialization_calls(self.source[SEQUENCE]))
        for label,text in [('comment',self.source[PARENT].replace('serde_json::to_writer(&mut writer, value)','/* serde_json::to_writer(&mut writer, value) */ Ok::<(), serde_json::Error>(())')),
                           ('literal',self.source[PARENT].replace('serde_json::from_slice(bytes)?','{let fake="serde_json::from_slice(bytes)"; unreachable!()}')),
                           ('test-only',self.source[PARENT].replace('pub fn encode_payload','#[cfg(test)] pub fn encode_payload'))]:
            with self.subTest(label=label):self.assertNotEqual(PROTOTYPE.token_serialization_calls(text),expected)
        associated=self.source[PARENT]+'\nfn associated_only(){let d=serde_json::Deserializer::from_slice(bytes);}\n'
        self.assertEqual(PROTOTYPE.token_serialization_calls(associated),expected)
    def test_full_registry_refuses_fake_boundaries_and_legacy_scanner_optin(self):
        def run(changed):
            file=self.root/'registry.json';file.write_text(json.dumps(changed))
            return PROTOTYPE.check(root=PRIVATE,registry_path=file)[0]
        candidate=copy.deepcopy(REGISTRY);next(r for r in candidate['formats'] if r['schema_id']=='cell.project.history.entry_with_origin')['codec_sources'].append('project/src/history_objects.rs')
        self.assertTrue(any('override any legacy' in error for error in run(candidate)))
        candidate=copy.deepcopy(REGISTRY);candidate['serialization_boundary_audit'].append(dict(owner='project/src/history_payloads/sequence.rs',function='<module>',serde_call='serde_json::from_str',count=1,review='fake rustdoc call'))
        self.assertTrue(any('stale JSON' in error or 'override any legacy' in error for error in run(candidate)))
        candidate=copy.deepcopy(REGISTRY);candidate['serialization_boundary_audit'].append(dict(owner='project/src/history_payloads/bounded.rs',function='strict_object_preflight',serde_call='serde_json::from_slice',count=1,review='fake free call for associated Deserializer'))
        self.assertTrue(any('stale JSON' in error for error in run(candidate)))
        candidate=copy.deepcopy(REGISTRY);candidate['non_envelope_version_types'].append(dict(owner=PARENT,type='PayloadHeaderV1',reason='cannot hide shared envelope header'))
        self.assertTrue(any('cannot also be excluded' in error for error in run(candidate)))
        # New shared-parent wrappers need coverage too; never edit the actual source.
        from unittest.mock import patch
        original_read=Path.read_text
        def extra_wrapper(path,*args,**kwargs):
            text=original_read(path,*args,**kwargs)
            if path == PRIVATE/PARENT:
                text+='\n#[derive(Serialize,Deserialize)] #[serde(deny_unknown_fields)] pub struct UnregisteredParentEnvelope { pub header:PayloadHeaderV1 }\n'
            return text
        with patch.object(Path,'read_text',extra_wrapper):
            self.assertTrue(any('UnregisteredParentEnvelope' in error for error in run(copy.deepcopy(REGISTRY))))
        def sibling_duplicate(path,*args,**kwargs):
            text=original_read(path,*args,**kwargs)
            if path == PRIVATE/SEQUENCE:
                text+='\n'+self.source[ORIGIN][self.source[ORIGIN].index('impl PayloadObjectV1 for EntryWithOriginV1'):]
            return text
        with patch.object(Path,'read_text',sibling_duplicate):
            self.assertTrue(any('across registry sources' in error for error in run(copy.deepcopy(REGISTRY))))
        def unreviewed_module(path,*args,**kwargs):
            text=original_read(path,*args,**kwargs)
            if path == PRIVATE/PARENT:text+='\nmod unreviewed_payload;\n'
            return text
        with patch.object(Path,'read_text',unreviewed_module):
            self.assertTrue(any('explicit parent source closure' in error for error in run(copy.deepcopy(REGISTRY))))




    def test_r2_closed_five_sources_are_all_read_and_metadata_cannot_omit_them(self):
        from unittest.mock import patch
        original_read=Path.read_text;reads=[]
        def read_trace(path,*args,**kwargs):
            reads.append(path)
            return original_read(path,*args,**kwargs)
        with patch.object(Path,'read_text',read_trace):
            inventory=PROTOTYPE.explicit_source_inventory(self.root,self.rows)
        self.assertEqual(inventory['errors'],[])
        self.assertEqual(set(inventory['sources']),set(FILES))
        self.assertTrue(all(self.root/name in reads for name in FILES))
        omitted=copy.deepcopy(self.rows)
        for row in omitted:row['codec_sources']=[p for p in row['codec_sources'] if p!=BOUNDED]
        self.assertTrue(any('five reviewed sources' in e for e in PROTOTYPE.explicit_binding_uniqueness_errors(self.root,omitted)))
        (self.root/BOUNDED).unlink()
        self.assertTrue(any(BOUNDED in e for e in PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows)))
    def test_r2_bounded_duplicate_impl_and_extra_meta_codec_are_reverse_inventoried(self):
        impl=self.source[ORIGIN][self.source[ORIGIN].index('impl PayloadObjectV1 for EntryWithOriginV1'):]
        (self.root/BOUNDED).write_text(self.source[BOUNDED]+'\n'+impl)
        errors=PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows)
        self.assertTrue(any('across registry sources' in e for e in errors))
        self.assertTrue(any(BOUNDED in e and 'owner/type/role' in e for e in errors))
        self.reset()
        extra=self.extra_meta_codec()
        (self.root/ORIGIN).write_text(self.source[ORIGIN]+'\n'+extra)
        inventory=PROTOTYPE.explicit_source_inventory(self.root,self.rows)
        self.assertIn((ORIGIN,'ExtraPayload'),inventory['codec_types'])
        self.assertTrue(any('ExtraPayload' in e and 'owner/type/role' in e for e in inventory['errors']))
        # Literal target alias is an unknown codec target, without resolving it.
        self.reset();(self.root/ORIGIN).write_text(self.source[ORIGIN]+'\ntype AliasPayload = EntryWithOriginV1;\n'+impl.replace('for EntryWithOriginV1','for AliasPayload',1))
        self.assertTrue(any('AliasPayload' in e for e in PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows)))
        self.reset();(self.root/ORIGIN).write_text(self.source[ORIGIN]+'\nuse super::PayloadObjectV1 as AliasTrait;\n')
        self.assertTrue(any('alias declaration' in e for e in PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows)))
    @staticmethod
    def extra_meta_codec():
        return """
#[derive(Serialize,Deserialize)] #[serde(deny_unknown_fields)]
pub struct ExtraPayload { pub meta:PayloadHeaderV1 }
impl sealed::Sealed for ExtraPayload {}
impl PayloadObjectV1 for ExtraPayload {
    const ROLE:PayloadRoleV1=PayloadRoleV1::EntryWithOrigin;
    fn header(&self)->&PayloadHeaderV1 { &self.meta }
    fn validate_local(&self, limits:PayloadCodecLimitsV1)->Result<(),PayloadError> {
        limits.validate()?; self.meta.validate(Self::ROLE)
    }
}
"""
    def test_r2_full_checker_rejects_review_probes_and_keeps_legacy_audit_policy(self):
        from unittest.mock import patch
        original_read=Path.read_text
        def full(registry,patches=None):
            file=self.root/'r2-registry.json';file.write_text(json.dumps(registry))
            def altered(path,*args,**kwargs):
                text=original_read(path,*args,**kwargs)
                return text+(patches or {}).get(path,'')
            with patch.object(Path,'read_text',altered):
                return PROTOTYPE.check(root=PRIVATE,registry_path=file)[0]
        impl=self.source[ORIGIN][self.source[ORIGIN].index('impl PayloadObjectV1 for EntryWithOriginV1'):]
        self.assertTrue(any('across registry sources' in e for e in full(copy.deepcopy(REGISTRY),{PRIVATE/BOUNDED:'\n'+impl})))
        self.assertTrue(any('ExtraPayload' in e and 'owner/type/role' in e for e in full(copy.deepcopy(REGISTRY),{PRIVATE/ORIGIN:self.extra_meta_codec()})))
        # Even an explicit DTO review cannot hide an actual codec impl.
        registry=copy.deepcopy(REGISTRY)
        registry['non_envelope_version_types'].append(dict(owner=ORIGIN,type='ExtraPayload',reason='must not hide codec',nested_header_fields=[dict(field='meta',type='PayloadHeaderV1',header_source=PARENT)]))
        self.assertTrue(any('codec impl cannot be excluded' in e for e in full(registry,{PRIVATE/ORIGIN:self.extra_meta_codec()})))
        # A non-codec DTO may have an explicit, source-verified shared-header review.
        dto='\n#[derive(Serialize,Deserialize)] #[serde(deny_unknown_fields)] pub struct MetaDto { pub meta:PayloadHeaderV1 }\n'
        self.assertTrue(any('MetaDto' in e for e in full(copy.deepcopy(REGISTRY),{PRIVATE/ORIGIN:dto})))
        registry=copy.deepcopy(REGISTRY);registry['non_envelope_version_types'].append(dict(owner=ORIGIN,type='MetaDto',reason='nested metadata only, no codec impl',nested_header_fields=[dict(field='meta',type='PayloadHeaderV1',header_source=PARENT)]))
        self.assertEqual(full(registry,{PRIVATE/ORIGIN:dto}),[])
        # This old audit-only owner happens to have equal raw/token call counts.
        audit_owner='app/cell/src/bundled.rs';text=(PRIVATE/audit_owner).read_text()
        self.assertEqual(PROTOTYPE.serialization_calls(text),PROTOTYPE.token_serialization_calls(text))
        registry=copy.deepcopy(REGISTRY);next(r for r in registry['formats'] if r['schema_id']=='cell.project.history.entry_with_origin')['codec_sources'].append(audit_owner)
        errors=full(registry)
        self.assertTrue(any('override any legacy' in e for e in errors))
        self.assertTrue(any('five reviewed sources' in e for e in errors))
        # Omitting a declared helper cannot remove it from the actual module inventory.
        registry=copy.deepcopy(REGISTRY)
        for row in registry['formats']:
            if row['schema_id'] in PROTOTYPE.EXPLICIT_PAYLOAD_BINDINGS:row['codec_sources']=[p for p in row['codec_sources'] if p!=BOUNDED]
        self.assertTrue(any('five reviewed sources' in e for e in full(registry)))

    def test_r3_all_depth_modules_and_codec_like_impls_fail_closed(self):
        extra=self.extra_meta_codec()
        variants=[
            ('inline nested codec',ORIGIN,'mod hidden { '+extra+' }'),
            ('inline DTO',ORIGIN,'mod hidden { pub struct Meta {pub meta:PayloadHeaderV1} }'),
            ('external child',ORIGIN,'mod hidden;'),
            ('external bounded child',BOUNDED,'mod unseen;'),
            ('function-local module',ORIGIN,'fn local(){ mod hidden { '+extra+' } }'),
            ('function-local bare codec',ORIGIN,'fn local(){ '+extra+' }'),
            ('unknown cfg module',ORIGIN,'#[cfg(any(feature="future",target_os="none"))] mod hidden;'),
            ('unknown inner cfg module',ORIGIN,'mod hidden {#![cfg(any(test,feature="future"))]}'),
            ('late inner cfg cannot hide module',ORIGIN,'mod hidden {fn production(){} #![cfg(test)] mod external;}'),
            ('qualified codec',ORIGIN,extra.replace('impl PayloadObjectV1','impl super::PayloadObjectV1')),
            ('qualified target',ORIGIN,extra.replace('for ExtraPayload','for self::ExtraPayload')),
            ('nested qualified codec',ORIGIN,'fn local(){'+extra.replace('impl PayloadObjectV1','impl super::PayloadObjectV1')+'}'),
            ('local use alias',ORIGIN,'fn local(){use super::PayloadObjectV1 as LocalCodec;}'),
            ('use tree alias',ORIGIN,'use super::{PayloadObjectV1 as LocalCodec};'),
            ('trait alias',ORIGIN,'trait LocalCodec = PayloadObjectV1;'),
            ('type alias',ORIGIN,'type LocalCodec = dyn PayloadObjectV1;'),
            ('include source',ORIGIN,'include!("hidden.rs");'),
            ('include bytes',ORIGIN,'const DATA:&[u8]=include_bytes!("hidden.rs");'),
            ('new macro hides codec',ORIGIN,'macro_rules! hidden {()=>{'+extra+'}}'),
            ('opaque macro invocation',ORIGIN,'hidden!();'),
            ('attribute macro',ORIGIN,'#[unreviewed] struct Hidden;'),
            ('inner attribute macro',ORIGIN,'#![unreviewed]'),
            ('inner cfg_attr',ORIGIN,'#![cfg_attr(feature="future",unreviewed)]'),
            ('derive macro',ORIGIN,'#[derive(Unreviewed)] struct Hidden;'),
            ('qualified derive macro',ORIGIN,'#[derive(hidden::Serialize)] struct Hidden;'),
            ('unreviewed mixed derive path',ORIGIN,'#[derive(thiserror::Serialize)] struct Hidden;'),
            ('cfg_attr source path',ORIGIN,'#[cfg_attr(feature="future",path="hidden.rs")] mod hidden;'),
            ('extra parent module',PARENT,'mod hidden;'),
            ('duplicate sealed',PARENT,'mod sealed {pub trait Sealed{}}'),
        ]
        for label,path,addition in variants:
            with self.subTest(label=label):
                (self.root/path).write_text(self.source[path]+'\n'+addition+'\n')
                self.assertTrue(PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows),label)
                self.reset()
        for label,replacement in [
                ('sealed extra codec','pub trait Sealed {} '+extra),
                ('sealed external module','pub trait Sealed {} mod hidden;'),
                ('sealed function-local module','pub trait Sealed {} fn local(){ mod hidden; }')]:
            with self.subTest(label=label):
                self.mutate(PARENT,'pub trait Sealed {}',replacement)
                self.assertTrue(PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows));self.reset()
        self.mutate(PARENT,'pub struct $name(PayloadObjectRefV1);','pub struct $name(PayloadObjectRefV1); '+extra)
        self.assertTrue(PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows));self.reset()
        self.mutate(PARENT,'typed_ref!(EntryWithOriginRefV1, EntryWithOrigin);','typed_ref!(UnreviewedRef, EntryWithOrigin);')
        self.assertTrue(PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows))

    def test_r3_comments_literals_and_proven_test_only_modules_stay_ignored(self):
        extra=self.extra_meta_codec()
        for label,addition in [
                ('comment','/* mod hidden { '+extra+' } include!("bad"); */'),
                ('literal','const FAKE:&str=r###"mod hidden {'+extra+'} include!("bad");"###;'),
                ('cfg test','#[cfg(test)] mod hidden { '+extra+' mod external; include!("bad"); }'),
                ('cfg test local function','#[cfg(test)] fn local(){ mod hidden; '+extra+' }'),
                ('nested inner cfg test','mod hidden { #![cfg(test)] '+extra+' mod external; }'),
                ('public inner cfg test','#[cfg(feature="future")] pub(crate) mod hidden { #![cfg(test)] '+extra+' }'),
                ('local inner cfg test','fn local(){ mod hidden { #![cfg(test)] '+extra+' } }')]:
            with self.subTest(label=label):
                (self.root/ORIGIN).write_text(self.source[ORIGIN]+'\n'+addition+'\n')
                errors=PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows)
                self.assertEqual(errors,[],label)
                self.reset()
        # Whitespace/comments do not change the reviewed token shape.
        self.mutate(PARENT,'pub trait Sealed {}','pub /*reviewed*/ trait Sealed { /*empty*/ }')
        self.assertEqual(PROTOTYPE.explicit_binding_uniqueness_errors(self.root,self.rows),[])

    def test_r3_full_check_rejects_nested_review_escape_even_if_excluded(self):
        from unittest.mock import patch
        original_read=Path.read_text;registry=copy.deepcopy(REGISTRY)
        registry['non_envelope_version_types'].append(dict(owner=ORIGIN,type='ExtraPayload',reason='nested DTO cannot hide codec',nested_header_fields=[dict(field='meta',type='PayloadHeaderV1',header_source=PARENT)]))
        file=self.root/'r3-registry.json';file.write_text(json.dumps(registry))
        for label,addition in [
                ('review escape','mod hidden { '+self.extra_meta_codec()+' }'),
                ('function-local','fn local(){ '+self.extra_meta_codec()+' }'),
                ('external child','mod hidden;'),
                ('nested alias','fn local(){use super::PayloadObjectV1 as Alias; }')]:
            with self.subTest(label=label):
                def altered(path,*args,**kwargs):
                    text=original_read(path,*args,**kwargs)
                    return text+('\n'+addition if path==PRIVATE/ORIGIN else '')
                with patch.object(Path,'read_text',altered):
                    errors=PROTOTYPE.check(root=PRIVATE,registry_path=file)[0]
                self.assertTrue(any('unsupported' in e or 'unregistered' in e for e in errors),errors)
