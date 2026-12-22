//! Open pull requests of a project, read through `gh`, `glab` or a token.

use std::io::{self, BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use super::shell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    GitHub,
    GitLab,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::GitHub => "GitHub",
            Kind::GitLab => "GitLab",
        }
    }

    pub fn tool(self) -> &'static str {
        match self {
            Kind::GitHub => "gh",
            Kind::GitLab => "glab",
        }
    }

    fn home(self) -> &'static str {
        match self {
            Kind::GitHub => "github.com",
            Kind::GitLab => "gitlab.com",
        }
    }
}

/// How a server knows the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    Tool,
    Token,
    /// Not at all yet, but the tool can sign in with the browser.
    Browser,
    /// Not at all, and the tool is not installed.
    Nobody,
}

/// A server and what of the project is there.
#[derive(Clone, Debug)]
pub struct Account {
    pub kind: Kind,
    pub host: String,
    pub login: Login,
    /// The address and the path of each repository.
    repos: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub kind: Kind,
    /// Where its commits are.
    pub remote: String,
    pub number: u64,
    pub title: String,
    pub draft: bool,
    pub from: String,
    pub into: String,
    pub url: String,
}

impl Pull {
    /// `GitHub #42`.
    pub fn name(&self) -> String {
        let sign = if self.kind == Kind::GitHub { '#' } else { '!' };
        format!("{} {sign}{}", self.kind.name(), self.number)
    }

    pub fn about(&self) -> String {
        let draft = if self.draft { ", draft" } else { "" };
        format!("{}, {} into {}{draft}", self.name(), self.from, self.into)
    }

    /// The name of its newest commit on the server.
    pub fn head(&self) -> String {
        match self.kind {
            Kind::GitHub => format!("refs/pull/{}/head", self.number),
            Kind::GitLab => format!("refs/merge-requests/{}/head", self.number),
        }
    }
}

/// The host and the path in the address of a repository.
fn place(url: &str) -> Option<(String, String)> {
    let (host, path) = match url.split_once("://") {
        Some(("https" | "http" | "ssh", rest)) => rest.split_once('/')?,
        Some(_) => return None,
        None => url.split_once(':')?,
    };
    let host = host.rsplit('@').next()?.split(':').next()?;
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    // Both become part of a command, so nothing unusual may be in them.
    let plain = |text: &str, also: &str| {
        let known = |letter: char| letter.is_ascii_alphanumeric() || also.contains(letter);
        !text.is_empty() && !text.starts_with('-') && text.chars().all(known)
    };
    (plain(host, ".-") && plain(path, "._-/") && path.contains('/')).then(|| (host.into(), path.into()))
}

/// The servers of a project, and always one of each kind, to sign in. Asks the tools, which can
/// take a moment.
pub fn accounts(urls: &[String], tools: &[PathBuf]) -> Vec<Account> {
    let asks = |kind: Kind, host: &str| {
        let what = if kind == Kind::GitHub { "token" } else { "status" };
        let output = run(kind.tool(), tools, &["auth", what, "--hostname", host]);
        output.is_some_and(|output| output.is_ok())
    };
    let mut accounts: Vec<Account> = Vec::new();
    for url in urls {
        let Some((host, path)) = place(url) else { continue };
        let repo = (url.clone(), path);
        if let Some(account) = accounts.iter_mut().find(|it| it.host == host) {
            if !account.repos.iter().any(|it| it.1 == repo.1) {
                account.repos.push(repo);
            }
            continue;
        }
        let kind = [Kind::GitLab, Kind::GitHub].into_iter().find(|kind| {
            let sure = host.contains(&kind.name().to_lowercase());
            sure || (!host.contains("github") && asks(*kind, &host))
        });
        if let Some(kind) = kind {
            accounts.push(Account { kind, host, login: Login::Nobody, repos: vec![repo] });
        }
    }
    for kind in [Kind::GitHub, Kind::GitLab] {
        if !accounts.iter().any(|account| account.kind == kind) {
            accounts.push(Account {
                kind,
                host: kind.home().into(),
                login: Login::Nobody,
                repos: Vec::new(),
            });
        }
    }
    accounts.sort_by_key(|account| account.kind.name());
    std::thread::scope(|scope| {
        for account in &mut accounts {
            scope.spawn(|| {
                account.login = match shell::find(account.kind.tool(), tools) {
                    Some(_) if asks(account.kind, &account.host) => Login::Tool,
                    Some(_) => Login::Browser,
                    None => Login::Nobody,
                };
            });
        }
    });
    accounts
}

