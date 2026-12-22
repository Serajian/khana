//! Reads a repository by running git.
//!
//! Khana never touches the user's index or object folder while reading. It
//! stages the working tree into a private index instead, so new files,
//! renames and ignored files behave exactly as they do in git.

use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::shell;

/// What the working tree is compared with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    #[default]
    Commit,
    Main,
    Agent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Modified,
    Added,
    Deleted,
    Renamed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    /// The old path of a renamed file.
    pub from: Option<String>,
    pub status: Status,
    /// Object ids of both sides.
    pub old: Option<String>,
    pub new: Option<String>,
    pub added: usize,
    pub removed: usize,
    pub kind: Kind,
    /// Whether the file can be started as a program.
    #[serde(default)]
    pub program: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Text,
    /// A symbolic link, a binary file or one that Git LFS keeps: it changes as a whole.
    Whole,
    Submodule,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// The branch name, or a short commit id when no branch is checked out.
    pub head: String,
    pub files: Vec<String>,
    pub changes: Vec<Change>,
    /// Files that differ from the last commit, whatever the base is.
    pub pending: usize,
    /// Ignored folders and files, relative to the project.
    pub ignored: Vec<String>,
    /// `false` when the chosen base does not exist here.
    pub has_base: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub current: bool,
    pub time: i64,
    /// Commits only this branch has, and only the main branch has. `None` without a main branch.
    pub ahead_behind: Option<(usize, usize)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    /// `You` for the user's own.
    pub author: String,
    pub time: i64,
    pub subject: String,
}

#[derive(Clone, Debug)]
pub struct Repo {
    root: PathBuf,
    /// The place of `root` inside the repository, empty or ending in a slash.
    prefix: String,
    git_dir: PathBuf,
    common_dir: PathBuf,
    private: PathBuf,
    /// Whether git runs other programs to read and write files, as Git LFS does.
    filters: bool,
    /// One scan or snapshot at a time: they share the private index.
    busy: Arc<Mutex<()>>,
}

