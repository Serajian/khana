//! Talks to language servers: problems in the code and the way to a definition.

use std::collections::HashMap;
use std::ffi::OsString;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use super::shell;

/// How long a server may take to say goodbye.
const GOODBYE: Duration = Duration::from_secs(2);

/// A language server and how to get it.
#[derive(Debug, PartialEq)]
pub struct Server {
    pub language: &'static str,
    pub name: &'static str,
    args: &'static [&'static str],
    /// Endings of its files, with the name the protocol has for their language.
    files: &'static [(&'static str, &'static str)],
    /// The program that installs it, and what to tell it.
    installer: (&'static str, &'static [&'static str]),
}

pub static SERVERS: [Server; 4] = [
    Server {
        language: "Go",
        name: "gopls",
        args: &[],
        files: &[("go", "go")],
        installer: ("go", &["install", "golang.org/x/tools/gopls@latest"]),
    },
    Server {
        language: "TypeScript",
        name: "typescript-language-server",
        args: &["--stdio"],
        files: &[
            ("ts", "typescript"),
            ("tsx", "typescriptreact"),
            ("js", "javascript"),
            ("jsx", "javascriptreact"),
            ("mts", "typescript"),
            ("cts", "typescript"),
            ("mjs", "javascript"),
            ("cjs", "javascript"),
        ],
        installer: (
            "npm",
            &["install", "--no-audit", "--no-fund", "typescript-language-server", "typescript"],
        ),
    },
    Server {
        language: "Rust",
        name: "rust-analyzer",
        args: &[],
        files: &[("rs", "rust")],
        installer: ("rustup", &["component", "add", "rust-analyzer"]),
    },
    Server {
        language: "Terraform",
        name: "terraform-ls",
        args: &["serve"],
        files: &[("tf", "terraform"), ("tfvars", "terraform-vars")],
        installer: ("go", &["install", "github.com/hashicorp/terraform-ls@latest"]),
    },
];

impl Server {
    /// The server for the language most files of a project are written in.
    pub fn of(files: &[String]) -> Option<&'static Server> {
        let count = |server: &Server| files.iter().filter(|path| server.language_of(path).is_some()).count();
        SERVERS.iter().rev().max_by_key(|server| count(server)).filter(|server| count(server) > 0)
    }

    /// The protocol's name for the language of a file, if this server reads it.
    pub fn language_of(&self, path: &str) -> Option<&'static str> {
        let ending = path.rsplit('/').next()?.rsplit_once('.')?.1;
        self.files.iter().find(|file| file.0 == ending).map(|file| file.1)
    }

    /// Where the server is. `tools` is the folder Khana installs into.
    pub fn find(&self, tools: &Path) -> Option<PathBuf> {
        let program = shell::find(self.name, &[tools.join("bin"), tools.join("node_modules/.bin")])?;
        // rustup leaves a program of this name behind that only says the component is missing.
        let works = || shell::command(&program).arg("--version").output().is_ok_and(|it| it.status.success());
        (self.name != "rust-analyzer" || works()).then_some(program)
    }

    /// Installs the server, which takes a while.
    pub fn install(&self, tools: &Path) -> Result<()> {
        let (installer, args) = self.installer;
        let Some(program) = shell::find(installer, &[]) else {
            bail!("{} needs {installer} to install it. Install {installer} first.", self.name)
        };
        std::fs::create_dir_all(tools)?;
        let mut command = shell::command(program);
        command.args(args).current_dir(tools).env("GOBIN", tools.join("bin")).stdin(Stdio::null());
        if installer == "npm" {
            command.arg("--prefix").arg(tools);
        }
        let output = command.output().with_context(|| format!("{installer} did not start"))?;
        if !output.status.success() {
            let text = String::from_utf8_lossy(&output.stderr).into_owned();
            let reason = text.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("no reason given");
            bail!("{} was not installed: {}", self.name, reason.trim());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warning,
    Info,
}

/// Lines count from zero and columns in bytes of UTF-16, as the protocol does.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Problem {
    pub severity: Severity,
    pub line: usize,
    pub start: usize,
    /// `None` when it goes on after this line.
    pub end: Option<usize>,
    pub message: String,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Ready,
    /// All problems of one file, by its path in the project.
    Problems(String, Vec<Problem>),
    /// The server ended, with its last words.
    Stopped(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub path: PathBuf,
    pub line: usize,
}

type Waiting = Arc<Mutex<HashMap<i64, async_channel::Sender<Value>>>>;

pub struct Client {
    root: PathBuf,
    server: &'static Server,
    outbox: mpsc::Sender<Value>,
    waiting: Waiting,
    next: i64,
    /// Files the server has in front of it, with the number of their version and a hash of the text.
    open: HashMap<String, (i64, u64)>,
    child: Option<Child>,
}

impl Client {
    pub fn start(
        server: &'static Server,
        program: &Path,
        root: &Path,
        events: async_channel::Sender<Event>,
    ) -> Result<Client> {
        let mut command = shell::command(program);
        command.args(server.args).current_dir(root);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().with_context(|| format!("{} did not start", server.name))?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            bail!("{} has no input or output", server.name)
        };
        let mut client = Client::talk(server, root, input, output, errors, events);
        client.child = Some(child);
        Ok(client)
    }

    fn talk(
        server: &'static Server,
        root: &Path,
        input: impl Write + Send + 'static,
        output: impl Read + Send + 'static,
        errors: impl Read + Send + 'static,
        events: async_channel::Sender<Event>,
    ) -> Client {
        let (outbox, messages) = mpsc::channel::<Value>();
        let (ready, greeted) = mpsc::channel::<()>();
        let waiting = Waiting::default();
        let folder = uri(root);
        let hello = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "processId": std::process::id(),
            "clientInfo": {"name": "Khana", "version": env!("CARGO_PKG_VERSION")},
            "rootUri": folder,
            "workspaceFolders": [{"uri": folder, "name": server.language}],
            "capabilities": {
                "workspace": {
                    "configuration": true,
                    "workspaceFolders": true,
                    "didChangeWatchedFiles": {"dynamicRegistration": true},
                },
                "textDocument": {
                    "synchronization": {"didSave": true},
                    "definition": {"linkSupport": true},
                    "publishDiagnostics": {},
                },
            },
        }});
        std::thread::spawn(move || -> Result<()> {
            let mut input = input;
            write(&mut input, &hello)?;
            // Everything else waits in the channel until the server is ready.
            if greeted.recv().is_err() {
                return Ok(());
            }
            write(&mut input, &json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}))?;
            messages.iter().try_for_each(|message| write(&mut input, &message))
        });
        let last_words = std::thread::spawn(move || {
            let mut last = String::new();
            for line in BufReader::new(errors).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line);
                if !line.trim().is_empty() {
                    last = line.trim().chars().take(300).collect();
                }
            }
            last
        });
        let mut listener =
            Listener { root: root.to_path_buf(), outbox: outbox.clone(), waiting: waiting.clone(), events };
        std::thread::spawn(move || {
            let mut output = BufReader::new(output);
            while let Ok(message) = read(&mut output) {
                if message["id"] == 0 && message.get("method").is_none() {
                    let _ = ready.send(());
                    let _ = listener.events.send_blocking(Event::Ready);
                } else {
                    listener.hear(message);
                }
            }
            // Whoever still waits for an answer will not get one.
            listener.waiting.lock().unwrap_or_else(|error| error.into_inner()).clear();
            let last = last_words.join().unwrap_or_default();
            let _ = listener.events.send_blocking(Event::Stopped(last));
        });
        Client { root: root.into(), server, outbox, waiting, next: 0, open: HashMap::new(), child: None }
    }

    fn tell(&self, method: &str, params: Value) {
        // The other end is gone when the server died, and then an event has said so.
        let _ = self.outbox.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// The id of its process, to measure it.
    pub fn pid(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    /// Gives the server the text of a file, unless it has it already.
    pub fn show(&mut self, path: &str, text: &str) {
        let Some(language) = self.server.language_of(path) else { return };
        let uri = uri(&self.root.join(path));
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(text);
        let Some((version, last)) = self.open.get_mut(path) else {
            self.open.insert(path.into(), (1, hash));
            let document = json!({"uri": uri, "languageId": language, "version": 1, "text": text});
            return self.tell("textDocument/didOpen", json!({"textDocument": document}));
        };
        if std::mem::replace(last, hash) == hash {
            return;
        }
        *version += 1;
        let version = *version;
        let document = json!({"uri": uri, "version": version});
        self.tell(
            "textDocument/didChange",
            json!({"textDocument": document, "contentChanges": [{"text": text}]}),
        );
        // rust-analyzer only checks a file that was saved.
        self.tell("textDocument/didSave", json!({"textDocument": {"uri": uri}}));
    }

    /// Closes all other files. The server reads those from the disk again.
    pub fn keep(&mut self, paths: &[String]) {
        let gone: Vec<String> = self.open.keys().filter(|path| !paths.contains(path)).cloned().collect();
        for path in gone {
            self.open.remove(&path);
            let document = json!({"uri": uri(&self.root.join(path))});
            self.tell("textDocument/didClose", json!({"textDocument": document}));
        }
    }

    /// Files changed on disk, whoever did it.
    pub fn changed(&mut self, paths: &[String]) {
        let change = |path: &String| {
            let path = self.root.join(path);
            // 2 is "changed" and 3 is "deleted". Servers take a change of an unknown file as a new one.
            json!({"uri": uri(&path), "type": if path.exists() { 2 } else { 3 }})
        };
        let changes: Vec<Value> = paths.iter().map(change).collect();
        self.tell("workspace/didChangeWatchedFiles", json!({"changes": changes}));
    }

    /// Asks where the name at a place is defined. The answer comes through the channel.
    pub fn definition(&mut self, path: &str, line: usize, column: usize) -> async_channel::Receiver<Value> {
        self.next += 1;
        let (sender, answer) = async_channel::bounded(1);
        self.waiting.lock().unwrap_or_else(|error| error.into_inner()).insert(self.next, sender);
        let document = json!({"uri": uri(&self.root.join(path))});
        let params = json!({"textDocument": document, "position": {"line": line, "character": column}});
        let message =
            json!({"jsonrpc": "2.0", "id": self.next, "method": "textDocument/definition", "params": params});
        let _ = self.outbox.send(message);
        answer
    }
}

impl Drop for Client {
    /// Asks the server to end and makes sure that it does.
    fn drop(&mut self) {
        let _ = self.outbox.send(json!({"jsonrpc": "2.0", "id": -1, "method": "shutdown"}));
        let _ = self.outbox.send(json!({"jsonrpc": "2.0", "method": "exit"}));
        let Some(mut child) = self.child.take() else { return };
        std::thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < GOODBYE {
                if child.try_wait().is_ok_and(|status| status.is_some()) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = child.kill();
            let _ = child.wait();
        });
    }
}