impl Account {
    pub fn label(&self) -> String {
        let name = self.kind.name();
        if self.host == self.kind.home() { name.into() } else { format!("{name}, {}", self.host) }
    }

    /// Where a token of the user is kept.
    pub fn key(&self) -> String {
        format!("khana:{}", self.host)
    }

    /// The page to make a token on.
    pub fn token_page(&self) -> String {
        let host = &self.host;
        match self.kind {
            Kind::GitHub => format!("https://{host}/settings/tokens/new?scopes=repo&description=Khana"),
            Kind::GitLab => {
                format!("https://{host}/-/user_settings/personal_access_tokens?name=Khana&scopes=read_api")
            }
        }
    }

    /// The open pull requests, the newest first.
    pub fn list(&self, token: Option<&str>, tools: &[PathBuf]) -> Result<Vec<Pull>> {
        let mut pulls = Vec::new();
        for (remote, path) in &self.repos {
            // shortcut: only the newest 50. Read more pages when a project has that many.
            let ask = match self.kind {
                Kind::GitHub => format!("repos/{path}/pulls?state=open&per_page=50"),
                Kind::GitLab => {
                    let path = path.replace('/', "%2F");
                    format!("projects/{path}/merge_requests?state=opened&per_page=50")
                }
            };
            let answer = match token {
                Some(token) => self.ask(&ask, token),
                None => {
                    let args = ["api", "--hostname", &self.host, &ask];
                    run(self.kind.tool(), tools, &args)
                        .with_context(|| format!("{} is not installed", self.kind.tool()))?
                }
            };
            let answer = answer.with_context(|| format!("{} did not list {path}", self.label()))?;
            pulls.extend(self.read(&answer, remote)?);
        }
        Ok(pulls)
    }

    fn read(&self, answer: &str, remote: &str) -> Result<Vec<Pull>> {
        let answer: Value = serde_json::from_str(answer)?;
        let one = |it: &Value| {
            let text = |at: &str| Some(it.pointer(at)?.as_str()?.to_string());
            let (number, from, into, url) = match self.kind {
                Kind::GitHub => ("/number", "/head/ref", "/base/ref", "/html_url"),
                Kind::GitLab => ("/iid", "/source_branch", "/target_branch", "/web_url"),
            };
            Some(Pull {
                kind: self.kind,
                remote: remote.into(),
                number: it.pointer(number)?.as_u64()?,
                title: text("/title")?,
                draft: it["draft"].as_bool().unwrap_or(false),
                from: text(from)?,
                into: text(into)?,
                url: text(url)?,
            })
        };
        let list = answer.as_array().context("the answer is not a list")?;
        Ok(list.iter().filter_map(one).collect())
    }

