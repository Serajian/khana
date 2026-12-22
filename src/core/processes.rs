//! Finds coding agents and measures what Khana and its helpers use.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process;

use sysinfo::{Pid, Process, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// Command names of agents and what people call them.
const AGENTS: [(&str, &str); 10] = [
    ("claude", "Claude Code"),
    ("codex", "Codex"),
    ("gemini", "Gemini"),
    ("aider", "Aider"),
    ("cursor-agent", "Cursor"),
    ("opencode", "OpenCode"),
    ("copilot", "Copilot"),
    ("amp", "Amp"),
    ("goose", "Goose"),
    ("qwen", "Qwen Code"),
];

/// Memory in bytes, CPU in percent of one core.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub memory: u64,
    pub cpu: f32,
}

/// A program with everything it has started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub load: Load,
    /// The command line of the first program it has started.
    pub runs: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Sample {
    /// Khana itself, without the programs it started.
    pub app: Load,
    /// The programs that were asked for by their process id, as far as they still run.
    pub groups: HashMap<u32, Group>,
    /// The folder and the name of every agent that runs now.
    pub agents: Vec<(PathBuf, &'static str)>,
}

pub struct Monitor {
    /// `None` when the system does not let Khana look at processes.
    system: Option<System>,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor { system: System::new().ok() }
    }
}

impl Monitor {
    /// CPU is measured since the last call.
    pub fn sample(&mut self, groups: &[u32]) -> Sample {
        let once = UpdateKind::OnlyIfNotSet;
        let kind = ProcessRefreshKind::nothing().with_memory().with_cpu().with_cwd(once).with_cmd(once);
        let Some(system) = &mut self.system else {
            return Sample::default();
        };
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        let processes = system.processes();
        let mut children: HashMap<Pid, Vec<Pid>> = HashMap::new();
        for (pid, process) in processes {
            // Linux lists every thread as a process of its own.
            if let Some(parent) = process.parent()
                && process.thread_kind().is_none()
            {
                children.entry(parent).or_default().push(*pid);
            }
        }
        let load = |process: &Process| Load { memory: process.memory(), cpu: process.cpu_usage() };
        let group = |root: Pid| {
            let mut total = load(processes.get(&root)?);
            let mut waiting = children.get(&root).cloned().unwrap_or_default();
            let first = waiting.iter().min().and_then(|pid| processes.get(pid));
            while let Some(pid) = waiting.pop() {
                let Some(process) = processes.get(&pid) else { continue };
                total.memory += load(process).memory;
                total.cpu += load(process).cpu;
                waiting.extend(children.get(&pid).into_iter().flatten());
            }
            let words = |process: &Process| {
                let mut words = process.cmd().iter().map(|word| word.to_string_lossy());
                let program = words.next()?;
                let name = program.rsplit('/').next().unwrap_or_default().to_string();
                Some(words.fold(name, |all, word| all + " " + &word))
            };
            Some(Group { load: total, runs: first.and_then(words) })
        };
        let agents = processes.values().filter(|process| process.thread_kind().is_none());
        let agents = agents.filter_map(|process| {
            let command: Vec<String> =
                process.cmd().iter().take(2).map(|part| part.to_string_lossy().into_owned()).collect();
            Some((process.cwd()?.to_path_buf(), agent(&command)?))
        });
        Sample {
            app: processes.get(&Pid::from_u32(process::id())).map(load).unwrap_or_default(),
            groups: groups.iter().filter_map(|id| Some((*id, group(Pid::from_u32(*id))?))).collect(),
            agents: agents.collect(),
        }
    }
}

/// The agent a command line belongs to.
fn agent(command: &[String]) -> Option<&'static str> {
    let name = |part: &String| {
        let part = part.rsplit('/').next().unwrap_or_default();
        let known = AGENTS.iter().find(|(command, _)| *command == part)?;
        Some(known.1)
    };
    let program = command.first()?;
    let runtime = ["node", "bun", "deno", "python", "python3"].iter().any(|runtime| {
        let program = program.rsplit('/').next().unwrap_or_default();
        program == *runtime || program.strip_prefix("python3.").is_some()
    });
    name(program).or_else(|| if runtime { command.get(1).and_then(name) } else { None })
}

/// The agent that works in `root`, if it is the only one there.
pub fn agent_in(agents: &[(PathBuf, &'static str)], root: &Path) -> Option<&'static str> {
    let mut names = agents.iter().filter(|(folder, _)| folder.starts_with(root)).map(|(_, name)| *name);
    let first = names.next()?;
    names.all(|name| name == first).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn name(command: &str) -> Option<&'static str> {
        agent(&command.split(' ').map(str::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn agents_are_known_by_their_command() {
        assert_eq!(name("claude"), Some("Claude Code"));
        assert_eq!(name("/Users/me/.local/bin/claude --resume"), Some("Claude Code"));
        assert_eq!(name("node /opt/bin/codex exec"), Some("Codex"));
        assert_eq!(name("/usr/bin/python3 /usr/local/bin/aider"), Some("Aider"));
        assert_eq!(name("vim claude"), None);
        assert_eq!(name("node server.js"), None);
        assert_eq!(agent(&[]), None);
    }

    #[test]
    fn a_name_is_only_given_when_it_is_certain() {
        let one = vec![(PathBuf::from("/p/api/web"), "Codex"), (PathBuf::from("/p/api-old"), "Aider")];
        assert_eq!(agent_in(&one, Path::new("/p/api")), Some("Codex"));
        let two = vec![(PathBuf::from("/p/api"), "Codex"), (PathBuf::from("/p/api"), "Claude Code")];
        assert_eq!(agent_in(&two, Path::new("/p/api")), None);
        let same = vec![(PathBuf::from("/p/api"), "Codex"), (PathBuf::from("/p/api"), "Codex")];
        assert_eq!(agent_in(&same, Path::new("/p/api")), Some("Codex"));
    }

    #[test]
    fn a_group_counts_its_children() {
        let mut child = Command::new("sh").args(["-c", "sleep 20 & wait"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let mut monitor = Monitor::default();
        let sample = monitor.sample(&[child.id(), 0]);
        let alone = monitor.system.as_ref().unwrap().process(Pid::from_u32(child.id())).unwrap().memory();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(sample.app.memory > 1_000_000);
        let group = &sample.groups[&child.id()];
        assert!(group.load.memory > alone, "{sample:?}");
        assert_eq!(group.runs.as_deref(), Some("sleep 20"));
        assert_eq!(sample.groups.get(&0), None);
    }
}
