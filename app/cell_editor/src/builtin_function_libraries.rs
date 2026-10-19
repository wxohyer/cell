//! Editor adapter for the unique shared builtin function registry.
pub(crate) use cell_player::functions::builtin::*;

#[cfg(test)]
mod tests {
    use super::*;
    use cell_blueprint_function::*;
    #[test]
    fn automation_catalog_publishes_the_same_exact_contracts_as_palette_and_runtime() {
        let inventory = crate::automation::schema::bundle();
        let entries = inventory["blueprint_program"]["builtin_function_libraries"]
            .as_array()
            .unwrap();
        assert_eq!(entries.len(), catalog().len());
        for (published, actual) in entries.iter().zip(catalog()) {
            let library: LibrarySpec =
                serde_json::from_value(published["library"].clone()).unwrap();
            let reference: ExactCallableRef =
                serde_json::from_value(published["reference"].clone()).unwrap();
            assert_eq!(&library, actual.library.as_ref());
            assert_eq!(reference, actual.reference);
            assert_eq!(
                contract_digest(&library, &reference.identity.function_id).unwrap(),
                reference.identity.contract_digest
            );
        }
    }
}
