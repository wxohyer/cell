use super::ControlError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParsedLine {
    Get {
        name: String,
    },
    Set {
        name: String,
        value: String,
    },
    Reset {
        name: String,
    },
    Save {
        name: String,
    },
    Describe {
        name: String,
    },
    List {
        prefix: String,
    },
    Dispatch {
        name: String,
        arguments: Vec<String>,
    },
}

pub fn split_args(line: &str) -> Result<Vec<String>, ControlError> {
    let mut arguments = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut started = false;

    for character in line.chars() {
        if escaped {
            current.push(character);
            escaped = false;
            started = true;
            continue;
        }
        if character == '\\' {
            escaped = true;
            started = true;
            continue;
        }
        if let Some(expected) = quote {
            if character == expected {
                quote = None;
            } else {
                current.push(character);
            }
            started = true;
            continue;
        }
        match character {
            '\'' | '"' => {
                quote = Some(character);
                started = true;
            }
            character if character.is_whitespace() => {
                if started {
                    arguments.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            _ => {
                current.push(character);
                started = true;
            }
        }
    }

    if escaped {
        return Err(ControlError::InvalidSyntax(
            "command line ends with an incomplete escape".to_owned(),
        ));
    }
    if quote.is_some() {
        return Err(ControlError::InvalidSyntax(
            "command line contains an unterminated quote".to_owned(),
        ));
    }
    if started {
        arguments.push(current);
    }
    Ok(arguments)
}

pub fn parse_line(line: &str) -> Result<ParsedLine, ControlError> {
    let mut tokens = split_args(line.trim())?;
    if tokens.is_empty() {
        return Err(ControlError::InvalidSyntax(
            "command line is empty".to_owned(),
        ));
    }
    let name = tokens.remove(0);
    match name.as_str() {
        "get" => one_name("get", tokens).map(|name| ParsedLine::Get { name }),
        "set" => {
            if tokens.len() < 2 {
                return Err(ControlError::InvalidSyntax(
                    "usage: set <name> <value>".to_owned(),
                ));
            }
            let name = tokens.remove(0);
            Ok(ParsedLine::Set {
                name,
                value: tokens.join(" "),
            })
        }
        "reset" => one_name("reset", tokens).map(|name| ParsedLine::Reset { name }),
        "save" => one_name("save", tokens).map(|name| ParsedLine::Save { name }),
        "describe" => one_name("describe", tokens).map(|name| ParsedLine::Describe { name }),
        "list" => {
            if tokens.len() > 1 {
                return Err(ControlError::InvalidSyntax(
                    "usage: list [prefix]".to_owned(),
                ));
            }
            Ok(ParsedLine::List {
                prefix: tokens.pop().unwrap_or_default(),
            })
        }
        "help" => {
            if tokens.is_empty() {
                Ok(ParsedLine::List {
                    prefix: String::new(),
                })
            } else {
                let name = one_name("help", tokens)?;
                if let Some(prefix) = name.strip_suffix(".*") {
                    Ok(ParsedLine::List {
                        prefix: format!("{prefix}."),
                    })
                } else {
                    Ok(ParsedLine::Describe { name })
                }
            }
        }
        _ => Ok(ParsedLine::Dispatch {
            name,
            arguments: tokens,
        }),
    }
}

fn one_name(command: &str, mut tokens: Vec<String>) -> Result<String, ControlError> {
    if tokens.len() != 1 {
        return Err(ControlError::InvalidSyntax(format!(
            "usage: {command} <name>"
        )));
    }
    Ok(tokens.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_and_escaped_arguments_are_preserved() {
        assert_eq!(
            split_args("echo \"hello world\" one\\ two ''").unwrap(),
            vec!["echo", "hello world", "one two", ""]
        );
    }

    #[test]
    fn incomplete_input_is_rejected() {
        assert!(split_args("echo \"unfinished").is_err());
        assert!(split_args("echo unfinished\\").is_err());
    }
}
