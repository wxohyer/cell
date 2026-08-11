use crate::console::Console;

pub type CommandResult = Result<(), String>;

pub trait CommandHandler {
    fn run(&mut self, args: &[&str], ctx: &mut Console) -> CommandResult;
}

type CommandFn = Box<dyn FnMut(&[&str], &mut Console) -> CommandResult>;

struct CommandEntry {
    name: String,
    help: String,
    handler: Option<CommandFn>,
}

pub struct CommandRegistry {
    entries: Vec<CommandEntry>,
}

impl Default for CommandRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
    pub fn register<F>(&mut self, name: &str, help: &str, f: F)
    where
        F: FnMut(&[&str], &mut Console) -> CommandResult + 'static,
    {
        self.entries.push(CommandEntry {
            name: name.to_string(),
            help: help.to_string(),
            handler: Some(Box::new(f)),
        });
    }
    pub fn list_snapshot(&self) -> Vec<(String, String)> {
        self.entries
            .iter()
            .map(|e| (e.name.clone(), e.help.clone()))
            .collect()
    }
    pub fn find_index(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.name == name)
    }
    pub fn take_handler(&mut self, index: usize) -> Option<CommandFn> {
        self.entries.get_mut(index)?.handler.take()
    }
    pub fn put_handler(&mut self, index: usize, handler: CommandFn) {
        if let Some(e) = self.entries.get_mut(index) {
            e.handler = Some(handler);
        }
    }
}
