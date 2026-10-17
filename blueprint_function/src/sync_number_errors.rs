//! Closed source IR for Number Functions with a declared negative-input rejection.
//! The library contract remains the only authority for failure codes and messages.
use crate::{
    CallableSpec, LibrarySpec, NodeError, NodeResult, ScalarValue,
    definition::{SYNC_NUMBER_ERRORS_WASM_PROFILE, validate_wasm_callable_in_library},
    sync_number::SyncNumberProgram,
};

pub const PROFILE: &str = SYNC_NUMBER_ERRORS_WASM_PROFILE;

#[derive(Clone, Debug, PartialEq)]
pub struct SyncNumberFallibleProgram {
    program: SyncNumberProgram,
    reject_negative_code: String,
}

impl SyncNumberFallibleProgram {
    pub fn new(
        program: SyncNumberProgram,
        reject_negative_code: impl Into<String>,
    ) -> NodeResult<Self> {
        let code = reject_negative_code.into();
        // Same ASCII component grammar as the actual LibrarySpec error catalog.
        if code.len() > 193
            || !code.contains('.')
            || code
                .split('.')
                .any(|part| !crate::definition::stable_key_valid(part))
        {
            return Err(NodeError::invalid_contract(
                "invalid declared business error code",
            ));
        }
        Ok(Self {
            program,
            reject_negative_code: code,
        })
    }
    pub fn program(&self) -> &SyncNumberProgram {
        &self.program
    }
    pub fn reject_negative_code(&self) -> &str {
        &self.reject_negative_code
    }

    fn callable<'a>(
        &self,
        library: &'a LibrarySpec,
        function_id: &str,
    ) -> NodeResult<&'a CallableSpec> {
        library
            .validate(Default::default())
            .map_err(NodeError::contract_validation)?;
        let function = library
            .functions
            .iter()
            .find(|function| function.id == function_id)
            .ok_or_else(|| NodeError::invalid_contract("absent Number Function"))?;
        validate_wasm_callable_in_library(library, function, PROFILE)
            .map_err(NodeError::contract_validation)?;
        if !function
            .errors
            .iter()
            .any(|error| error.code == self.reject_negative_code)
        {
            return Err(NodeError::invalid_contract(
                "negative-input code is absent from this Function's catalog",
            ));
        }
        Ok(function)
    }

    /// Zero-based ASCII code order, independent of the author's catalog order.
    pub fn business_error_index(
        &self,
        library: &LibrarySpec,
        function_id: &str,
    ) -> NodeResult<u32> {
        let function = self.callable(library, function_id)?;
        Ok(function
            .errors
            .iter()
            .filter(|error| error.code < self.reject_negative_code)
            .count() as u32)
    }

    /// Direct Rust oracle using the actual validated function and declared message.
    /// No guest string or field crosses the indexed failure ABI.
    pub fn evaluate(
        &self,
        library: &LibrarySpec,
        function_id: &str,
        input: f64,
    ) -> NodeResult<f64> {
        let function = self.callable(library, function_id)?;
        let ScalarValue::Number(input) = function.inputs[0]
            .constraints
            .validate_value(function.inputs[0].value_type, &ScalarValue::Number(input))
            .map_err(|error| NodeError::invalid_input(error.to_string()))?
        else {
            return Err(NodeError::invalid_input("Number input required"));
        };
        if input < 0.0 {
            let error = function
                .errors
                .iter()
                .find(|error| error.code == self.reject_negative_code)
                .expect("validated catalog");
            return Err(NodeError::business(
                error.code.clone(),
                error.description.clone(),
            ));
        }
        let output = self
            .program
            .evaluate(input)
            .map_err(|error| NodeError::invalid_output(error.to_string()))?;
        function.outputs[0]
            .constraints
            .validate_value(function.outputs[0].value_type, &ScalarValue::Number(output))
            .map_err(|error| NodeError::invalid_output(error.to_string()))?;
        Ok(output)
    }
}