/// Handles what the server says.
struct Listener {
    root: PathBuf,
    outbox: mpsc::Sender<Value>,
    waiting: Waiting,
    events: async_channel::Sender<Event>,
}

impl Listener {
    fn hear(&mut self, message: Value) {
        let (id, method) = (&message["id"], message["method"].as_str());
        match method {
            Some("textDocument/publishDiagnostics") => self.problems(&message["params"]),
            Some(method) if !id.is_null() => {
                let mut answer = json!({"jsonrpc": "2.0", "id": id});
                match method {
                    // No settings of our own: every server keeps its defaults.
                    "workspace/configuration" => {
                        let count = message["params"]["items"].as_array().map_or(0, Vec::len);
                        answer["result"] = vec![Value::Null; count].into();
                    }
                    "client/registerCapability"
                    | "client/unregisterCapability"
                    | "window/workDoneProgress/create"
                    | "window/showMessageRequest"
                    | "workspace/diagnostic/refresh"
                    | "workspace/workspaceFolders" => answer["result"] = Value::Null,
                    _ => answer["error"] = json!({"code": -32601, "message": "Khana does not do this"}),
                }
                let _ = self.outbox.send(answer);
            }
            Some(_) => {}
            None => {
                let mut waiting = self.waiting.lock().unwrap_or_else(|error| error.into_inner());
                if let Some(sender) = id.as_i64().and_then(|id| waiting.remove(&id)) {
                    let _ = sender.try_send(message["result"].clone());
                }
            }
        }
    }

