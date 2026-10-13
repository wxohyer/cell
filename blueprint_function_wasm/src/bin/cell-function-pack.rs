fn main() {
    match cell_blueprint_function_wasm::cli::run(std::env::args().skip(1)) {
        Ok(report) => print!("{report}"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
