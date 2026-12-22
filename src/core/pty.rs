//! A shell in a terminal, without the drawing.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Term};
use alacritty_terminal::tty::{self, Options};
use anyhow::{Context, Result};

/// Lines above the screen to keep. They live in memory, in every open terminal.
const HISTORY: usize = 5_000;

/// Passes what the terminal says on to the window.
#[derive(Clone)]
pub struct Listener(async_channel::Sender<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.0.send_blocking(event);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cells {
    pub columns: usize,
    pub lines: usize,
}

impl Dimensions for Cells {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

impl From<Cells> for WindowSize {
    fn from(cells: Cells) -> WindowSize {
        let number = |count: usize| count.min(u16::MAX.into()) as u16;
        // Only programs that draw pictures ask for the size of a cell.
        WindowSize {
            num_lines: number(cells.lines),
            num_cols: number(cells.columns),
            cell_width: 8,
            cell_height: 20,
        }
    }
}

pub struct Session {
    pub term: Arc<FairMutex<Term<Listener>>>,
    sender: EventLoopSender,
    pub pid: u32,
    size: Cells,
    terminal: File,
}

impl Session {
    /// Starts `shell` in a folder.
    pub fn start(
        folder: &Path,
        shell: &OsStr,
        size: Cells,
        events: async_channel::Sender<Event>,
    ) -> Result<Session> {
        let mut env = HashMap::from([
            ("TERM".to_string(), "xterm-256color".to_string()),
            ("COLORTERM".into(), "truecolor".into()),
            ("TERM_PROGRAM".into(), "Khana".into()),
        ]);
        // An app from the Dock has no language, and without one a shell breaks letters like é.
        if ["LANG", "LC_ALL", "LC_CTYPE"].iter().all(|name| std::env::var_os(name).is_none()) {
            env.insert("LC_CTYPE".into(), if cfg!(target_os = "macos") { "UTF-8" } else { "C.UTF-8" }.into());
        }
        // The login files set the `PATH` on a Mac. Elsewhere the desktop has done that.
        let args = if cfg!(target_os = "macos") { vec!["-l".into()] } else { Vec::new() };
        let options = Options {
            shell: Some(tty::Shell::new(shell.to_string_lossy().into_owned(), args)),
            working_directory: Some(folder.into()),
            drain_on_exit: true,
            env,
        };
        let pty = tty::new(&options, size.into(), 0)
            .with_context(|| format!("{} did not start", shell.to_string_lossy()))?;
        let (pid, terminal) = (pty.child().id(), pty.file().try_clone()?);
        let listener = Listener(events);
        let config = Config { scrolling_history: HISTORY, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let events = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let sender = events.channel();
        events.spawn();
        Ok(Session { term, sender, pid, size, terminal })
    }

    pub fn send(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            // It only fails after the shell has ended, and an event says that.
            let _ = self.sender.send(Msg::Input(bytes));
        }
    }

    pub fn resize(&mut self, size: Cells) {
        if size != self.size {
            self.size = size;
            let _ = self.sender.send(Msg::Resize(size.into()));
            self.term.lock().resize(size);
        }
    }

    /// Whether a program runs in the shell. When none does, the shell itself reads the keys.
    pub fn busy(&self) -> bool {
        // SAFETY: the file is open for as long as `self` lives, and the call changes no memory.
        let group = unsafe { libc::tcgetpgrp(self.terminal.as_raw_fd()) };
        group > 0 && group as u32 != self.pid
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// What is on the screen, without the empty ends of lines.
    pub fn screen(term: &Term<Listener>) -> String {
        let mut lines = vec![String::new(); term.screen_lines()];
        for cell in term.grid().display_iter() {
            lines[cell.point.line.0 as usize].push(cell.c);
        }
        lines.iter().map(|line| line.trim_end()).collect::<Vec<_>>().join("\n").trim_end().to_string()
    }

    pub fn wait(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_shell_answers_in_its_folder_and_ends() {
        let folder = tempfile::tempdir().unwrap();
        let (sender, events) = async_channel::unbounded();
        let size = Cells { columns: 80, lines: 10 };
        let mut session = Session::start(folder.path(), OsStr::new("/bin/sh"), size, sender).unwrap();
        session.send(&b"touch made-here; echo sum=$((40+2)) $TERM\r"[..]);
        wait("the answer", || screen(&session.term.lock()).contains("sum=42 xterm-256color"));
        assert!(folder.path().join("made-here").exists());
        assert!(!session.busy());
        session.resize(Cells { columns: 33, lines: 7 });
        session.send(&b"stty size; sleep 30\r"[..]);
        wait("the new size", || screen(&session.term.lock()).contains("7 33"));
        wait("sleep to be in front", || session.busy());
        // More than once, because the shell loses a Ctrl+C that comes just before it starts the program.
        wait("sleep to end", || {
            let ended = !session.busy();
            if !ended {
                session.send(&b"\x03"[..]);
            }
            ended
        });
        session.send(&b"exit\r"[..]);
        wait("the end", || {
            std::iter::from_fn(|| events.try_recv().ok()).any(|event| matches!(event, Event::ChildExit(_)))
        });
    }

    #[test]
    fn a_shell_that_does_not_exist_is_an_error() {
        let (sender, _events) = async_channel::unbounded();
        let size = Cells { columns: 80, lines: 10 };
        assert!(Session::start(Path::new("/"), OsStr::new("/no/such/shell"), size, sender).is_err());
    }
}