    /// Asks the server itself. The token goes through a pipe, where other programs cannot see it.
    fn ask(&self, path: &str, token: &str) -> Result<String> {
        let host = &self.host;
        let (address, header) = match self.kind {
            Kind::GitHub if host == self.kind.home() => {
                (format!("https://api.github.com/{path}"), "Authorization: Bearer")
            }
            Kind::GitHub => (format!("https://{host}/api/v3/{path}"), "Authorization: Bearer"),
            Kind::GitLab => (format!("https://{host}/api/v4/{path}"), "PRIVATE-TOKEN:"),
        };
        let mut command = shell::command("curl");
        command.args(["-sSf", "--proto", "=https", "--max-time", "20", "-H", "@-", &address]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().context("curl could not be started")?;
        if let Some(mut input) = child.stdin.take() {
            writeln!(input, "{header} {token}")?;
        }
        let output = child.wait_with_output()?;
        let error = String::from_utf8_lossy(&output.stderr);
        if error.contains(" 401") {
            bail!("the token is not accepted");
        }
        if !output.status.success() {
            bail!("{}", error.trim());
        }
        Ok(String::from_utf8(output.stdout)?)
    }
}

/// `None` when the tool is not installed.
fn run(tool: &str, tools: &[PathBuf], args: &[&str]) -> Option<Result<String>> {
    let mut command = shell::command(shell::find(tool, tools)?);
    // Neither of them may ask something, or look for news of its own.
    command.args(args).stdin(Stdio::null()).env("GH_PROMPT_DISABLED", "1").env("NO_PROMPT", "1");
    let output = command.output().with_context(|| format!("{tool} could not be started"));
    Some(output.and_then(|output| {
        if !output.status.success() {
            let error = String::from_utf8_lossy(&output.stderr);
            bail!("{}", error.trim());
        }
        Ok(String::from_utf8(output.stdout)?)
    }))
}

/// A token as the user has copied it.
pub fn token(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() || !text.chars().all(|letter| letter.is_ascii_graphic()) {
        bail!("Copy the token first. The clipboard has something else.");
    }
    Ok(text.into())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// The user has to enter the code on this page.
    Code { code: String, url: String },
    /// The tool has ended, and this was its last line. Whether it worked, [`accounts`] tells.
    Done(String),
}

/// A tool that waits until the user has signed in with the browser. Dropping it gives up.
pub struct SignIn(Child);

impl SignIn {
    pub fn start(
        kind: Kind,
        host: &str,
        tools: &[PathBuf],
    ) -> Result<(SignIn, async_channel::Receiver<Step>)> {
        let tool = kind.tool();
        let program = shell::find(tool, tools).with_context(|| format!("{tool} is not installed"))?;
        let mut command: Command = shell::command(program);
        command.args(["auth", "login", "--hostname", host, "--git-protocol", "https"]);
        match kind {
            Kind::GitHub => command.args(["--web", "--skip-ssh-key"]),
            Kind::GitLab => command.arg("--device"),
        };
        let (output, writer) = io::pipe()?;
        command.stdin(Stdio::null()).stdout(writer.try_clone()?).stderr(writer);
        let child = command.spawn().with_context(|| format!("{tool} could not be started"))?;
        // It holds the other end of the pipe, which has to close with the tool.
        drop(command);
        let (sender, steps) = async_channel::unbounded();
        let page = format!("https://{host}/");
        std::thread::spawn(move || {
            let (mut code, mut last) = (None, String::new());
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Some((_, text)) = line.split_once("one-time code: ") {
                    code = Some(text.trim().to_string());
                }
                let url = line.split_whitespace().find(|word| word.starts_with(&page));
                if let (Some(code), Some(url)) = (&code, url) {
                    let step = Step::Code { code: code.clone(), url: url.into() };
                    let _ = sender.send_blocking(step);
                }
                if !line.trim().is_empty() {
                    last = line.trim().into();
                }
            }
            let _ = sender.send_blocking(Step::Done(last));
        });
        Ok((SignIn(child), steps))
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use tempfile::TempDir;

