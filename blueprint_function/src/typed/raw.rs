//! Pointer-free typed static record. Native metadata and raw decoding derive
//! nominal IDs with the same Definition helpers; no guest describe is executed.
use super::*;
use crate::guest::{
    GuestEntry, GuestLibraryDescription,
    raw::{Reader, Writer},
};
pub const RAW_SECTION_NAME: &str = "cell.blueprint.functions.raw.typed.v1";
pub const RAW_RECORD_VERSION: u32 = 1;
const MAGIC: &[u8; 8] = &[
    b'C',
    b'E',
    b'L',
    b'L',
    b'B',
    b'T',
    b'F',
    b'0' + RAW_RECORD_VERSION as u8,
];
#[derive(Clone, Copy)]
pub struct StaticTypedLibrary {
    pub id: &'static str,
    pub namespace: &'static str,
    pub version: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub category: &'static str,
    pub types: &'static [StaticTypeDeclaration],
    pub functions: &'static [StaticTypedCallable],
}
const fn equal(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}
const fn key(key: &str) {
    assert!(
        crate::definition::stable_key_valid(key),
        "invalid typed stable key"
    );
}
const fn lookup(types: &[StaticTypeDeclaration], name: &str) -> usize {
    let mut i = 0;
    while i < types.len() {
        if equal(types[i].key, name) {
            return i;
        }
        i += 1;
    }
    panic!("typed closure references a missing type")
}
const fn child_height(
    ty: StaticDataType,
    types: &[StaticTypeDeclaration],
    state: &mut [u8; 64],
    heights: &mut [usize; 64],
) -> usize {
    match ty {
        StaticDataType::Named(name) => height(lookup(types, name), types, state, heights),
        _ => 0,
    }
}
const fn height(
    index: usize,
    types: &[StaticTypeDeclaration],
    state: &mut [u8; 64],
    heights: &mut [usize; 64],
) -> usize {
    assert!(state[index] != 1, "recursive typed closure forbidden");
    if state[index] == 2 {
        return heights[index];
    }
    state[index] = 1;
    let mut h = 1;
    match types[index].body {
        StaticTypeBody::Record(fields) => {
            let mut i = 0;
            while i < fields.len() {
                let child = child_height(fields[i].data_type, types, state, heights) + 1;
                if child > h {
                    h = child;
                }
                i += 1;
            }
        }
        StaticTypeBody::List { element, .. } => {
            h = child_height(element, types, state, heights) + 1
        }
        StaticTypeBody::TagEnum(_) => {}
    }
    assert!(h <= 32, "typed closure exceeds depth 32");
    state[index] = 2;
    heights[index] = h;
    h
}
const fn validate_closure(library: &StaticTypedLibrary) {
    assert!(library.types.len() <= 64, "typed closure exceeds 64 types");
    assert!(
        !library.functions.is_empty() && library.functions.len() <= 256,
        "explicit finite guest functions required"
    );
    let mut total_fields = 0;
    let mut i = 0;
    while i < library.types.len() {
        let declaration = library.types[i];
        key(declaration.key);
        let mut j = 0;
        while j < i {
            assert!(
                !equal(library.types[j].key, declaration.key),
                "duplicate typed declaration key"
            );
            j += 1;
        }
        match declaration.body {
            StaticTypeBody::Record(fields) => {
                assert!(fields.len() <= 256, "record exceeds 256 fields");
                total_fields += fields.len();
                j = 0;
                while j < fields.len() {
                    key(fields[j].key);
                    let mut k = 0;
                    while k < j {
                        assert!(
                            !equal(fields[k].key, fields[j].key),
                            "duplicate typed field key"
                        );
                        k += 1;
                    }
                    j += 1;
                }
            }
            StaticTypeBody::TagEnum(variants) => {
                assert!(
                    !variants.is_empty() && variants.len() <= 256,
                    "finite Enum required"
                );
                total_fields += variants.len();
                j = 0;
                while j < variants.len() {
                    key(variants[j].key);
                    let mut k = 0;
                    while k < j {
                        assert!(
                            !equal(variants[k].key, variants[j].key),
                            "duplicate typed variant key"
                        );
                        k += 1;
                    }
                    j += 1;
                }
            }
            StaticTypeBody::List { .. } => {}
        }
        i += 1;
    }
    let mut state = [0; 64];
    let mut heights = [0; 64];
    i = 0;
    while i < library.types.len() {
        height(i, library.types, &mut state, &mut heights);
        i += 1;
    }
    i = 0;
    while i < library.functions.len() {
        let f = library.functions[i];
        assert!(
            f.errors.len() <= 64,
            "typed error count exceeds library budget"
        );
        total_fields += f.inputs.len() + f.parameters.len() + f.outputs.len();
        assert!(total_fields <= 4096, "typed total fields exceed budget");
        key(f.id);
        let mut j = 0;
        while j < i {
            assert!(
                !equal(library.functions[j].id, f.id),
                "duplicate typed function key"
            );
            j += 1;
        }
        validate_fields(f.inputs, library.types);
        validate_fields(f.parameters, library.types);
        validate_fields(f.outputs, library.types);
        distinct_groups(f.inputs, f.parameters);
        distinct_groups(f.inputs, f.outputs);
        distinct_groups(f.parameters, f.outputs);
        j = 0;
        while j < f.errors.len() {
            key(f.errors[j].key);
            let mut k = 0;
            while k < j {
                assert!(
                    !equal(f.errors[k].key, f.errors[j].key),
                    "duplicate typed error key"
                );
                k += 1;
            }
            j += 1;
        }
        i += 1;
    }
}
const fn distinct_groups(a: &[StaticTypedField], b: &[StaticTypedField]) {
    let mut i = 0;
    while i < a.len() {
        let mut j = 0;
        while j < b.len() {
            assert!(
                !equal(a[i].key, b[j].key),
                "duplicate typed callable field key across groups"
            );
            j += 1;
        }
        i += 1;
    }
}
const fn validate_fields(fields: &[StaticTypedField], types: &[StaticTypeDeclaration]) {
    assert!(fields.len() <= 256, "typed field group exceeds 256");
    let mut i = 0;
    while i < fields.len() {
        key(fields[i].key);
        let mut j = 0;
        while j < i {
            assert!(
                !equal(fields[j].key, fields[i].key),
                "duplicate typed callable field key"
            );
            j += 1;
        }
        if let StaticDataType::Named(name) = fields[i].data_type {
            lookup(types, name);
        }
        i += 1;
    }
}
const fn data<const N: usize>(writer: &mut Writer<N>, ty: StaticDataType) {
    match ty {
        StaticDataType::Primitive(ScalarType::Boolean) => writer.u8(0),
        StaticDataType::Primitive(ScalarType::Integer) => writer.u8(1),
        StaticDataType::Primitive(ScalarType::Number) => writer.u8(2),
        StaticDataType::Primitive(ScalarType::String) => writer.u8(3),
        StaticDataType::Primitive(ScalarType::Number32) => writer.u8(4),
        StaticDataType::Primitive(ScalarType::Color) => writer.u8(6),
        StaticDataType::Primitive(ScalarType::Vector) => writer.u8(7),
        StaticDataType::Text => writer.u8(8),
        StaticDataType::Name => writer.u8(9),
        StaticDataType::Named(key) => {
            writer.u8(255);
            writer.text(key);
        }
        _ => panic!("typed raw excludes Bytes and pre-derived foreign IDs"),
    }
}
const fn constraints<const N: usize>(
    writer: &mut Writer<N>,
    value: StaticConstraints,
    bounds: Option<(i64, i64)>,
) {
    let value = value.with_integer_bounds(bounds);
    match value {
        StaticConstraints::None => writer.u8(0),
        StaticConstraints::Integer { min, max } => {
            writer.u8(1);
            writer.optional_integer(min);
            writer.optional_integer(max);
        }
        StaticConstraints::Number { min, max } => {
            writer.u8(2);
            writer.optional_number(min);
            writer.optional_number(max);
        }
        StaticConstraints::String { max_bytes } => {
            writer.u8(3);
            writer.u32(max_bytes);
        }
        _ => panic!("typed raw excludes Bytes constraints"),
    }
}
const fn fields<const N: usize>(
    writer: &mut Writer<N>,
    fields: &[StaticTypedField],
    parameter: bool,
    output: bool,
) {
    assert!(fields.len() <= 256, "typed field group exceeds 256");
    writer.u32(fields.len() as u32);
    let mut i = 0;
    while i < fields.len() {
        let field = fields[i].checked(parameter);
        writer.text(field.key);
        writer.text(field.name);
        data(writer, field.data_type);
        match field.default {
            Some(value) => {
                assert!(!output, "output default forbidden");
                writer.u8(1);
                writer.scalar(value);
            }
            None => writer.u8(0),
        }
        constraints(writer, field.constraints, field.integer_bounds);
        i += 1;
    }
}
const fn record<const N: usize>(library: &StaticTypedLibrary) -> Writer<N> {
    validate_closure(library);
    let mut writer = Writer {
        bytes: [0; N],
        position: 0,
        buffer_profile: false,
    };
    writer.bytes(MAGIC);
    writer.u32(0);
    writer.text(library.id);
    writer.text(library.namespace);
    writer.text(library.version);
    writer.text(library.name);
    writer.text(library.description);
    writer.text(library.category);
    assert!(library.types.len() <= 64, "typed closure exceeds 64 types");
    writer.u32(library.types.len() as u32);
    let mut i = 0;
    let mut members = 0;
    while i < library.types.len() {
        let declaration = library.types[i];
        writer.text(declaration.key);
        writer.text(declaration.name);
        match declaration.body {
            StaticTypeBody::Record(fields) => {
                assert!(fields.len() <= 256, "record exceeds 256 fields");
                members += fields.len();
                writer.u8(0);
                writer.u32(fields.len() as u32);
                let mut j = 0;
                while j < fields.len() {
                    let field = fields[j].checked();
                    writer.text(field.key);
                    writer.text(field.name);
                    data(&mut writer, field.data_type);
                    constraints(&mut writer, field.constraints, field.integer_bounds);
                    j += 1;
                }
            }
            StaticTypeBody::List {
                element,
                max_items,
                constraints: value,
                integer_bounds,
            } => {
                assert!(max_items > 0 && max_items <= 4096, "finite List required");
                writer.u8(1);
                let checked = StaticMember {
                    key: "element",
                    name: "element",
                    data_type: element,
                    constraints: value,
                    integer_bounds,
                }
                .checked();
                data(&mut writer, element);
                writer.u32(max_items);
                constraints(&mut writer, checked.constraints, integer_bounds);
            }
            StaticTypeBody::TagEnum(variants) => {
                assert!(
                    !variants.is_empty() && variants.len() <= 256,
                    "finite Enum required"
                );
                members += variants.len();
                writer.u8(2);
                writer.u32(variants.len() as u32);
                let mut j = 0;
                while j < variants.len() {
                    writer.text(variants[j].key);
                    writer.text(variants[j].name);
                    j += 1;
                }
            }
        }
        assert!(members <= 4096, "typed members exceed budget");
        i += 1;
    }
    assert!(
        !library.functions.is_empty() && library.functions.len() <= 256,
        "explicit guest functions required"
    );
    writer.u32(library.functions.len() as u32);
    i = 0;
    let mut field_count = 0;
    while i < library.functions.len() {
        let function = library.functions[i];
        assert!(
            matches!(function.call_kind, CallableKind::Task),
            "typed guest requires compute Task"
        );
        writer.text(function.id);
        writer.text(function.version);
        writer.text(function.name);
        match function.category {
            Some(value) => {
                writer.u8(1);
                writer.text(value);
            }
            None => writer.u8(0),
        }
        writer.text(function.description);
        writer.u8(match function.determinism {
            CallableDeterminism::InputDeterministic => 0,
            CallableDeterminism::Unspecified => 1,
        });
        fields(&mut writer, function.inputs, false, false);
        fields(&mut writer, function.parameters, true, false);
        fields(&mut writer, function.outputs, false, true);
        field_count += function.inputs.len() + function.parameters.len() + function.outputs.len();
        assert!(field_count <= 4096, "typed callable fields exceed budget");
        assert!(function.errors.len() <= 256, "typed error count exceeded");
        writer.u32(function.errors.len() as u32);
        let mut j = 0;
        while j < function.errors.len() {
            writer.text(function.errors[j].key);
            writer.text(function.errors[j].name);
            writer.text(function.errors[j].description);
            j += 1;
        }
        i += 1;
    }
    if N != 0 {
        let payload = (writer.position - 12) as u32;
        let bits = payload.to_le_bytes();
        writer.bytes[8] = bits[0];
        writer.bytes[9] = bits[1];
        writer.bytes[10] = bits[2];
        writer.bytes[11] = bits[3];
    }
    writer
}
pub const fn raw_record_len(library: &StaticTypedLibrary) -> usize {
    record::<0>(library).position
}
pub const fn encode_raw_library<const N: usize>(library: &StaticTypedLibrary) -> [u8; N] {
    let writer = record::<N>(library);
    assert!(N == writer.position, "typed raw length mismatch");
    writer.bytes
}
enum Data {
    Primitive(ScalarType),
    Text,
    Name,
    Named(String),
}
fn invalid(message: impl Into<String>) -> NodeError {
    NodeError::invalid_contract(message)
}
fn read_data(reader: &mut Reader<'_>) -> NodeResult<Data> {
    Ok(match reader.u8()? {
        0 => Data::Primitive(ScalarType::Boolean),
        1 => Data::Primitive(ScalarType::Integer),
        2 => Data::Primitive(ScalarType::Number),
        3 => Data::Primitive(ScalarType::String),
        4 => Data::Primitive(ScalarType::Number32),
        6 => Data::Primitive(ScalarType::Color),
        7 => Data::Primitive(ScalarType::Vector),
        8 => Data::Text,
        9 => Data::Name,
        255 => Data::Named(reader.text_limit(64)?),
        _ => return Err(invalid("unknown typed data tag")),
    })
}
impl Data {
    fn pin(&self, namespace: CellId) -> NodeResult<PinType> {
        Ok(match self {
            Self::Primitive(ScalarType::Boolean) => PinType::Boolean,
            Self::Primitive(ScalarType::Integer) => PinType::Integer,
            Self::Primitive(ScalarType::Number | ScalarType::Number32) => PinType::Number,
            Self::Primitive(ScalarType::String) => PinType::String,
            Self::Primitive(ScalarType::Color) => PinType::Color,
            Self::Primitive(ScalarType::Vector) => PinType::Vector,
            Self::Text => PinType::Text,
            Self::Name => PinType::Name,
            Self::Named(key) => PinType::NamedType(
                derive_type_id(namespace, key).map_err(|e| invalid(e.to_string()))?,
            ),
            _ => return Err(invalid("invalid typed data kind")),
        })
    }
    fn field(&self, namespace: CellId) -> NodeResult<ScalarType> {
        match self {
            Self::Primitive(ty) => Ok(*ty),
            Self::Named(key) => derive_type_id(namespace, key)
                .map(ScalarType::Named)
                .map_err(|e| invalid(e.to_string())),
            _ => Err(invalid("Text/Name are nominal member leaves only")),
        }
    }
    fn numeric(&self, constraints: ScalarConstraints) -> NodeResult<Option<NumericContract>> {
        match self {
            Self::Primitive(
                ty @ (ScalarType::Integer | ScalarType::Number | ScalarType::Number32),
            ) => {
                let numeric = NumericContract {
                    value_type: *ty,
                    constraints,
                };
                numeric
                    .validate_for(if *ty == ScalarType::Integer {
                        PinType::Integer
                    } else {
                        PinType::Number
                    })
                    .map_err(|e| invalid(e.to_string()))?;
                Ok(Some(numeric))
            }
            _ => {
                if constraints != ScalarConstraints::None {
                    return Err(invalid("non-numeric member has numeric constraints"));
                }
                Ok(None)
            }
        }
    }
}
fn read_constraints(reader: &mut Reader<'_>) -> NodeResult<ScalarConstraints> {
    Ok(match reader.u8()? {
        0 => ScalarConstraints::None,
        1 => ScalarConstraints::Integer {
            min: reader.optional_integer()?,
            max: reader.optional_integer()?,
        },
        2 => ScalarConstraints::Number {
            min: reader.optional_number()?,
            max: reader.optional_number()?,
        },
        3 => ScalarConstraints::String {
            max_bytes: reader.u32()?,
        },
        _ => return Err(invalid("invalid typed constraint kind")),
    })
}
fn read_fields(
    reader: &mut Reader<'_>,
    namespace: CellId,
    parameter: bool,
    output: bool,
) -> NodeResult<Vec<CallablePortSpec>> {
    let count = reader.count(256)?;
    reader.fields = reader
        .fields
        .checked_add(count)
        .filter(|n| *n <= 4096)
        .ok_or_else(|| invalid("typed callable field budget exceeded"))?;
    let mut fields = Vec::with_capacity(count);
    for _ in 0..count {
        let key = reader.text_limit(64)?;
        let name = reader.text_limit(1024)?;
        let value_type = read_data(reader)?.field(namespace)?;
        let default = if reader.flag()? {
            Some(reader.scalar()?)
        } else {
            None
        };
        let constraints = read_constraints(reader)?;
        constraints
            .validate_for(value_type)
            .map_err(|e| invalid(e.to_string()))?;
        if output && default.is_some()
            || parameter
                && matches!(
                    value_type,
                    ScalarType::Named(_) | ScalarType::Color | ScalarType::Vector
                )
        {
            return Err(invalid("unsupported typed default/parameter"));
        }
        if let Some(value) = &default {
            let normalized = constraints
                .validate_value(value_type, value)
                .map_err(|e| invalid(e.to_string()))?;
            if normalized != *value {
                return Err(invalid("typed raw default is not canonical"));
            }
        }
        fields.push(CallablePortSpec {
            key,
            name,
            value_type,
            default: default.map(Into::into),
            constraints,
        });
    }
    Ok(fields)
}
pub fn decode_raw_library(bytes: &[u8]) -> NodeResult<GuestLibraryDescription> {
    if bytes.len() > crate::guest::RAW_RECORD_MAX_BYTES {
        return Err(invalid("typed raw exceeds 1 MiB"));
    }
    let mut reader = Reader {
        bytes,
        position: 0,
        fields: 0,
        buffer_profile: false,
    };
    if reader.take(8)? != MAGIC {
        return Err(invalid("typed raw magic differs"));
    }
    let length = reader.u32()? as usize;
    if length.checked_add(12) != Some(bytes.len()) {
        return Err(invalid("typed raw length differs"));
    }
    let id = reader.text_limit(128)?;
    let namespace: CellId = reader
        .text_limit(36)?
        .parse()
        .map_err(|_| invalid("invalid typed namespace"))?;
    let version = reader.text_limit(64)?;
    let name = reader.text_limit(1024)?;
    let description = reader.text_limit(16384)?;
    let category = reader.text_limit(1024)?;
    let count = reader.count(64)?;
    let mut types = Vec::with_capacity(count);
    let mut members = 0usize;
    for _ in 0..count {
        let key = reader.text_limit(64)?;
        let name = reader.text_limit(1024)?;
        let id = derive_type_id(namespace, &key).map_err(|e| invalid(e.to_string()))?;
        let body = match reader.u8()? {
            0 => {
                let count = reader.count(256)?;
                members = members
                    .checked_add(count)
                    .filter(|n| *n <= 4096)
                    .ok_or_else(|| invalid("typed member budget exceeded"))?;
                let mut fields = Vec::with_capacity(count);
                for _ in 0..count {
                    let field = reader.text_limit(64)?;
                    let name = reader.text_limit(1024)?;
                    let ty = read_data(&mut reader)?;
                    let constraints = read_constraints(&mut reader)?;
                    fields.push(StructFieldDeclaration {
                        id: derive_type_field_id(namespace, &key, &field)
                            .map_err(|e| invalid(e.to_string()))?,
                        name,
                        data_type: ty.pin(namespace)?,
                        numeric: ty.numeric(constraints)?,
                    });
                }
                TypeDeclarationKind::Struct { fields }
            }
            1 => {
                let ty = read_data(&mut reader)?;
                let max_items = reader.u32()?;
                let constraints = read_constraints(&mut reader)?;
                TypeDeclarationKind::Array {
                    element: ty.pin(namespace)?,
                    max_items,
                    element_numeric: ty.numeric(constraints)?,
                }
            }
            2 => {
                let count = reader.count(256)?;
                members = members
                    .checked_add(count)
                    .filter(|n| *n <= 4096)
                    .ok_or_else(|| invalid("typed member budget exceeded"))?;
                let mut variants = Vec::with_capacity(count);
                for _ in 0..count {
                    let variant = reader.text_limit(64)?;
                    let name = reader.text_limit(1024)?;
                    variants.push(EnumVariantDeclaration {
                        id: derive_type_variant_id(namespace, &key, &variant)
                            .map_err(|e| invalid(e.to_string()))?,
                        name,
                    });
                }
                TypeDeclarationKind::Enum { variants }
            }
            _ => return Err(invalid("unknown typed declaration kind")),
        };
        types.push(TypeDeclaration { id, name, body });
    }
    let library_id = id.clone();
    let count = reader.count(256)?;
    if count == 0 {
        return Err(invalid("typed guest requires functions"));
    }
    let mut functions = Vec::with_capacity(count);
    let mut entries = Vec::with_capacity(count);
    for entry_key in 0..count {
        let id = reader.text_limit(64)?;
        let version = reader.text_limit(64)?;
        let name = reader.text_limit(1024)?;
        let function_category = if reader.flag()? {
            reader.text_limit(1024)?
        } else {
            category.clone()
        };
        let description = reader.text_limit(16384)?;
        let determinism = match reader.u8()? {
            0 => CallableDeterminism::InputDeterministic,
            1 => CallableDeterminism::Unspecified,
            _ => return Err(invalid("unknown typed determinism")),
        };
        let inputs = read_fields(&mut reader, namespace, false, false)?;
        let parameters = read_fields(&mut reader, namespace, true, false)?
            .into_iter()
            .map(|field| CallableParameterSpec {
                key: field.key,
                name: field.name,
                value_type: field.value_type,
                default: field.default,
                constraints: field.constraints,
            })
            .collect();
        let outputs = read_fields(&mut reader, namespace, false, true)?;
        let count = reader.count(256)?;
        let mut errors = Vec::with_capacity(count);
        for _ in 0..count {
            let key = reader.text_limit(64)?;
            errors.push(CallableErrorSpec {
                code: format!("{}.{}", library_id, key),
                name: reader.text_limit(1024)?,
                description: reader.text_limit(16384)?,
                retryable: false,
            });
        }
        entries.push(GuestEntry {
            function_id: id.clone(),
            entry_key: entry_key as u32,
        });
        functions.push(CallableSpec {
            id,
            version,
            name,
            category: function_category,
            description,
            effect: CallableEffect::Compute,
            call_kind: CallableKind::Task,
            determinism,
            query_epoch: QueryEpoch::None,
            state_model: CallableStateModel::Invocation,
            inputs,
            parameters,
            outputs,
            capabilities: vec![],
            errors,
        });
    }
    if reader.position != bytes.len() {
        return Err(invalid("typed raw trailing bytes"));
    }
    let library = LibrarySpec {
        schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
        schema_version: 1,
        id,
        namespace,
        version,
        name,
        description,
        types,
        functions,
    };
    library
        .validate(Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    Ok(GuestLibraryDescription { library, entries })
}
