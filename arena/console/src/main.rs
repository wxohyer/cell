use std::io::{self, Write};

use cell_console::ConsoleSession;
use cell_core::control::{ControlStatus, Permission, Principal};
use console_demo::ConsoleDemo;

fn main() {
    let mut demo = ConsoleDemo::default();
    let mut session = ConsoleSession::default();
    let principal = Principal::local("terminal", Permission::Admin);
    println!("Cell Runtime Control terminal adapter");
    println!("Type `help`, `describe <name>`, `save <name>`, or `app.exit`.");

    loop {
        let prompt = if demo.show_target() {
            "[local] > "
        } else {
            "> "
        };
        print!("{prompt}");
        let _ = io::stdout().flush();

        let mut line = String::new();
        match io::stdin().read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if trimmed == "clear" {
                    print!("\x1b[2J\x1b[H");
                    continue;
                }
                if trimmed == "history" {
                    for entry in demo.control.history() {
                        println!("{:>4}: {}", entry.sequence, entry.line);
                    }
                    continue;
                }

                let response =
                    session.submit_local(&mut demo.control, principal.clone(), trimmed.to_owned());
                if !response.message.is_empty() {
                    let label = match response.status {
                        ControlStatus::Succeeded => "OK",
                        ControlStatus::Accepted => "WAIT",
                        ControlStatus::Failed => "ERR",
                    };
                    println!("[{label}] {}", response.message);
                }
                if demo.exit_requested() {
                    println!("Bye.");
                    break;
                }
            }
            Err(_) => break,
        }
    }
}