    fn tool(folder: &TempDir, name: &str, script: &str) {
        let file = folder.path().join(name);
        fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_repository_is_known_by_its_address() {
        let place = |url: &str| place(url).map(|it| format!("{} {}", it.0, it.1));
        let same = Some("github.com o/r.x".to_string());
        assert_eq!(place("git@github.com:o/r.x.git"), same);
        assert_eq!(place("https://github.com/o/r.x"), same);
        assert_eq!(place("https://someone:secret@github.com/o/r.x.git/"), same);
        assert_eq!(place("ssh://git@github.com:2222/o/r.x.git"), same);
        assert_eq!(place("git@git.example.ir:team/sub/app.git"), Some("git.example.ir team/sub/app".into()));
        for wrong in
            ["/srv/git/app.git", "../app", "file:///srv/app", "git@host:-x/$(id)", "https://github.com/"]
        {
            assert_eq!(place(wrong), None, "{wrong}");
        }
    }

    const GITHUB: &str = r#"[{"number":42,"title":"Idle timeout","draft":true,"html_url":"https://github.com/o/r/pull/42","head":{"ref":"idle"},"base":{"ref":"main"}}]"#;
    const GITLAB: &str = r#"[{"iid":7,"title":"Fix","draft":false,"web_url":"https://git.example.ir/t/a/-/merge_requests/7","source_branch":"fix","target_branch":"dev"}]"#;

    #[test]
    fn signed_in_tools_list_what_is_open() {
        let tools = TempDir::new().unwrap();
        // Answers only what is asked in the right way.
        tool(
            &tools,
            "gh",
            &format!(
                "case \"$*\" in 'auth token --hostname github.com') ;; 'api --hostname github.com repos/o/r/pulls?state=open&per_page=50') echo '{GITHUB}' ;; *) exit 1 ;; esac"
            ),
        );
        tool(
            &tools,
            "glab",
            &format!(
                "case \"$*\" in 'auth status --hostname git.example.ir') ;; 'api --hostname git.example.ir projects/t%2Fa/merge_requests?state=opened&per_page=50') echo '{GITLAB}' ;; *) exit 1 ;; esac"
            ),
        );
        let tools = [tools.path().to_path_buf()];
        let urls = ["git@github.com:o/r.git", "git@git.example.ir:t/a.git", "/srv/a"].map(String::from);
        let accounts = accounts(&urls, &tools);
        let found: Vec<_> = accounts.iter().map(|it| (it.label(), it.login)).collect();
        assert_eq!(found, [("GitHub".into(), Login::Tool), ("GitLab, git.example.ir".into(), Login::Tool)]);

        let pulls = accounts[0].list(None, &tools).unwrap();
        assert_eq!(
            (pulls[0].title.as_str(), pulls[0].about()),
            ("Idle timeout", "GitHub #42, idle into main, draft".into())
        );
        assert_eq!(pulls[0].head(), "refs/pull/42/head");
        assert_eq!(pulls[0].remote, "git@github.com:o/r.git");
        let pulls = accounts[1].list(None, &tools).unwrap();
        assert_eq!(
            (pulls[0].about(), pulls[0].head()),
            ("GitLab !7, fix into dev".into(), "refs/merge-requests/7/head".into())
        );
    }

    #[test]
    fn without_a_sign_in_there_is_a_way_to_get_one() {
        let tools = TempDir::new().unwrap();
        tool(&tools, "gh", "exit 1");
        tool(&tools, "glab", "exit 1");
        let accounts = accounts(&["git@github.com:o/r.git".into()], &[tools.path().to_path_buf()]);
        let found: Vec<_> = accounts.iter().map(|it| (it.label(), it.login)).collect();
        assert_eq!(found, [("GitHub".into(), Login::Browser), ("GitLab".into(), Login::Browser)]);
        assert!(accounts[1].list(None, &[]).unwrap().is_empty(), "this project is not on GitLab");
    }

    #[test]
    fn a_token_with_a_line_break_is_refused() {
        assert!(token(" ghp_abc\n").is_ok_and(|it| it == "ghp_abc"));
        assert!(token("").is_err());
        assert!(token("one\ntwo").is_err());
        assert!(token("one two").is_err());
    }

    #[test]
    fn the_browser_sign_in_tells_its_code() {
        let tools = TempDir::new().unwrap();
        tool(
            &tools,
            "gh",
            "echo '! First copy your one-time code: AB12-CD34' >&2; echo 'Open this URL to continue in your web browser: https://github.com/login/device' >&2; echo 'Logged in'",
        );
        tool(
            &tools,
            "glab",
            "echo '- Signing into gitlab.com'; echo 'First copy your one-time code: ABCD1234'; echo 'Then open this URL on any device to authorize: https://evil.example/x'; echo 'no luck'; exit 1",
        );
        let folder = [tools.path().to_path_buf()];
        let (_running, events) = SignIn::start(Kind::GitHub, "github.com", &folder).unwrap();
        let code = Step::Code { code: "AB12-CD34".into(), url: "https://github.com/login/device".into() };
        assert_eq!(events.recv_blocking(), Ok(code));
        assert_eq!(events.recv_blocking(), Ok(Step::Done("Logged in".into())));
        let (_running, events) = SignIn::start(Kind::GitLab, "gitlab.com", &folder).unwrap();
        assert_eq!(events.recv_blocking(), Ok(Step::Done("no luck".into())), "that is another site");
    }
}