impl Repo {
    /// `private` is a folder Khana owns. `None` means `root` is not inside a
    /// git repository.
    pub fn open(root: &Path, private: &Path) -> Result<Option<Repo>> {
        let output = git(root)
            .env("LC_ALL", "C")
            .args(["rev-parse", "--path-format=absolute", "--absolute-git-dir"])
            .args(["--git-common-dir", "--show-prefix", "--is-inside-work-tree"])
            .output()
            .context("git could not be started")?;
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            if error.contains("not a git repository") {
                return Ok(None);
            }
            bail!("{}", error.trim());
        }
        let text = String::from_utf8(output.stdout)?;
        let mut lines = text.lines();
        let mut next = || lines.next().unwrap_or_default();
        let (git_dir, common_dir, prefix) = (next().into(), next().into(), next().to_string());
        if next() != "true" {
            return Ok(None);
        }
        let repo = Repo {
            root: root.to_path_buf(),
            prefix,
            git_dir,
            common_dir,
            private: private.to_path_buf(),
            filters: git(root).args(["config", "--get-regexp", r"^filter\."]).output()?.status.success(),
            busy: Arc::default(),
        };
        // Every edit leaves an object behind. Without a snapshot to keep, a
        // new session starts clean.
        if !repo.has_snapshots() {
            repo.clear_private()?;
        }
        Ok(Some(repo))
    }

    /// Whether snapshots of an earlier session are still there.
    pub fn has_snapshots(&self) -> bool {
        self.snapshot_file().exists()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The folders whose files say that the branch or the index moved.
    pub fn git_dirs(&self) -> [&Path; 2] {
        [&self.git_dir, &self.common_dir]
    }

    pub fn scan(&self, base: Base) -> Result<Scan> {
        let _busy = self.busy.lock().unwrap_or_else(|error| error.into_inner());
        self.stage()?;
        let last_commit = self.last_commit()?;
        let chosen = self.base_tree(base, &last_commit);
        let head = match self.text(&["symbolic-ref", "--short", "-q", "HEAD"]) {
            Ok(branch) => branch,
            Err(_) => self.text(&["rev-parse", "--short", "HEAD"])?,
        };
        let has_base = chosen.is_some();
        let tree = chosen.unwrap_or_else(|| last_commit.clone());
        let compare = |tree: &str| {
            let output = self.run(self.private().args(["diff-index", "--cached"]).args(DIFF).arg(tree))?;
            self.without_text(parse_diff(&output)?)
        };
        let changes = compare(&tree)?;
        let pending = if tree == last_commit { changes.len() } else { compare(&last_commit)?.len() };
        let list = |args: &[&str]| -> Result<Vec<String>> {
            let output = self.run(self.private().args(["ls-files", "-z"]).args(args))?;
            Ok(fields(&output).map(|path| String::from_utf8_lossy(path).into_owned()).collect())
        };
        Ok(Scan {
            head,
            files: list(&[])?,
            changes,
            pending,
            ignored: list(&["-o", "-i", "--exclude-standard", "--directory"])?,
            has_base,
        })
    }

    /// Puts a whole file back to its old side. Returns a snapshot to undo it.
    pub fn take_back(&self, base: Base, change: &Change) -> Result<String> {
        if change.kind == Kind::Submodule {
            bail!("A submodule can only be changed with git");
        }
        let _busy = self.busy.lock().unwrap_or_else(|error| error.into_inner());
        self.stage()?;
        let old_path = change.from.as_ref().unwrap_or(&change.path);
        let old_path_is_free = change.from.is_none() || self.staged(old_path).is_none();
        if self.staged(&change.path) != change.new || !old_path_is_free {
            bail!("{} {CHANGED}", change.path);
        }
        let snapshot = String::from_utf8(self.run(self.private().arg("write-tree"))?)?.trim().to_string();
        let last_commit = self.last_commit()?;
        let tree = self.base_tree(base, &last_commit).unwrap_or(last_commit);
        let (now, before) =
            (change.new.as_ref().map(|_| &*change.path), change.old.as_ref().map(|_| &**old_path));
        self.swap(now, before, &tree).inspect_err(|_| {
            // Git takes a file away before it knows that it can write the other one.
            if now.is_some_and(|path| fs::symlink_metadata(self.root.join(path)).is_err()) {
                let _ = self.write_from(&snapshot, &change.path);
            }
        })?;
        Ok(snapshot)
    }

    /// Undoes [`Repo::take_back`], unless the file changed since.
    pub fn bring_back(&self, snapshot: &str, change: &Change) -> Result<()> {
        let _busy = self.busy.lock().unwrap_or_else(|error| error.into_inner());
        self.stage()?;
        let old_path = change.from.as_ref().unwrap_or(&change.path);
        let new_path_is_free = change.from.is_none() || self.staged(&change.path).is_none();
        if self.staged(old_path) != change.old || !new_path_is_free {
            bail!("{old_path} {CHANGED}");
        }
        let (now, before) =
            (change.old.as_ref().map(|_| &**old_path), change.new.as_ref().map(|_| &*change.path));
        self.swap(now, before, snapshot)
    }

    /// Takes the file `now` away and writes `then` from a tree. Both can be the same file.
    fn swap(&self, now: Option<&str>, then: Option<&str>, tree: &str) -> Result<()> {
        if let Some(then) = then {
            // Git would clear away what is there, with all that is in it. On most Macs that can be
            // `now` itself: `Logo.png` and `logo.png` are one file.
            if now != Some(then) && look(&self.root, then)?.is_some() {
                bail!("There is something at {then} already. Move it away first.");
            }
            self.write_from(tree, then)?;
        }
        match now.filter(|_| now != then) {
            Some(now) => Ok(remove_if_there(&self.root.join(now))?),
            None => Ok(()),
        }
    }

    /// The object id of a file in the private index.
    fn staged(&self, path: &str) -> Option<String> {
        let name = format!(":{}{path}", self.prefix);
        let id = self.run(self.private().args(["rev-parse", "--verify", "-q", &name])).ok()?;
        Some(String::from_utf8_lossy(&id).trim().to_string())
    }

    fn write_from(&self, tree: &str, path: &str) -> Result<()> {
        let source = format!("--source={tree}");
        let mut command = self.private();
        command.env_remove("GIT_LFS_SKIP_SMUDGE");
        self.run(command.args(["restore", &source, "--worktree", "--", path]))?;
        Ok(())
    }

    /// Remembers the working tree as it is now, for [`Base::Agent`].
    pub fn count_from_now(&self) -> Result<()> {
        let _busy = self.busy.lock().unwrap_or_else(|error| error.into_inner());
        self.clear_private()?;
        self.stage()?;
        let tree = self.run(self.private().arg("write-tree"))?;
        fs::write(self.snapshot_file(), String::from_utf8_lossy(&tree).trim())?;
        Ok(())
    }

    /// The content of an object, with the line endings it has on disk.
    pub fn blob(&self, id: &str, path: &str) -> Result<Vec<u8>> {
        let path = format!("--path={}{path}", self.prefix);
        self.run(self.private().args(["cat-file", "--filters", &path, id]))
    }

    pub fn commit(&self, message: &str) -> Result<()> {
        let conflicts = self.run(git(&self.root).args(["diff", "--name-only", "--diff-filter=U", "-z"]))?;
        if let Some(path) = fields(&conflicts).next() {
            let path = String::from_utf8_lossy(path);
            bail!("{path} has a merge conflict. Resolve it and add it with git first.");
        }
        let index = self.git_dir.join("index");
        let staged = fs::metadata(&index).and_then(|meta| Ok((fs::read(&index)?, meta.modified()?))).ok();
        let run = |args: &[&str]| {
            let mut command = git(&self.root);
            command.args(args);
            // Hooks, filters and signing need what the user's shell has set up.
            use_shell(&mut command);
            self.run(&mut command)
        };
        // Other folders of the repository may have staged work of their own.
        let only_here: &[&str] = if self.prefix.is_empty() { &[] } else { &["--", "."] };
        let done = run(&["add", "-A", "--", "."])
            .and_then(|_| run(&[&["commit", "-q", "-m", message], only_here].concat()));
        if let (Err(_), Some((staged, time))) = (&done, staged) {
            // What the user had staged before is staged again. The lock keeps other programs away.
            let lock = self.git_dir.join("index.lock");
            let back = File::create_new(&lock).and_then(|mut file| {
                file.write_all(&staged)?;
                file.set_modified(time)
            });
            if let Err(error) = back.and_then(|()| fs::rename(&lock, &index)) {
                eprintln!("khana: the index could not be put back: {error}");
            }
        }
        done.map(drop)
    }

    /// Local branches, the current one first, then by date. Ahead and behind
    /// count from the main branch.
    pub fn branches(&self) -> Result<Vec<Branch>> {
        let format = "--format=%(refname:short)%00%(HEAD)%00%(committerdate:unix)";
        let list =
            self.text(&["for-each-ref", "--sort=-committerdate", "--count=100", format, "refs/heads"])?;
        let main = self.main_ref();
        let mut branches = Vec::new();
        for line in list.lines() {
            let mut parts = line.split('\0');
            let mut next = || parts.next().unwrap_or_default();
            let (name, current, time) = (next().to_string(), next() == "*", next().parse()?);
            let range = main.as_ref().map(|main| format!("{main}...refs/heads/{name}"));
            let counts =
                range.and_then(|range| self.text(&["rev-list", "--left-right", "--count", &range]).ok());
            let ahead_behind = counts.and_then(|counts| {
                let (behind, ahead) = counts.split_once('\t')?;
                Some((ahead.parse().ok()?, behind.parse().ok()?))
            });
            branches.push(Branch { name, current, time, ahead_behind });
        }
        branches.sort_by_key(|branch| !branch.current);
        Ok(branches)
    }

    pub fn log(&self, count: usize) -> Result<Vec<Commit>> {
        if self.text(&["rev-parse", "--verify", "-q", "HEAD"]).is_err() {
            return Ok(Vec::new());
        }
        let count = format!("-{count}");
        let me = self.text(&["config", "user.email"]).unwrap_or_default();
        let output = self.run(git(&self.root).args([
            "-c",
            "log.showSignature=false",
            "log",
            &count,
            "-z",
            "--format=%H%x1f%ae%x1f%an%x1f%ct%x1f%s",
            "--",
            ".",
        ]))?;
        fields(&output)
            .map(|record| {
                let record = String::from_utf8_lossy(record);
                let mut parts = record.splitn(5, '\x1f').map(str::to_string);
                let mut next = || parts.next().unwrap_or_default();
                let (id, email, name) = (next(), next(), next());
                let author = if !me.is_empty() && email == me { "You".into() } else { name };
                Ok(Commit { id, author, time: next().parse()?, subject: next() })
            })
            .collect()
    }

    /// The files between two trees. Without `from`, what `to` itself changed.
    pub fn between(&self, from: Option<&str>, to: &str) -> Result<Vec<Change>> {
        let from = match from {
            Some(from) => from.to_string(),
            None => match self.text(&["rev-parse", "--verify", "-q", &format!("{to}^")]) {
                Ok(parent) => parent,
                Err(_) => self.empty_tree()?,
            },
        };
        let output = self.run(self.private().args(["diff-tree", "-r"]).args(DIFF).args([&from, to]))?;
        self.without_text(parse_diff(&output)?)
    }

    /// Git LFS keeps only a note in the repository, which says nothing about the content.
    fn without_text(&self, mut changes: Vec<Change>) -> Result<Vec<Change>> {
        if !self.filters || changes.is_empty() {
            return Ok(changes);
        }
        let paths = changes.iter().map(|change| change.path.as_str());
        let output = self.run(self.private().args(["check-attr", "-z", "filter", "--"]).args(paths))?;
        // For each file its path, the attribute and the value.
        let values = output.split(|byte| *byte == 0).skip(2).step_by(3);
        for (change, _) in
            changes.iter_mut().zip(values).filter(|it| it.0.kind == Kind::Text && it.1 == b"lfs")
        {
            (change.kind, change.added, change.removed) = (Kind::Whole, 0, 0);
        }
        Ok(changes)
    }

    /// The addresses this repository gets its commits from.
    pub fn remotes(&self) -> Result<Vec<String>> {
        let list = self.text(&["remote", "-v"])?;
        let url = |line: &str| Some(line.split_once('\t')?.1.split_once(" (fetch)")?.0.to_string());
        let mut urls = Vec::new();
        for url in list.lines().filter_map(url) {
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
        Ok(urls)
    }

    /// What `head` on a server changes since it left the branch `into`, and all branches it could be
    /// compared with. The commits go to Khana's own folder, so nothing in the user's repository moves.
    pub fn incoming(&self, url: &str, head: &str, into: &str) -> Result<(Vec<Change>, Vec<String>)> {
        const BRANCHES: &str = "refs/heads/";
        let branch = format!("{BRANCHES}{into}");
        let server = |args: &[&str], what: &str| {
            let mut command = self.private();
            use_shell(&mut command);
            // Reading must not wait for an answer nobody can give.
            command.env("GIT_TERMINAL_PROMPT", "0").args(args).args([url, head, what]);
            self.run(&mut command)
        };
        let list = String::from_utf8_lossy(&server(&["ls-remote"], "refs/heads/*")?).into_owned();
        let names = || list.lines().filter_map(|line| line.split_once('\t'));
        let id = |name: &str| {
            let line = names().find(|line| line.1 == name);
            line.map(|line| line.0.to_string()).with_context(|| format!("{url} has no {name}"))
        };
        let (head_id, into_id) = (id(head)?, id(&branch)?);
        let here =
            |id: &str| self.run(self.private().args(["cat-file", "-e", &format!("{id}^{{commit}}")])).is_ok();
        if !here(&head_id) || !here(&into_id) {
            let fetch = [
                "fetch",
                "-q",
                "--no-tags",
                "--no-prune",
                "--no-auto-gc",
                "--no-write-fetch-head",
                "--no-recurse-submodules",
                "--refmap=",
            ];
            server(&fetch, &branch)?;
        }
        let Ok(base) = self.run(self.private().args(["merge-base", &into_id, &head_id])) else {
            bail!("It has no commit in common with {into}.");
        };
        let changes = self.between(Some(String::from_utf8_lossy(&base).trim()), &head_id)?;
        let branches = names().filter_map(|line| line.1.strip_prefix(BRANCHES)).map(String::from);
        Ok((changes, branches.collect()))
    }

    /// Brings the private index up to date with the working tree.
    fn stage(&self) -> Result<()> {
        fs::create_dir_all(&self.private)?;
        // Left behind when Khana was closed in the middle of a scan.
        remove_if_there(&self.private.join("index.lock"))?;
        // Starting from the user's index keeps files that are tracked although
        // they are ignored, and saves hashing everything again.
        let theirs = self.git_dir.join("index");
        let (stamp, time) = match fs::metadata(&theirs) {
            Ok(meta) => (format!("{:?} {}", meta.modified()?, meta.len()), Some(meta.modified()?)),
            Err(_) => (String::new(), None),
        };
        let stamp_file = self.private.join("stamp");
        if fs::read_to_string(&stamp_file).ok().as_ref() != Some(&stamp) {
            let ours = self.private.join("index");
            if let Some(time) = time {
                fs::copy(&theirs, &ours)?;
                // Git looks inside every file that is as new as the index. A newer copy would hide
                // an edit from the moment of the last commit.
                File::options().write(true).open(&ours)?.set_modified(time)?;
            } else {
                remove_if_there(&ours)?;
            }
            fs::write(&stamp_file, &stamp)?;
        }
        // A file nobody can read must not hide all the others: then git ends with 1. With any other
        // number it has changed nothing, and the old list must not be taken for a new one.
        let output = self.private().args(["add", "-A", "--ignore-errors", "--", "."]).output()?;
        if !matches!(output.status.code(), Some(0 | 1)) || !self.private.join("index").exists() {
            bail!("{}", String::from_utf8_lossy(&output.stderr).trim());
        }
        Ok(())
    }

    fn base_tree(&self, base: Base, last_commit: &str) -> Option<String> {
        match base {
            Base::Commit => Some(last_commit.to_string()),
            Base::Main => self.main_ref().and_then(|main| self.text(&["merge-base", "HEAD", &main]).ok()),
            Base::Agent => fs::read_to_string(self.snapshot_file()).ok(),
        }
    }

    fn last_commit(&self) -> Result<String> {
        self.text(&["rev-parse", "--verify", "-q", "HEAD"]).or_else(|_| self.empty_tree())
    }

    fn empty_tree(&self) -> Result<String> {
        self.text(&["hash-object", "-t", "tree", "/dev/null"])
    }

    fn main_ref(&self) -> Option<String> {
        let names =
            ["origin/HEAD", "origin/main", "origin/master"].map(|name| format!("refs/remotes/{name}"));
        let local = ["main", "master"].map(|name| format!("refs/heads/{name}"));
        (names.into_iter().chain(local))
            .find(|name| self.text(&["rev-parse", "--verify", "-q", name]).is_ok())
    }

    fn snapshot_file(&self) -> PathBuf {
        self.private.join("agent")
    }

    fn clear_private(&self) -> Result<()> {
        remove_if_there(&self.private.join("index"))?;
        remove_if_there(&self.private.join("stamp"))?;
        match fs::remove_dir_all(self.private.join("objects")) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// Git with Khana's own index and object folder. It still finds the
    /// objects of the repository, but writes none there.
    fn private(&self) -> Command {
        let objects = self.common_dir.join("objects");
        let objects = objects.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
        // Without the folder git says that there is no repository.
        let _ = fs::create_dir_all(self.private.join("objects"));
        let mut command = git(&self.root);
        command
            .env("GIT_INDEX_FILE", self.private.join("index"))
            .env("GIT_OBJECT_DIRECTORY", self.private.join("objects"))
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", OsString::from(format!("\"{objects}\"")))
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .env("GIT_LITERAL_PATHSPECS", "1")
            .args(["-c", "core.splitIndex=false", "-c", "core.fsmonitor=false"])
            .args(["-c", "core.safecrlf=false", "-c", "advice.addEmbeddedRepo=false"]);
        if self.filters {
            use_shell(&mut command);
        }
        command
    }

    fn run(&self, command: &mut Command) -> Result<Vec<u8>> {
        let output = command.output().context("git could not be started")?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let error = String::from_utf8_lossy(&output.stderr);
        let error = if error.trim().is_empty() { String::from_utf8_lossy(&output.stdout) } else { error };
        bail!("{}", error.trim())
    }

    fn text(&self, args: &[&str]) -> Result<String> {
        let output = self.run(git(&self.root).args(args))?;
        Ok(String::from_utf8_lossy(&output).trim_end().to_string())
    }
}

