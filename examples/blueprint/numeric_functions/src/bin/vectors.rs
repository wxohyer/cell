fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!(
        "{}",
        serde_json::to_string_pretty(&cell_function_numeric_fixture::probe_vectors()?)?
    );
    Ok(())
}
