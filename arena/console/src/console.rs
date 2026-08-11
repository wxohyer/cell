use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::command::{CommandRegistry, CommandResult};
use crate::config::{ConsoleConfig, LogLevel};
use crate::log::LogRecord;
use crate::util::split_args;

pub struct Console {
    pub config: ConsoleConfig,
    pub(crate) registry: CommandRegistry,
    log_level: LogLevel,
    output: VecDeque<LogRecord>,
    pub(crate) command_history: VecDeque<String>,
    pub(crate) show_fps: bool,
    last_frame_instant: Instant,
    fps: f32,
}

impl Console {
    pub fn new(config: ConsoleConfig) -> Self {
        let mut c = Self {
            log_level: config.initial_log_level,
            registry: CommandRegistry::new(),
            output: VecDeque::new(),
            command_history: VecDeque::new(),
            show_fps: false,
            last_frame_instant: Instant::now(),
            fps: 0.0,
            config,
        };
        c.register_builtins();
        c
    }

    pub fn registry_mut(&mut self) -> &mut CommandRegistry {
        &mut self.registry
    }

    fn register_builtins(&mut self) {
        self.registry
            .register("help", "help: list commands", |_, ctx| {
                let items = ctx.registry.list_snapshot();
                let lines: Vec<String> = items
                    .into_iter()
                    .map(|(name, help)| format!("{name:12} - {help}"))
                    .collect();
                for line in lines {
                    ctx.write_line(&line);
                }
                Ok(())
            });

        self.registry
            .register("clear", "clear: clear the screen", |_, ctx| {
                ctx.clear_screen();
                Ok(())
            });

        self.registry
            .register("echo", "echo <text>: print text", |args, ctx| {
                ctx.write_line(&args.join(" "));
                Ok(())
            });

        self.registry.register(
            "loglevel",
            "loglevel <trace|debug|info|warn|error>",
            |args, ctx| {
                if let Some(v) = args.first() {
                    if let Ok(level) = v.parse::<LogLevel>() {
                        ctx.set_log_filter(level);
                        ctx.write_line(&format!("log level set to {}", level.as_str()));
                        Ok(())
                    } else {
                        Err("invalid level".into())
                    }
                } else {
                    ctx.write_line(&format!("current level: {}", ctx.log_level.as_str()));
                    Ok(())
                }
            },
        );

        self.registry.register(
            "history",
            "history [n]: show recent commands",
            |args, ctx| {
                let mut n = 10usize;
                if let Some(a0) = args.first() {
                    if let Ok(v) = a0.parse::<usize>() {
                        n = v;
                    }
                }
                let total = ctx.command_history.len();
                let start = total.saturating_sub(n);
                let lines: Vec<String> = ctx
                    .command_history
                    .iter()
                    .enumerate()
                    .skip(start)
                    .map(|(i, cmd)| format!("{i:>4}: {cmd}"))
                    .collect();
                for l in lines {
                    ctx.write_line(&l);
                }
                Ok(())
            },
        );

        self.registry
            .register("fps", "fps [on|off]: toggle fps in prompt", |args, ctx| {
                if let Some(a0) = args.first() {
                    match a0.to_ascii_lowercase().as_str() {
                        "on" => ctx.show_fps = true,
                        "off" => ctx.show_fps = false,
                        _ => {}
                    }
                } else {
                    ctx.show_fps = !ctx.show_fps;
                }
                ctx.write_line(&format!(
                    "fps display: {}",
                    if ctx.show_fps { "on" } else { "off" }
                ));
                Ok(())
            });
    }

    pub fn execute(&mut self, line: &str) -> CommandResult {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        self.push_history(trimmed.to_string());
        // Parse command and call handler without borrowing registry during call.
        let mut parts = split_args(trimmed);
        if parts.is_empty() {
            return Ok(());
        }
        let name = parts.remove(0);
        let args: Vec<String> = parts;

        if let Some(idx) = self.registry.find_index(&name) {
            // Take handler out, call it, then put back.
            if let Some(mut handler) = self.registry.take_handler(idx) {
                let res = handler(&args.iter().map(|s| s.as_str()).collect::<Vec<_>>(), self);
                self.registry.put_handler(idx, handler);
                if let Err(e) = res.as_ref() {
                    self.log(LogLevel::Error, e);
                }
                return res;
            }
        }
        let e = format!("unknown command: {}", name);
        self.log(LogLevel::Error, &e);
        Err(e)
    }

    pub fn write_line(&mut self, line: &str) {
        self.log(LogLevel::Info, line);
    }

    pub fn log(&mut self, level: LogLevel, msg: &str) {
        if level < self.log_level {
            return;
        }
        let record = LogRecord {
            level,
            time: Instant::now(),
            msg: msg.to_string(),
        };
        // Printing must not depend on retention: a zero-sized history is a
        // valid way to stream logs without keeping them in memory.
        println!("{}", Self::format_record(&record));
        self.output.push_back(record);
        while self.output.len() > self.config.max_history_lines {
            self.output.pop_front();
        }
    }

    pub fn set_log_filter(&mut self, level: LogLevel) {
        self.log_level = level;
    }

    pub fn update_fps(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame_instant);
        self.last_frame_instant = now;
        self.fps = if dt > Duration::from_millis(0) {
            1.0 / (dt.as_secs_f32().max(1.0 / 240.0))
        } else {
            self.fps
        };
    }

    pub fn prompt(&self) -> String {
        if self.show_fps {
            format!("[{} {:.0}fps] > ", self.log_level.as_str(), self.fps)
        } else {
            format!("[{}] > ", self.log_level.as_str())
        }
    }

    pub fn clear_screen(&self) {
        // ANSI clear screen + move cursor home.
        // Works on most terminals (Windows 10+ PowerShell supports ANSI by default).
        print!("\x1b[2J\x1b[H");
    }

    fn push_history(&mut self, cmd: String) {
        if cmd.trim().is_empty() {
            return;
        }
        self.command_history.push_back(cmd);
        while self.command_history.len() > self.config.max_command_history {
            self.command_history.pop_front();
        }
    }

    fn format_record(r: &LogRecord) -> String {
        let lvl = match r.level {
            LogLevel::Trace => "TRC",
            LogLevel::Debug => "DBG",
            LogLevel::Info => "INF",
            LogLevel::Warn => "WRN",
            LogLevel::Error => "ERR",
        };
        format!("[{lvl}] {}", r.msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_history_capacity_streams_without_panicking() {
        let mut console = Console::new(ConsoleConfig {
            max_history_lines: 0,
            ..ConsoleConfig::default()
        });

        console.log(LogLevel::Info, "not retained");

        assert!(console.output.is_empty());
    }
}