/// Follows a file name.
pub const CHANGED: &str = "changed in the meantime. Look at it again first.";

const DIFF: [&str; 7] = ["-M", "--raw", "--numstat", "-z", "--no-abbrev", "--no-ext-diff", "--relative"];

/// Variables that would lead git to another repository.
const OTHER_REPO: [&str; 3] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"];

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null());
    for name in OTHER_REPO {
        command.env_remove(name);
    }
    command
}

/// Gives a command the environment of the user's shell, without what it has set itself.
fn use_shell(command: &mut Command) {
    let set: Vec<OsString> = command.get_envs().map(|(name, _)| name.to_os_string()).collect();
    command.envs(shell::vars().iter().filter(|(name, _)| !set.contains(name)));
}

/// What is at `path` in a project. A link on the way there is not followed: it leads somewhere else.
pub(super) fn look(root: &Path, path: &str) -> Result<Option<Metadata>> {
    let mut place = root.to_path_buf();
    let mut parts = Path::new(path).components().peekable();
    while let Some(part) = parts.next() {
        place.push(part);
        match fs::symlink_metadata(&place) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Ok(found) if parts.peek().is_none() => return Ok(Some(found)),
            Ok(found) if found.is_dir() => {}
            Ok(_) => bail!("{} is not a folder any more", place.display()),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(None)
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn fields(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output.split(|byte| *byte == 0).filter(|field| !field.is_empty())
}

/// Reads `--raw --numstat -z`: first every file with its ids, then the line
/// counts in the same order.
fn parse_diff(output: &[u8]) -> Result<Vec<Change>> {
    let mut parts = output.split(|byte| *byte == 0).map(String::from_utf8_lossy);
    let mut changes: Vec<Change> = Vec::new();
    let mut counted = 0;
    while let Some(part) = parts.next() {
        let mut path = || parts.next().map(|path| path.into_owned()).context("git output ended early");
        if let Some(raw) = part.strip_prefix(':') {
            let raw: Vec<&str> = raw.split(' ').collect();
            let [old_mode, new_mode, old, new, status] = raw[..] else {
                bail!("unexpected git output: {part}");
            };
            let first = path()?;
            let (status, from, path) = match status.as_bytes().first() {
                Some(b'A') => (Status::Added, None, first),
                Some(b'D') => (Status::Deleted, None, first),
                Some(b'R') => (Status::Renamed, Some(first), path()?),
                _ => (Status::Modified, None, first),
            };
            let id = |id: &str| id.bytes().any(|byte| byte != b'0').then(|| id.to_string());
            let kind = match (old_mode, new_mode) {
                ("160000", _) | (_, "160000") => Kind::Submodule,
                ("120000", _) | (_, "120000") => Kind::Whole,
                _ => Kind::Text,
            };
            changes.push(Change {
                path,
                from,
                status,
                old: id(old),
                new: id(new),
                added: 0,
                removed: 0,
                kind,
                program: [old_mode, new_mode].contains(&"100755"),
            });
        } else if !part.is_empty() {
            let mut counts = part.splitn(3, '\t');
            let (added, removed) = (counts.next().unwrap_or("-"), counts.next().unwrap_or("-"));
            let change = changes.get_mut(counted).context("git counted more files than it listed")?;
            counted += 1;
            if added == "-" && change.kind == Kind::Text {
                change.kind = Kind::Whole;
            }
            change.added = added.parse().unwrap_or(0);
            change.removed = removed.parse().unwrap_or(0);
            if counts.next() == Some("") {
                path()?;
                path()?;
            }
        }
    }
    Ok(changes)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use tempfile::TempDir;

    pub struct Fixture {
        pub dir: TempDir,
        pub private: TempDir,
    }

    impl Fixture {
        pub fn empty() -> Self {
            let fixture =
                Fixture { dir: tempfile::tempdir().unwrap(), private: tempfile::tempdir().unwrap() };
            fixture.git(&["init", "-q", "-b", "main"]);
            fixture.git(&["config", "user.name", "Test"]);
            fixture.git(&["config", "user.email", "test@example.com"]);
            fixture.git(&["config", "commit.gpgsign", "false"]);
            fixture
        }

        pub fn with(files: &[(&str, &str)]) -> Self {
            let fixture = Self::empty();
            for (path, text) in files {
                fixture.write(path, text);
            }
            fixture.commit("First");
            fixture
        }

        pub fn git(&self, args: &[&str]) -> String {
            let output = Command::new("git").current_dir(self.dir.path()).args(args).output().unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
            String::from_utf8_lossy(&output.stdout).trim().to_string()
        }

        pub fn write(&self, path: &str, text: impl AsRef<[u8]>) {
            let path = self.dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        pub fn remove(&self, path: &str) {
            fs::remove_file(self.dir.path().join(path)).unwrap();
        }

        pub fn commit(&self, message: &str) {
            self.git(&["add", "-A"]);
            self.git(&["commit", "-q", "-m", message]);
        }

        pub fn repo(&self) -> Repo {
            Repo::open(self.dir.path(), self.private.path()).unwrap().unwrap()
        }

        fn letters(&self, base: Base) -> Vec<String> {
            let scan = self.repo().scan(base).unwrap();
            scan.changes.iter().map(|c| format!("{:?} {}", c.status, c.path)).collect()
        }
    }

    #[test]
    fn a_plain_folder_is_not_a_repository() {
        let (dir, private) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        assert!(Repo::open(dir.path(), private.path()).unwrap().is_none());
    }

    #[test]
    fn scan_lists_every_kind_of_change() {
        let long = "one\ntwo\nthree\nfour\nfive\nsix\n";
        let fixture = Fixture::with(&[("a.txt", "a\n"), ("b.txt", "b\n"), ("old.txt", long)]);
        fixture.write("a.txt", "A\nnew\n");
        fixture.remove("b.txt");
        fixture.write("dir/c.txt", "c\n");
        fs::rename(fixture.dir.path().join("old.txt"), fixture.dir.path().join("new.txt")).unwrap();

        let scan = fixture.repo().scan(Base::Commit).unwrap();
        let found: Vec<_> = scan
            .changes
            .iter()
            .map(|c| (c.path.as_str(), c.status, c.from.as_deref(), c.added, c.removed))
            .collect();
        assert_eq!(
            found,
            [
                ("a.txt", Status::Modified, None, 2, 1),
                ("b.txt", Status::Deleted, None, 0, 1),
                ("dir/c.txt", Status::Added, None, 1, 0),
                ("new.txt", Status::Renamed, Some("old.txt"), 0, 0),
            ]
        );
        assert_eq!(scan.head, "main");
        assert_eq!(scan.pending, 4);
        assert_eq!(scan.files, ["a.txt", "dir/c.txt", "new.txt"]);
        assert!(scan.has_base);
    }

    #[test]
    fn scan_leaves_the_repository_untouched() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        fixture.write("a.txt", "b\n");
        fixture.write("new.txt", "n\n");
        let state = |f: &Fixture| {
            (
                f.git(&["status", "--porcelain"]),
                f.git(&["count-objects"]),
                fs::read(f.dir.path().join(".git/index")).unwrap(),
            )
        };
        let before = state(&fixture);
        fixture.repo().scan(Base::Commit).unwrap();
        assert_eq!(state(&fixture), before);
    }

    #[test]
    fn scan_follows_edits_made_after_the_first_scan() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        let repo = fixture.repo();
        assert!(repo.scan(Base::Commit).unwrap().changes.is_empty());
        fixture.write("a.txt", "longer than before\n");
        assert_eq!(repo.scan(Base::Commit).unwrap().changes.len(), 1);
        fixture.commit("Second");
        assert!(repo.scan(Base::Commit).unwrap().changes.is_empty());
    }

    #[test]
    fn scan_works_before_the_first_commit() {
        let fixture = Fixture::empty();
        fixture.write("a.txt", "a\n");
        assert_eq!(fixture.letters(Base::Commit), ["Added a.txt"]);
        assert_eq!(fixture.repo().scan(Base::Main).unwrap().head, "main");
    }

    #[test]
    fn scan_names_a_detached_head_by_its_commit() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        fixture.git(&["checkout", "-q", "--detach"]);
        let head = fixture.repo().scan(Base::Commit).unwrap().head;
        assert!(fixture.git(&["rev-parse", "HEAD"]).starts_with(&head) && head.len() >= 7);
    }

    #[test]
    fn scan_keeps_unusual_file_names() {
        let fixture = Fixture::with(&[("keep.txt", "k\n")]);
        let names = ["a b.txt", "q\"uote.txt", "tab\there.txt", "فایل.txt", "new\nline.txt"];
        for name in names {
            fixture.write(name, "x\n");
        }
        let scan = fixture.repo().scan(Base::Commit).unwrap();
        let mut found: Vec<_> = scan.changes.iter().map(|c| c.path.as_str()).collect();
        found.sort();
        let mut names = names.to_vec();
        names.sort();
        assert_eq!(found, names);
    }

    #[test]
    fn scan_skips_ignored_files_and_names_their_folders() {
        let fixture = Fixture::with(&[(".gitignore", "target/\n*.log\n"), ("a.txt", "a\n")]);
        fixture.write("target/debug/x.o", "x");
        fixture.write("run.log", "x");
        let scan = fixture.repo().scan(Base::Commit).unwrap();
        assert!(scan.changes.is_empty());
        assert_eq!(scan.ignored, ["run.log", "target/"]);
    }

    #[test]
    fn scan_sees_an_ignored_file_that_was_committed_by_force() {
        let fixture = Fixture::with(&[(".gitignore", "*.log\n")]);
        let repo = fixture.repo();
        repo.scan(Base::Commit).unwrap();
        fixture.write("kept.log", "x\n");
        fixture.git(&["add", "-f", "kept.log"]);
        fixture.git(&["commit", "-q", "-m", "Keep it"]);
        assert!(repo.scan(Base::Commit).unwrap().changes.is_empty());
    }

    #[test]
    fn scan_marks_binary_files_as_whole() {
        let fixture = Fixture::with(&[("a.bin", "a\0b")]);
        fixture.write("a.bin", b"a\0c");
        assert_eq!(fixture.repo().scan(Base::Commit).unwrap().changes[0].kind, Kind::Whole);
    }

    #[test]
    fn main_base_lists_only_the_work_of_this_branch() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        fixture.git(&["checkout", "-q", "-b", "feature"]);
        fixture.write("mine.txt", "m\n");
        fixture.commit("Mine");
        fixture.git(&["checkout", "-q", "main"]);
        fixture.write("theirs.txt", "t\n");
        fixture.commit("Theirs");
        fixture.git(&["checkout", "-q", "feature"]);
        fixture.write("a.txt", "b\n");

        assert_eq!(fixture.letters(Base::Main), ["Modified a.txt", "Added mine.txt"]);
        assert_eq!(fixture.letters(Base::Commit), ["Modified a.txt"]);
        assert_eq!(fixture.repo().scan(Base::Main).unwrap().pending, 1);
    }

    #[test]
    fn agent_base_counts_from_the_marked_moment() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        let repo = fixture.repo();
        assert!(!repo.scan(Base::Agent).unwrap().has_base);

        fixture.write("before.txt", "b\n");
        repo.count_from_now().unwrap();
        assert!(repo.scan(Base::Agent).unwrap().changes.is_empty());

        fixture.write("after.txt", "x\n");
        assert_eq!(fixture.letters(Base::Agent), ["Added after.txt"]);
    }

    #[test]
    fn a_project_can_be_a_folder_inside_a_repository() {
        let fixture = Fixture::with(&[("app/a.txt", "a\n"), ("other/b.txt", "b\n")]);
        fixture.write("app/a.txt", "A\n");
        fixture.write("other/b.txt", "B\n");
        let repo = Repo::open(&fixture.dir.path().join("app"), fixture.private.path()).unwrap().unwrap();
        let scan = repo.scan(Base::Commit).unwrap();
        assert_eq!(scan.changes.len(), 1);
        assert_eq!(scan.changes[0].path, "a.txt");
        assert_eq!(scan.files, ["a.txt"]);
    }

    #[test]
    fn blob_reads_both_sides() {
        let fixture = Fixture::with(&[("a.txt", "old\n")]);
        fixture.write("a.txt", "new\n");
        let repo = fixture.repo();
        let change = repo.scan(Base::Commit).unwrap().changes.remove(0);
        assert_eq!(repo.blob(&change.old.unwrap(), "a.txt").unwrap(), b"old\n");
        assert_eq!(repo.blob(&change.new.unwrap(), "a.txt").unwrap(), b"new\n");
    }

    #[test]
    fn commit_takes_every_change() {
        let fixture = Fixture::with(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
        fixture.write("a.txt", "A\n");
        fixture.write("new.txt", "n\n");
        fixture.remove("b.txt");
        fixture.repo().commit("Second\n\nWith a body").unwrap();
        assert_eq!(fixture.git(&["status", "--porcelain"]), "");
        assert_eq!(fixture.git(&["log", "-1", "--format=%s|%b"]), "Second|With a body");
    }

    #[test]
    fn a_failed_commit_explains_itself() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        fixture.write("a.txt", "A\n");
        fixture.write(".git/hooks/pre-commit", "#!/bin/sh\necho 'lint failed' >&2\nexit 1\n");
        Command::new("chmod")
            .arg("+x")
            .arg(fixture.dir.path().join(".git/hooks/pre-commit"))
            .status()
            .unwrap();
        let error = fixture.repo().commit("Second").unwrap_err().to_string();
        assert!(error.contains("lint failed"), "{error}");
    }

    #[test]
    fn a_failed_commit_leaves_what_was_staged() {
        let fixture = Fixture::with(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
        fixture.write("a.txt", "staged\n");
        fixture.git(&["add", "a.txt"]);
        fixture.write("a.txt", "later\n");
        fixture.write("b.txt", "not staged\n");
        fixture.write(".git/hooks/pre-commit", "#!/bin/sh\nexit 1\n");
        let hook = fixture.dir.path().join(".git/hooks/pre-commit");
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
        let state = || (fixture.git(&["status", "--porcelain"]), fixture.git(&["show", ":a.txt"]));
        let before = state();
        assert!(fixture.repo().commit("Second").is_err());
        assert_eq!(state(), before);
        assert!(!fixture.dir.path().join(".git/index.lock").exists());
    }

    #[test]
    fn a_conflict_is_not_committed() {
        let fixture = Fixture::with(&[("a.txt", "one\n")]);
        fixture.git(&["checkout", "-q", "-b", "other"]);
        fixture.write("a.txt", "other\n");
        fixture.commit("Other");
        fixture.git(&["checkout", "-q", "main"]);
        fixture.write("a.txt", "mine\n");
        fixture.commit("Mine");
        let merge =
            Command::new("git").current_dir(fixture.dir.path()).args(["merge", "-q", "other"]).output();
        assert!(!merge.unwrap().status.success());
        let error = fixture.repo().commit("Merge").unwrap_err().to_string();
        assert!(error.contains("a.txt"), "{error}");
        assert_eq!(fixture.git(&["show", "HEAD:a.txt"]), "mine");
    }

    /// The time of a file that is as new as the index tells git nothing, so it looks inside.
    #[test]
    fn an_edit_in_the_moment_of_the_commit_is_seen() {
        let fixture = Fixture::empty();
        // Nobody can set the other time a file has.
        fixture.git(&["config", "core.trustctime", "false"]);
        let moment = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        let at_once = |path: &str| {
            let file = fs::File::options().write(true).open(fixture.dir.path().join(path)).unwrap();
            file.set_modified(moment).unwrap();
        };
        fixture.write("a.txt", "one\n");
        at_once("a.txt");
        fixture.commit("First");
        fixture.write("a.txt", "two\n");
        at_once("a.txt");
        at_once(".git/index");
        assert_eq!(fixture.letters(Base::Commit), ["Modified a.txt"]);
        // A commit that fails puts the index back, with its time.
        fixture.write(".git/hooks/pre-commit", "#!/bin/sh\nexit 1\n");
        let hook = fixture.dir.path().join(".git/hooks/pre-commit");
        fs::set_permissions(hook, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(fixture.repo().commit("Second").is_err());
        assert_eq!(fixture.git(&["status", "--porcelain"]), "M a.txt");
    }

    #[test]
    fn an_old_list_is_not_taken_for_a_new_one() {
        let fixture = Fixture::with(&[("a.bin", "v1\0")]);
        fixture.write("a.bin", "v2\0");
        let repo = fixture.repo();
        let change = repo.scan(Base::Commit).unwrap().changes.remove(0);
        // Now git gives up before it has read anything.
        fixture.git(&["config", "filter.gone.clean", "no-such-program"]);
        fixture.git(&["config", "filter.gone.required", "true"]);
        fixture.write(".gitattributes", "*.png filter=gone\n");
        fixture.write("x.png", "p\0");
        fixture.write("a.bin", "v3, newer work\0");
        assert!(repo.scan(Base::Commit).is_err());
        assert!(repo.take_back(Base::Commit, &change).is_err());
        assert_eq!(fs::read(fixture.dir.path().join("a.bin")).unwrap(), b"v3, newer work\0");
    }

    #[test]
    fn branches_count_from_main() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        fixture.git(&["checkout", "-q", "-b", "feature"]);
        fixture.write("b.txt", "b\n");
        fixture.commit("Second");
        let branches = fixture.repo().branches().unwrap();
        let found: Vec<_> = branches.iter().map(|b| (b.name.as_str(), b.current, b.ahead_behind)).collect();
        assert_eq!(found, [("feature", true, Some((1, 0))), ("main", false, Some((0, 0)))]);
        fixture.git(&["branch", "-m", "main", "develop"]);
        let branches = fixture.repo().branches().unwrap();
        assert!(branches.iter().all(|b| b.ahead_behind.is_none()), "there is no main branch to count from");
    }

    #[test]
    fn log_starts_with_the_newest_commit() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        fixture.write("a.txt", "b\n");
        fixture.commit("Second | with \"signs\"");
        let log = fixture.repo().log(10).unwrap();
        assert_eq!(log.len(), 2);
        assert_eq!((log[0].subject.as_str(), log[0].author.as_str()), ("Second | with \"signs\"", "You"));
        fixture.git(&["config", "user.email", "other@example.com"]);
        assert_eq!(fixture.repo().log(1).unwrap()[0].author, "Test");
        assert!(Fixture::empty().repo().log(10).unwrap().is_empty());
    }

    #[test]
    fn between_lists_what_a_commit_changed() {
        let fixture = Fixture::with(&[("a.txt", "a\n")]);
        fixture.write("b.txt", "b\n");
        fixture.commit("Second");
        let repo = fixture.repo();
        let log = repo.log(10).unwrap();
        let paths = |changes: Vec<Change>| changes.into_iter().map(|c| c.path).collect::<Vec<_>>();
        assert_eq!(paths(repo.between(None, &log[0].id).unwrap()), ["b.txt"]);
        assert_eq!(paths(repo.between(None, &log[1].id).unwrap()), ["a.txt"]);
        assert_eq!(paths(repo.between(Some(&log[1].id), &log[0].id).unwrap()), ["b.txt"]);
    }

    #[test]
    fn a_pull_request_is_read_without_touching_the_repository() {
        let server = Fixture::with(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
        let fixture = Fixture::empty();
        let url = server.dir.path().to_str().unwrap();
        fixture.git(&["remote", "add", "origin", url]);
        fixture.git(&["pull", "-q", "origin", "main"]);
        // The main branch goes on after the pull request has left it.
        server.git(&["checkout", "-q", "-b", "work"]);
        server.write("a.txt", "A\n");
        server.commit("Work");
        server.git(&["update-ref", "refs/pull/7/head", "HEAD"]);
        server.git(&["checkout", "-q", "main"]);
        server.write("b.txt", "B\n");
        server.commit("Main goes on");

        let state = || (fixture.git(&["for-each-ref"]), fixture.git(&["count-objects"]));
        fixture.git(&["fetch", "-q", "origin", "main"]);
        fixture.remove(".git/FETCH_HEAD");
        let before = state();
        let repo = fixture.repo();
        assert_eq!(repo.remotes().unwrap(), [url]);
        let (changes, branches) = repo.incoming(url, "refs/pull/7/head", "main").unwrap();
        assert_eq!(branches, ["main", "work"]);
        assert_eq!(changes.iter().map(|it| it.path.as_str()).collect::<Vec<_>>(), ["a.txt"]);
        let change = &changes[0];
        assert_eq!(repo.blob(change.new.as_ref().unwrap(), "a.txt").unwrap(), b"A\n");
        assert_eq!(repo.blob(change.old.as_ref().unwrap(), "a.txt").unwrap(), b"a\n");
        assert_eq!(state(), before);
        assert!(!fixture.dir.path().join(".git/FETCH_HEAD").exists());
        assert_eq!(fixture.git(&["status", "--porcelain"]), "");
        let error = repo.incoming(url, "refs/pull/8/head", "main").unwrap_err().to_string();
        assert!(error.contains("refs/pull/8/head"), "{error}");
    }

    #[test]
    fn a_pull_request_can_be_compared_with_any_branch() {
        let server = Fixture::with(&[("a.txt", "a\n")]);
        server.git(&["checkout", "-q", "-b", "release"]);
        server.write("b.txt", "b\n");
        server.commit("On the release");
        server.git(&["checkout", "-q", "-b", "work"]);
        server.write("a.txt", "A\n");
        server.commit("Work");
        server.git(&["update-ref", "refs/pull/7/head", "HEAD"]);
        server.git(&["checkout", "-q", "--orphan", "pages"]);
        server.commit("Another story");
        let fixture = Fixture::with(&[("mine.txt", "m\n")]);
        let (repo, url) = (fixture.repo(), server.dir.path().to_str().unwrap());
        let paths = |into: &str| -> Vec<String> {
            let changes = repo.incoming(url, "refs/pull/7/head", into).unwrap().0;
            changes.into_iter().map(|it| it.path).collect()
        };
        assert_eq!(paths("release"), ["a.txt"]);
        assert_eq!(paths("main"), ["a.txt", "b.txt"]);
        assert!(paths("work").is_empty());
        let error = repo.incoming(url, "refs/pull/7/head", "pages").unwrap_err().to_string();
        assert!(error.contains("pages"), "{error}");
    }
}