    fn problems(&self, params: &Value) {
        let path = params["uri"].as_str().and_then(path_of);
        let Some(path) = path.as_deref().and_then(|path| path.strip_prefix(&self.root).ok()) else { return };
        let mut problems: Vec<Problem> =
            params["diagnostics"].as_array().into_iter().flatten().filter_map(problem).collect();
        problems.sort();
        let path = path.to_string_lossy().into_owned();
        let _ = self.events.send_blocking(Event::Problems(path, problems));
    }
}

fn problem(it: &Value) -> Option<Problem> {
    let severity = match it["severity"].as_i64() {
        None | Some(1) => Severity::Error,
        Some(2) => Severity::Warning,
        Some(3) => Severity::Info,
        // Hints say how code could look, not that something is wrong.
        _ => return None,
    };
    let number = |value: &Value| value.as_u64().map(|number| number as usize);
    let (start, end) = (&it["range"]["start"], &it["range"]["end"]);
    let line = number(&start["line"])?;
    Some(Problem {
        severity,
        line,
        start: number(&start["character"])?,
        end: number(&end["character"]).filter(|_| number(&end["line"]) == Some(line)),
        message: it["message"].as_str()?.into(),
    })
}

/// The first place in the answer to [`Client::definition`].
pub fn place(answer: &Value) -> Option<Place> {
    let first = answer.as_array().map_or(Some(answer), |all| all.first())?;
    let uri = first["uri"].as_str().or(first["targetUri"].as_str())?;
    let range = if first["range"].is_object() { &first["range"] } else { &first["targetSelectionRange"] };
    Some(Place { path: path_of(uri)?, line: range["start"]["line"].as_u64()? as usize })
}

