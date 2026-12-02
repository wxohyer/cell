use blueprint as bp;
use blueprint_definition as def;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    hash::Hash,
    sync::Arc,
};

pub(crate) trait Codec: Sized {
    type Data: Serialize + DeserializeOwned;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String>;
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String>;
}
pub(crate) struct EncodeContext<'a> {
    pub catalog: &'a [cell_blueprint_function::LibraryCatalogEntry],
    pub remaining_graphs: usize,
    pub remaining_nodes: usize,
    pub remaining_pins: usize,
    pub calls: Vec<Arc<bp::CompiledLibraryCall>>,
    pub remaining: usize,
    pub depth: usize,
}
impl EncodeContext<'_> {
    pub fn tick(&mut self) -> Result<(), String> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or("program conversion work budget exceeded")?;
        Ok(())
    }
}
pub(crate) struct DecodeContext {
    pub types: bp::TypeTable,
    pub catalog: Vec<cell_blueprint_function::LibraryCatalogEntry>,
    pub allowed_sources: Vec<Arc<bp::LibraryTypeSource>>,
    pub remaining_nodes: usize,
    pub remaining_pins: usize,
    pub calls: Vec<Arc<bp::CompiledLibraryCall>>,
    pub remaining: usize,
    pub depth: usize,
}
impl DecodeContext {
    pub fn tick(&mut self) -> Result<(), String> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or("program conversion work budget exceeded")?;
        Ok(())
    }
}
macro_rules! struct_codec {
    ($runtime:ident, $data:ident, { $($field:ident: $ty:ty,)* }) => {
        #[derive(serde::Serialize, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        pub(crate) struct $data { $(pub $field: <$ty as Codec>::Data,)* }
        impl Codec for $runtime {
            type Data = $data;
            fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
                c.tick()?;
                Ok($data { $($field: self.$field.encode(c)?,)* })
            }
            fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
                c.tick()?;
                Ok(Self { $($field: <$ty>::decode(data.$field, c)?,)* })
            }
        }
    };
}
pub(crate) use struct_codec;
macro_rules! identity {
    ($($ty:ty),* $(,)?) => {$ (
        impl Codec for $ty {
            type Data = Self;
            fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self, String> { c.tick()?; Ok(self.clone()) }
            fn decode(data: Self, c: &mut DecodeContext) -> Result<Self, String> { c.tick()?; Ok(data) }
        }
    )*};
}
identity!(
    bool,
    u8,
    i64,
    u32,
    u64,
    usize,
    cell_id::CellId,
    def::BlueprintNodeId,
    def::BlueprintPinId,
    def::DefinitionId,
    def::GraphId,
    def::EventId,
    def::HandlerId,
    def::ExportId,
    def::PortId,
    def::VariableId,
    def::BindingId,
    def::LocalVariableId,
    def::FieldId,
    def::TypeId,
    def::VariantId,
    def::ImportId,
    def::LibraryImportId,
    def::BehaviorSlotId,
    def::NumericContract,
    def::PublicInterfaceSignature,
    def::QualifiedInterface,
    def::ObjectKind,
    def::ResourceKind,
    def::HostOperation,
    def::HostOperationKind,
    def::FunctionPurity,
    def::CompareMode,
    def::LibraryPackageSource,
    def::function_library::LibraryIdentity,
    def::function_library::LibraryTarget,
    def::function_library::ExactCallableRef,
    def::function_library::LibrarySpec,
    def::LibraryErrorMode,
    def::AuthorValue,
);
impl Codec for String {
    type Data = Self;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self, String> {
        c.tick()?;
        if self.len() > 65536 {
            return Err("program string exceeds budget".into());
        }
        Ok(self.clone())
    }
    fn decode(data: Self, c: &mut DecodeContext) -> Result<Self, String> {
        c.tick()?;
        if data.len() > 65536 {
            return Err("program string exceeds budget".into());
        }
        Ok(data)
    }
}
macro_rules! finite {
    ($ty:ty) => {
        impl Codec for $ty {
            type Data = Self;
            fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self, String> {
                c.tick()?;
                if !self.is_finite() {
                    return Err("non-finite program number".into());
                }
                Ok(*self)
            }
            fn decode(data: Self, c: &mut DecodeContext) -> Result<Self, String> {
                c.tick()?;
                if !data.is_finite() {
                    return Err("non-finite program number".into());
                }
                Ok(data)
            }
        }
    };
}
finite!(f64);
finite!(f32);
impl<T: Codec, const N: usize> Codec for [T; N]
where
    [T::Data; N]: Serialize + DeserializeOwned,
{
    type Data = [T::Data; N];
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        self.iter()
            .map(|x| x.encode(c))
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .map_err(|_| "array length".into())
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        data.into_iter()
            .map(|x| T::decode(x, c))
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .map_err(|_| "array length".into())
    }
}
impl<T: Codec> Codec for Vec<T> {
    type Data = Vec<T::Data>;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        if self.len() > c.remaining {
            return Err("program sequence exceeds work budget".into());
        }
        self.iter().map(|x| x.encode(c)).collect()
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        if data.len() > c.remaining {
            return Err("program sequence exceeds work budget".into());
        }
        data.into_iter().map(|x| T::decode(x, c)).collect()
    }
}
impl<T: Codec> Codec for Option<T> {
    type Data = Option<T::Data>;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        self.as_ref().map(|x| x.encode(c)).transpose()
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        data.map(|x| T::decode(x, c)).transpose()
    }
}
impl<A: Codec, B: Codec> Codec for (A, B) {
    type Data = (A::Data, B::Data);
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        Ok((self.0.encode(c)?, self.1.encode(c)?))
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        Ok((A::decode(data.0, c)?, B::decode(data.1, c)?))
    }
}
impl<A: Codec, B: Codec, C: Codec> Codec for (A, B, C) {
    type Data = (A::Data, B::Data, C::Data);
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        Ok((self.0.encode(c)?, self.1.encode(c)?, self.2.encode(c)?))
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        Ok((
            A::decode(data.0, c)?,
            B::decode(data.1, c)?,
            C::decode(data.2, c)?,
        ))
    }
}
impl<K: Codec + Ord, V: Codec> Codec for BTreeMap<K, V> {
    type Data = Vec<(K::Data, V::Data)>;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        if self.len() > c.remaining {
            return Err("map budget exceeded".into());
        }
        self.iter()
            .map(|(k, v)| Ok((k.encode(c)?, v.encode(c)?)))
            .collect()
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        if data.len() > c.remaining {
            return Err("map budget exceeded".into());
        }
        let mut map = BTreeMap::new();
        for (k, v) in data {
            if map.insert(K::decode(k, c)?, V::decode(v, c)?).is_some() {
                return Err("duplicate program map identity".into());
            }
        }
        Ok(map)
    }
}
impl<K: Codec + Hash + Eq + Ord, V: Codec> Codec for HashMap<K, V> {
    type Data = Vec<(K::Data, V::Data)>;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        if self.len() > c.remaining {
            return Err("map budget exceeded".into());
        }
        let sorted: BTreeMap<_, _> = self.iter().collect();
        sorted
            .into_iter()
            .map(|(k, v)| Ok((k.encode(c)?, v.encode(c)?)))
            .collect()
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        if data.len() > c.remaining {
            return Err("map budget exceeded".into());
        }
        let mut map = HashMap::new();
        for (k, v) in data {
            if map.insert(K::decode(k, c)?, V::decode(v, c)?).is_some() {
                return Err("duplicate program map identity".into());
            }
        }
        Ok(map)
    }
}
impl<T: Codec + Ord> Codec for BTreeSet<T> {
    type Data = Vec<T::Data>;
    fn encode(&self, c: &mut EncodeContext<'_>) -> Result<Self::Data, String> {
        self.iter().map(|x| x.encode(c)).collect()
    }
    fn decode(data: Self::Data, c: &mut DecodeContext) -> Result<Self, String> {
        let mut set = BTreeSet::new();
        for x in data {
            if !set.insert(T::decode(x, c)?) {
                return Err("duplicate program set identity".into());
            }
        }
        Ok(set)
    }
}
