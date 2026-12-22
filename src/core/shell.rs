//! The environment of the user's shell. An app that starts from the Dock or a menu does not have
//! the `PATH` of a terminal, so tools like `gopls` or `gh` would be missing.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;
use std::{env, fs};

/// A shell that asks a question when it starts must not hold up Khana.
const PATIENCE: Duration = Duration::from_secs(5);
/// Start files print what they like, so the variables come after this text.
const MARK: &str = "--khana-environment--";

pub type Vars = HashMap<OsString, OsString>;

/// Asks the shell the first time, which can take a moment.
pub fn vars() -> &'static Vars {
    static VARS: OnceLock<Vars> = OnceLock::new();
    VARS.get_or_init(|| {
        let own: Vars = env::vars_os().collect();
        // A terminal has set everything up already.
        if own.contains_key(OsStr::new("TERM")) {
            return own;
        }
        let shell = own.get(OsStr::new("SHELL")).cloned().unwrap_or("/bin/sh".into());
        ask(&shell).unwrap_or(own)
    })
}

fn ask(shell: &OsStr) -> Option<Vars> {
    let script = format!("printf %s {MARK}; env -0");
    let mut command = Command::new(shell);
    command.args(["-l", "-i", "-c", &script]).stdin(Stdio::null()).stdout(Stdio::piped());
    // In its own group the shell cannot stop Khana for reading from its terminal.
    let mut child = command.stderr(Stdio::null()).process_group(0).spawn().ok()?;
    let mut output = child.stdout.take()?;
    let (sender, answer) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let read = output.read_to_end(&mut text);
        sender.send(read.map(|_| text))
    });
    let text = answer.recv_timeout(PATIENCE);
    let _ = child.kill();
    let _ = child.wait();
    parse(&text.ok()?.ok()?)
}

fn parse(output: &[u8]) -> Option<Vars> {
    let mark = MARK.as_bytes();
    let start = output.windows(mark.len()).rposition(|part| part == mark)? + mark.len();
    let vars = output[start..].split(|byte| *byte == 0).filter_map(|entry| {
        let at = entry.iter().position(|byte| *byte == b'=').filter(|at| *at > 0)?;
        Some((OsString::from_vec(entry[..at].to_vec()), OsString::from_vec(entry[at + 1..].to_vec())))
    });
    Some(vars.collect::<Vars>()).filter(|vars| vars.contains_key(OsStr::new("PATH")))
}

/// Where a program is: first in `folders`, then in the `PATH`, then in the usual places.
pub fn find(program: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let path = vars().get(OsStr::new("PATH")).cloned().unwrap_or_default();
    let home = env::home_dir().unwrap_or_default();
    let usual =
        [home.join("go/bin"), home.join(".cargo/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into()];
    folders
        .iter()
        .cloned()
        .chain(env::split_paths(&path))
        .chain(usual)
        .map(|folder| folder.join(program))
        .find(|file| {
            fs::metadata(file).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

/// A program with the environment of the user's shell.
pub fn command(program: impl AsRef<Path>) -> Command {
    let mut command = Command::new(program.as_ref());
    command.env_clear().envs(vars());
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_before_the_variables_does_not_matter() {
        let output = format!("Welcome!\nA=no\0{MARK}PATH=/a:/b\0TEXT=one\ntwo=3\0EMPTY=\0broken\0");
        let vars = parse(output.as_bytes()).unwrap();
        let get = |name: &str| vars.get(OsStr::new(name)).and_then(|it| it.to_str());
        assert_eq!((get("PATH"), get("TEXT"), get("EMPTY")), (Some("/a:/b"), Some("one\ntwo=3"), Some("")));
        assert_eq!(vars.len(), 3);
        assert!(parse(b"PATH=/a").is_none());
    }

    #[test]
    fn a_real_shell_answers() {
        assert!(ask(OsStr::new("/bin/sh")).is_some());
        assert!(ask(OsStr::new("/no/such/shell")).is_none());
    }

    #[test]
    fn programs_are_found_in_the_given_folders_first() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("sh");
        fs::write(&file, "").unwrap();
        let folders = [folder.path().to_path_buf()];
        assert_ne!(find("sh", &folders), Some(file.clone()), "it is not a program yet");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find("sh", &folders), Some(file));
        assert_eq!(find("no-such-program-anywhere", &[]), None);
    }
}