/// The number of UTF-16 units before a byte of a line.
pub fn utf16(line: &str, byte: usize) -> usize {
    line.char_indices().take_while(|(at, _)| *at < byte).map(|(_, letter)| letter.len_utf16()).sum()
}

/// The byte after a number of UTF-16 units.
pub fn byte(line: &str, utf16: usize) -> usize {
    let mut units = 0;
    let after = line.char_indices().find(|(_, letter)| {
        let found = units >= utf16;
        units += letter.len_utf16();
        found
    });
    after.map_or(line.len(), |it| it.0)
}

fn uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for byte in path.as_os_str().as_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(*byte as char)
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

fn path_of(uri: &str) -> Option<PathBuf> {
    let text = uri.strip_prefix("file://")?.as_bytes();
    let mut path = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let hex = text.get(at + 1..at + 3).filter(|_| text[at] == b'%');
        let coded = hex.and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        path.push(coded.unwrap_or(text[at]));
        at += if coded.is_some() { 3 } else { 1 };
    }
    Some(OsString::from_vec(path).into())
}

/// A message is a few header lines, an empty line and then JSON.
fn read(input: &mut impl BufRead) -> Result<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            bail!("the server has hung up");
        }
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = Some(value.trim().parse::<u64>()?);
        }
    }
    let length = length.context("a message without a length")?;
    let mut text = Vec::new();
    input.take(length).read_to_end(&mut text)?;
    Ok(serde_json::from_slice(&text)?)
}

