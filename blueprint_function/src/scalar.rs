use crate::{NodeError, NodeResult, ScalarType, ScalarValue};

mod sealed {
    pub trait Scalar {}
    pub trait Outputs {}
}

/// Only the SDK's scalar whitelist is implementable. Rust aliases inherit the
/// actual type's implementation; spelling a new type name does not grant an ABI.
pub trait BlueprintScalar: sealed::Scalar + Sized {
    const TYPE: ScalarType;
    fn from_value(value: &ScalarValue) -> NodeResult<Self>;
    fn into_value(self) -> NodeResult<ScalarValue>;
}

macro_rules! scalar {
    ($ty:ty, $kind:ident, $variant:ident) => {
        impl sealed::Scalar for $ty {}
        impl BlueprintScalar for $ty {
            const TYPE: ScalarType = ScalarType::$kind;
            fn from_value(value: &ScalarValue) -> NodeResult<Self> {
                match value {
                    ScalarValue::$variant(value) => Ok(value.clone()),
                    _ => Err(NodeError::invalid_input("scalar type mismatch")),
                }
            }
            fn into_value(self) -> NodeResult<ScalarValue> {
                Ok(ScalarValue::$variant(self))
            }
        }
    };
}
scalar!(bool, Boolean, Boolean);
scalar!(i64, Integer, Integer);
scalar!(String, String, String);

impl sealed::Scalar for f64 {}
impl BlueprintScalar for f64 {
    const TYPE: ScalarType = ScalarType::Number;
    fn from_value(value: &ScalarValue) -> NodeResult<Self> {
        match value
            .normalized()
            .map_err(|error| NodeError::invalid_input(error.to_string()))?
        {
            ScalarValue::Number(value) => Ok(value),
            _ => Err(NodeError::invalid_input("number requires a number value")),
        }
    }
    fn into_value(self) -> NodeResult<ScalarValue> {
        ScalarValue::Number(self)
            .normalized()
            .map_err(|error| NodeError::invalid_output(error.to_string()))
    }
}

pub trait BlueprintOutputs: sealed::Outputs + Sized {
    const TYPES: &'static [ScalarType];
    fn types() -> Vec<ScalarType> {
        Self::TYPES.to_vec()
    }
    fn into_values(self) -> NodeResult<Vec<ScalarValue>>;
}

impl<T: BlueprintScalar> sealed::Outputs for T {}
impl<T: BlueprintScalar> BlueprintOutputs for T {
    const TYPES: &'static [ScalarType] = &[T::TYPE];
    fn into_values(self) -> NodeResult<Vec<ScalarValue>> {
        Ok(vec![self.into_value()?])
    }
}
impl sealed::Outputs for () {}
impl BlueprintOutputs for () {
    const TYPES: &'static [ScalarType] = &[];
    fn into_values(self) -> NodeResult<Vec<ScalarValue>> {
        Ok(Vec::new())
    }
}
impl<T: BlueprintOutputs> sealed::Outputs for NodeResult<T> {}
impl<T: BlueprintOutputs> BlueprintOutputs for NodeResult<T> {
    const TYPES: &'static [ScalarType] = T::TYPES;
    fn into_values(self) -> NodeResult<Vec<ScalarValue>> {
        self?.into_values()
    }
}

macro_rules! tuple_outputs {
    ($($ty:ident:$index:tt),+) => {
        impl<$($ty:BlueprintScalar),+> sealed::Outputs for ($($ty,)+) {}
        impl<$($ty:BlueprintScalar),+> BlueprintOutputs for ($($ty,)+) {
            const TYPES: &'static [ScalarType] = &[$($ty::TYPE),+];
            fn into_values(self) -> NodeResult<Vec<ScalarValue>> { Ok(vec![$(self.$index.into_value()?),+]) }
        }
    };
}
tuple_outputs!(A:0);
tuple_outputs!(A:0,B:1);
tuple_outputs!(A:0,B:1,C:2);
tuple_outputs!(A:0,B:1,C:2,D:3);
tuple_outputs!(A:0,B:1,C:2,D:3,E:4);
tuple_outputs!(A:0,B:1,C:2,D:3,E:4,F:5);
tuple_outputs!(A:0,B:1,C:2,D:3,E:4,F:5,G:6);
tuple_outputs!(A:0,B:1,C:2,D:3,E:4,F:5,G:6,H:7);
