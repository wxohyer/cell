use std::io::{self, Write};

use console::{Console, ConsoleConfig};

fn main() {
    let mut console = Console::new(ConsoleConfig::default());
    println!("Console MVP ready. Type 'help' to list commands.");

    loop {
        console.update_fps();
        print!("{}", console.prompt());
        let _ = io::stdout().flush();

        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) => break, // EOF
            Ok(_) => {
                let trimmed = line.trim_end_matches(&['\n', '\r'][..]).to_string();
                if trimmed.eq_ignore_ascii_case("exit") || trimmed.eq_ignore_ascii_case("quit") {
                    println!("Bye.");
                    break;
                }
                let _ = console.execute(&trimmed);
            }
            Err(_) => break,
        }
    }
}