fn write(output: &mut impl Write, message: &Value) -> Result<()> {
    let text = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n{text}", text.len())?;
    Ok(output.flush()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{PipeReader, PipeWriter, pipe};

    fn server(name: &str) -> &'static Server {
        SERVERS.iter().find(|server| server.name == name).unwrap()
    }

    /// The other end of a client.
    struct Fake {
        input: BufReader<PipeReader>,
        output: PipeWriter,
        errors: Option<PipeWriter>,
        events: async_channel::Receiver<Event>,
    }

    impl Fake {
        fn new() -> (Client, Fake) {
            let ((from_client, to_server), (from_server, to_client)) = (pipe().unwrap(), pipe().unwrap());
            let (errors, to_errors) = pipe().unwrap();
            let (sender, events) = async_channel::unbounded();
            let client =
                Client::talk(server("gopls"), Path::new("/w/api"), to_server, from_server, errors, sender);
            let input = BufReader::new(from_client);
            (client, Fake { input, output: to_client, errors: Some(to_errors), events })
        }

        fn hears(&mut self) -> Value {
            read(&mut self.input).unwrap()
        }

        fn says(&mut self, message: Value) {
            write(&mut self.output, &message).unwrap();
        }

        fn greet(&mut self) {
            let hello = self.hears();
            assert_eq!(hello["method"], "initialize");
            self.says(json!({"jsonrpc": "2.0", "id": hello["id"], "result": {"capabilities": {}}}));
            assert_eq!(self.hears()["method"], "initialized");
            assert_eq!(self.events.recv_blocking().unwrap(), Event::Ready);
        }
    }

    #[test]
    fn the_language_with_most_files_wins() {
        let files = |list: &[&str]| list.iter().map(|it| it.to_string()).collect::<Vec<_>>();
        let of = |list: &[&str]| Server::of(&files(list)).map(|server| server.name);
        assert_eq!(of(&["main.go", "a/b.go", "web/x.ts"]), Some("gopls"));
        assert_eq!(of(&["main.go", "web/x.tsx", "web/y.js"]), Some("typescript-language-server"));
        assert_eq!(of(&["README.md", "go"]), None);
        assert_eq!(server("gopls").language_of("a.b/go"), None);
    }

    #[test]
    fn paths_survive_the_way_to_the_server_and_back() {
        for path in ["/a/b.go", "/a b/سلام.go", "/50%/#1?.go"] {
            let uri = uri(Path::new(path));
            assert!(uri.is_ascii() && !uri.contains([' ', '#', '?']), "{uri}");
            assert_eq!(path_of(&uri), Some(PathBuf::from(path)));
        }
        assert_eq!(uri(Path::new("/a b")), "file:///a%20b");
        assert_eq!(path_of("https://example.com/a"), None);
    }

    #[test]
    fn columns_are_counted_in_utf16() {
        let line = "a😀بc";
        assert_eq!([0, 1, 5, 7, 8].map(|at| utf16(line, at)), [0, 1, 3, 4, 5]);
        assert_eq!([0, 1, 3, 4, 5, 9].map(|at| byte(line, at)), [0, 1, 5, 7, 8, 8]);
    }

    #[test]
    fn nothing_is_said_before_the_server_is_ready() {
        let (mut client, mut fake) = Fake::new();
        client.show("main.go", "package main\n");
        fake.greet();
        let opened = fake.hears();
        assert_eq!(opened["method"], "textDocument/didOpen");
        assert_eq!(opened["params"]["textDocument"]["uri"], "file:///w/api/main.go");
        assert_eq!(opened["params"]["textDocument"]["languageId"], "go");
        client.show("main.go", "package main\n\n");
        let changed = fake.hears();
        assert_eq!(changed["method"], "textDocument/didChange");
        assert_eq!(changed["params"]["textDocument"]["version"], 2);
        assert_eq!(fake.hears()["method"], "textDocument/didSave");
        client.show("main.go", "package main\n\n");
        client.show("notes.md", "not for this server");
        client.show("b.go", "package main\n");
        assert_eq!(fake.hears()["method"], "textDocument/didOpen", "the same text is not sent again");
        client.keep(&["main.go".into()]);
        let closed = fake.hears();
        assert_eq!(closed["method"], "textDocument/didClose");
        assert_eq!(closed["params"]["textDocument"]["uri"], "file:///w/api/b.go");
        client.changed(&["go.mod".into()]);
        let watched = fake.hears();
        assert_eq!(watched["method"], "workspace/didChangeWatchedFiles");
        assert_eq!(watched["params"]["changes"][0]["uri"], "file:///w/api/go.mod");
    }

    #[test]
    fn problems_arrive_for_files_of_the_project() {
        let (_client, mut fake) = Fake::new();
        fake.greet();
        let range = |line: usize, start: usize, end: usize| json!({"start": {"line": line, "character": start}, "end": {"line": line, "character": end}});
        let publish = |uri: &str, problems: Value| {
            json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics",
                "params": {"uri": uri, "diagnostics": problems}})
        };
        fake.says(publish("file:///other/x.go", json!([{"range": range(1, 0, 2), "message": "far away"}])));
        fake.says(publish(
            "file:///w/api/a%20b.go",
            json!([
                {"range": range(7, 4, 9), "severity": 2, "message": "s is unused\nremove it"},
                {"range": range(3, 0, 1), "message": "no severity"},
                {"range": range(3, 0, 1), "severity": 4, "message": "only a hint"},
                {"range": {"start": {"line": 1, "character": 2}, "end": {"line": 4, "character": 0}},
                    "severity": 1, "message": "long"},
            ]),
        ));
        let Event::Problems(path, problems) = fake.events.recv_blocking().unwrap() else { panic!() };
        assert_eq!(path, "a b.go");
        let short: Vec<_> =
            problems.iter().map(|it| (it.severity, it.line, it.start, it.end, it.message.as_str())).collect();
        assert_eq!(
            short,
            [
                (Severity::Error, 1, 2, None, "long"),
                (Severity::Error, 3, 0, Some(1), "no severity"),
                (Severity::Warning, 7, 4, Some(9), "s is unused\nremove it"),
            ]
        );
    }

    #[test]
    fn a_question_gets_its_answer() {
        let (mut client, mut fake) = Fake::new();
        fake.greet();
        let answer = client.definition("main.go", 4, 7);
        let question = fake.hears();
        assert_eq!(question["method"], "textDocument/definition");
        assert_eq!(question["params"]["position"], json!({"line": 4, "character": 7}));
        // Servers ask questions too, and wait for an answer.
        fake.says(json!({"jsonrpc": "2.0", "id": "x", "method": "workspace/configuration",
            "params": {"items": [{}, {}]}}));
        assert_eq!(fake.hears(), json!({"jsonrpc": "2.0", "id": "x", "result": [null, null]}));
        fake.says(json!({"jsonrpc": "2.0", "id": 9, "method": "workspace/applyEdit", "params": {}}));
        assert_eq!(fake.hears()["error"]["code"], -32601);
        let target = json!({"uri": "file:///w/api/b.go",
            "range": {"start": {"line": 11, "character": 5}, "end": {"line": 11, "character": 9}}});
        fake.says(json!({"jsonrpc": "2.0", "id": question["id"], "result": [target]}));
        let found = place(&answer.recv_blocking().unwrap());
        assert_eq!(found, Some(Place { path: "/w/api/b.go".into(), line: 11 }));
    }

    #[test]
    fn a_definition_can_be_written_in_three_ways() {
        let range = json!({"start": {"line": 2, "character": 0}, "end": {"line": 2, "character": 1}});
        let expected = Some(Place { path: "/a.go".into(), line: 2 });
        assert_eq!(place(&json!({"uri": "file:///a.go", "range": range})), expected);
        assert_eq!(place(&json!([{"targetUri": "file:///a.go", "targetSelectionRange": range}])), expected);
        assert_eq!(place(&json!(null)), None);
        assert_eq!(place(&json!([])), None);
    }

    #[test]
    fn a_server_that_dies_says_why() {
        let (mut client, mut fake) = Fake::new();
        fake.greet();
        let answer = client.definition("main.go", 0, 0);
        fake.hears();
        fake.errors.as_mut().unwrap().write_all(b"panic: no more memory\n\n").unwrap();
        let events = fake.events.clone();
        drop(fake);
        assert_eq!(events.recv_blocking().unwrap(), Event::Stopped("panic: no more memory".into()));
        assert!(answer.recv_blocking().is_err());
    }

    /// `cargo test real_server -- --ignored`, on a computer that has gopls.
    #[test]
    #[ignore = "needs gopls"]
    fn a_real_server_finds_a_problem_and_a_definition() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::write(root.join("go.mod"), "module example.com/a\n\ngo 1.23\n").unwrap();
        let code = "package a\n\nfunc one() int { return two() }\n\nfunc two() int { return \"2\" }\n";
        std::fs::write(root.join("a.go"), code).unwrap();
        let gopls = server("gopls");
        let program = gopls.find(&root.join("tools")).unwrap();
        let (sender, events) = async_channel::unbounded();
        let mut client = Client::start(gopls, &program, &root, sender).unwrap();
        client.show("a.go", code);
        let problem = loop {
            if let Event::Problems(path, problems) = events.recv_blocking().unwrap()
                && !problems.is_empty()
            {
                break (path, problems[0].line, problems[0].severity);
            }
        };
        assert_eq!(problem, ("a.go".into(), 4, Severity::Error));
        let answer = client.definition("a.go", 2, 24).recv_blocking().unwrap();
        assert_eq!(place(&answer), Some(Place { path: root.join("a.go"), line: 4 }));
    }
}
