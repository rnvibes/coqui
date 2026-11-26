//! The `run` tool a chat may be given (`coqui:shell`): one command from a short list, run with no shell, under macOS's
//! sandbox. The list is what the model is told, and why it hears "not allowed"; the sandbox is what holds. Under it a
//! command may read whatever you may, but for a few places (keys, keychains, what browsers, Mail and Messages keep,
//! Coqui's vaults); it reaches no network, and starts no program that is not on the list.
//!
//! Reading runs as you. A chat with `coqui:shell: write` may also write, with a few programs and `write_file`: those run
//! as the `llm` user, which may write only where its group may, under a sandbox that lets them write only inside folders
//! of the `llm` group, the ones you marked. Every path they are given must be in one. Two walls, each enough alone.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use teke::tool::{StopToken, ToolEffect, ToolOutcome, ToolSpec};

/// How long one command may run.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// What of a command's output is kept; the model is given at most `MAX_RESULT` of it.
const MAX_OUTPUT: usize = 1 << 20;
const MAX_RESULT: usize = 8192;
const SANDBOX: &str = "/usr/bin/sandbox-exec";
const SUDO: &str = "/usr/bin/sudo";
/// The user writing commands run as, and the group of the folders they may write in.
pub const LLM: &str = "llm";
const TEE: &str = "/usr/bin/tee";
/// What `trash` moves things into, in the marked folder they were in.
const TRASH_DIR: &str = ".coqui-trash";
/// Where programs are looked for. Only the list may start, whatever is here.
const PATH: &str = "/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// The programs, by name and by where they are: all in the system's sealed volume, which nothing can change while macOS's
/// protection is on. Each has the words it may not be given; for the others the sandbox is enough.
const PROGRAMS: &[(&str, &str, &[&str])] = &[
    ("cat", "/bin/cat", &[]),
    ("cmp", "/usr/bin/cmp", &[]),
    ("date", "/bin/date", &[]),
    ("df", "/bin/df", &[]),
    ("diff", "/usr/bin/diff", &[]),
    ("du", "/usr/bin/du", &[]),
    ("file", "/usr/bin/file", &[]),
    ("find", "/usr/bin/find", &["-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf", "-fls"]),
    ("grep", "/usr/bin/grep", &[]),
    ("head", "/usr/bin/head", &[]),
    ("ls", "/bin/ls", &[]),
    ("md5", "/sbin/md5", &[]),
    ("pwd", "/bin/pwd", &[]),
    ("stat", "/usr/bin/stat", &[]),
    ("sw_vers", "/usr/bin/sw_vers", &[]),
    ("tail", "/usr/bin/tail", &[]),
    ("uname", "/usr/bin/uname", &[]),
    ("wc", "/usr/bin/wc", &[]),
    ("which", "/usr/bin/which", &[]),
    ("whoami", "/usr/bin/whoami", &[]),
];

/// The programs that write: each path they are given must be in a folder marked for the model. `trash` is Coqui's own.
const WRITERS: &[(&str, &str, &[&str])] = &[
    ("cp", "/bin/cp", &[]),
    ("mkdir", "/bin/mkdir", &["-m"]),
    ("mv", "/bin/mv", &[]),
    ("rmdir", "/bin/rmdir", &[]),
    // their values would be read as paths
    ("touch", "/usr/bin/touch", &["-A", "-d", "-r", "-t"]),
    ("trash", "trash", &[]),
];

/// The places in the home folder no command reads: keys and tokens, keychains, and what browsers, Mail and Messages keep.
const REFUSED_IN_HOME: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".config/gh",
    ".config/gcloud",
    "Library/Keychains",
    "Library/Cookies",
    "Library/Mail",
    "Library/Messages",
    "Library/Safari",
    "Library/Containers/com.apple.Safari",
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Firefox",
    "Library/Application Support/BraveSoftware",
    "Library/Application Support/Arc",
    "Library/Application Support/Microsoft Edge",
];

/// Where commands run, and what they may not read besides `REFUSED_IN_HOME` and `.env` files.
#[derive(Debug, Clone)]
pub struct Sandbox {
    pub home: PathBuf,
    /// Coqui's own folder and its vaults (each with the files SQLite keeps beside it).
    pub refused: Vec<PathBuf>,
    /// Whether the writing programs and `write_file` may be used.
    pub writes: bool,
}

impl Sandbox {
    pub fn new(home: PathBuf, app_dir: Option<PathBuf>, vaults: impl IntoIterator<Item = PathBuf>) -> Sandbox {
        let mut refused: Vec<PathBuf> = app_dir.into_iter().collect();
        for vault in vaults {
            for end in ["", "-wal", "-shm", "-journal"] {
                let mut p = vault.clone().into_os_string();
                p.push(end);
                refused.push(p.into());
            }
        }
        Sandbox { home, refused, writes: false }
    }

    /// The same, with writing in marked folders.
    pub fn writing(mut self) -> Sandbox {
        self.writes = true;
        self
    }

    /// Every refused place, as the sandbox sees it: its real path, symlinks resolved, and the path as given when that differs.
    fn refused_paths(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let given = REFUSED_IN_HOME.iter().map(|p| self.home.join(p)).chain(self.refused.iter().cloned());
        for p in given {
            if let Ok(real) = std::fs::canonicalize(&p) {
                if !out.contains(&real) {
                    out.push(real);
                }
            }
            if p.is_absolute() && !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }
}

/// The sandbox's rules: macOS's own base, which a program needs to start at all, then reading anywhere but the refused
/// places (`R0`, `R1`… given as parameters, so no path is ever written into the rules), and starting only the listed
/// programs. Nothing allows writing or the network, so neither is allowed.
fn profile(refused: usize) -> String {
    let mut p = String::from("(version 1)\n(deny default)\n(import \"system.sb\")\n(allow file-read*)\n");
    for i in 0..refused {
        p.push_str(&format!("(deny file-read* (subpath (param \"R{i}\")))\n"));
    }
    p.push_str("(deny file-read* (regex #\"/\\.env(\\.[^/]*)?$\"))\n(allow process-exec");
    for (_, path, _) in PROGRAMS {
        p.push_str(&format!(" (literal \"{path}\")"));
    }
    p.push_str(")\n");
    p
}

/// The program to run and its arguments, or why not: a name on the list (or its full path), no barred word, and `~` read
/// as the home folder. The writing programs are on the list when `writes`.
pub(crate) fn check(argv: &[String], home: &Path, writes: bool) -> Result<(&'static str, Vec<String>), String> {
    let Some(first) = argv.first() else {
        return Err("run: the command is empty".into());
    };
    let listed = PROGRAMS.iter().chain(if writes { WRITERS } else { &[] });
    let Some((name, path, barred)) = listed.into_iter().find(|(name, path, _)| first == name || first == path) else {
        let more = if writes { format!(", and to write: {}", writer_names()) } else { String::new() };
        return Err(format!("run: '{first}' is not allowed. Allowed: {}{more}.", names()));
    };
    let mut args = Vec::with_capacity(argv.len() - 1);
    for arg in &argv[1..] {
        if barred.contains(&arg.as_str()) {
            return Err(format!("run: {name} may not be given {arg}"));
        }
        args.push(if arg == "~" {
            home.display().to_string()
        } else if let Some(rest) = arg.strip_prefix("~/") {
            home.join(rest).display().to_string()
        } else {
            arg.clone()
        });
    }
    Ok((path, args))
}

fn names() -> String {
    PROGRAMS.iter().map(|(name, _, _)| *name).collect::<Vec<_>>().join(", ")
}

fn writer_names() -> String {
    WRITERS.iter().map(|(name, _, _)| *name).collect::<Vec<_>>().join(", ")
}

fn is_writer(program: &str) -> bool {
    WRITERS.iter().any(|(_, path, _)| *path == program)
}

/// The `llm` group's number, from the system; an error says there is no such group yet.
fn llm_gid() -> Result<u32, String> {
    static GID: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    GID.get_or_init(|| {
        let out = Command::new("/usr/bin/id").args(["-g", LLM]).output().ok()?;
        String::from_utf8_lossy(&out.stdout).trim().parse().ok().filter(|_| out.status.success())
    })
    .ok_or_else(|| format!("run: there is no {LLM} user on this Mac, so nothing can be written (see SHELL.design.md)"))
}

/// The marked folder `path` is in: the highest folder above it (or its nearest folder that exists), itself included, whose
/// group is `llm` all the way down, after symlinks are followed. Not your home folder or `/`, and not one holding a
/// refused place.
fn marked_root(path: &Path, gid: u32, sb: &Sandbox) -> Result<PathBuf, String> {
    use std::os::unix::fs::MetadataExt;
    let shown = path.display();
    if !path.is_absolute() {
        return Err(format!("run: '{shown}' is not a full path; writing takes paths such as ~/folder/file"));
    }
    let mut at = path;
    let real = loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            break real;
        }
        at = at.parent().ok_or_else(|| format!("run: '{shown}' is nowhere"))?;
    };
    let dir = if real.is_dir() { real } else { real.parent().map(Path::to_path_buf).unwrap_or(real) };
    let group = |p: &Path| std::fs::metadata(p).map(|m| m.gid()).ok();
    if group(&dir) != Some(gid) {
        return Err(format!("run: '{shown}' is not in a folder marked for you (one whose group is {LLM})"));
    }
    let mut root = dir;
    while let Some(up) = root.parent().filter(|up| group(up) == Some(gid)) {
        root = up.to_path_buf();
    }
    let home = std::fs::canonicalize(&sb.home).unwrap_or_else(|_| sb.home.clone());
    if root == Path::new("/") || root == home || sb.refused_paths().iter().any(|r| r.starts_with(&root)) {
        return Err(format!("run: '{}' is marked for you, but too widely to be written in", root.display()));
    }
    Ok(root)
}

/// The marked folders a writing command's paths are in, each once; every word that is not a flag is a path.
fn marked_roots(args: &[String], sb: &Sandbox) -> Result<Vec<PathBuf>, String> {
    let gid = llm_gid()?;
    let (mut roots, mut flags) = (Vec::new(), true);
    for arg in args {
        if flags && arg == "--" {
            flags = false;
        } else if !(flags && arg.starts_with('-')) {
            let root = marked_root(Path::new(arg), gid, sb)?;
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    if roots.is_empty() {
        return Err("run: there is no path to write".into());
    }
    Ok(roots)
}

/// The rules for writing: as for reading, and writing too, but only inside the marked folders (`W0`, `W1`…) and never in a
/// refused place, and starting only `program`.
fn write_profile(refused: usize, roots: usize, program: &str) -> String {
    let mut p = String::from("(version 1)\n(deny default)\n(import \"system.sb\")\n(allow file-read*)\n");
    for i in 0..refused {
        p.push_str(&format!("(deny file-read* (subpath (param \"R{i}\")))\n"));
    }
    p.push_str("(deny file-read* (regex #\"/\\.env(\\.[^/]*)?$\"))\n");
    for i in 0..roots {
        p.push_str(&format!("(allow file-write* (subpath (param \"W{i}\")))\n"));
    }
    for i in 0..refused {
        p.push_str(&format!("(deny file-write* (subpath (param \"R{i}\")))\n"));
    }
    p.push_str(&format!("(allow process-exec (literal \"{program}\"))\n"));
    p
}

/// Run a writing `program` as `llm`, through the one sudoers rule that allows it (`sandbox-exec` as `llm`, and nothing
/// else), allowed to write in `roots` only. `input` goes to its input.
fn as_llm(program: &str, args: &[String], roots: &[PathBuf], sb: &Sandbox, input: Option<Vec<u8>>, timeout: Duration, stop: &StopToken) -> Result<ToolOutcome, String> {
    let refused = sb.refused_paths();
    let mut cmd = Command::new(SUDO);
    cmd.args(["-n", "-u", LLM, SANDBOX, "-p"]).arg(write_profile(refused.len(), roots.len(), program));
    for (i, p) in refused.iter().enumerate() {
        cmd.arg("-D").arg(format!("R{i}={}", p.display()));
    }
    for (i, p) in roots.iter().enumerate() {
        cmd.arg("-D").arg(format!("W{i}={}", p.display()));
    }
    cmd.arg(program).args(args).current_dir("/");
    let mut outcome = collect(cmd, input, timeout, stop)?;
    if outcome.text.contains("sudo: a password is required") {
        outcome.text = format!("Not run: Coqui may not run commands as {LLM} (its sudoers rule is missing; see SHELL.design.md)");
    }
    Ok(outcome)
}

/// `trash`, done by Coqui: each path is moved, as `llm`, into `.coqui-trash` in its marked folder, under a name that starts
/// with when, so that it can be got back. A marked folder itself is not trashed.
fn trash(args: &[String], sb: &Sandbox, stop: &StopToken) -> Result<ToolOutcome, String> {
    let gid = llm_gid()?;
    let mut said = String::new();
    for arg in args.iter().filter(|a| !a.starts_with('-')) {
        let path = Path::new(arg);
        let root = marked_root(path, gid, sb)?;
        if std::fs::canonicalize(path).is_ok_and(|p| p == root) {
            return Err(format!("run: '{arg}' is the marked folder itself, and is not trashed"));
        }
        let name = path.file_name().ok_or_else(|| format!("run: '{arg}' has no name"))?.to_string_lossy();
        let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let bin = root.join(TRASH_DIR);
        let to = bin.join(format!("{}.{:09}-{name}", when.as_secs(), when.subsec_nanos()));
        let roots = [root];
        let made = as_llm("/bin/mkdir", &["-p".into(), bin.display().to_string()], &roots, sb, None, TIMEOUT, stop)?;
        if !made.ok {
            return Ok(made);
        }
        let moved = as_llm("/bin/mv", &[arg.clone(), to.display().to_string()], &roots, sb, None, TIMEOUT, stop)?;
        if !moved.ok {
            return Ok(moved);
        }
        said.push_str(&format!("{arg} → {}\n", to.display()));
    }
    if said.is_empty() {
        return Err("run: there is nothing to trash".into());
    }
    Ok(ToolOutcome::ok(format!("[exit 0]\nmoved to the trash, from where it can be got back:\n{said}")))
}

/// Run `program` under the sandbox in the home folder, with no environment but `PATH`, nothing on its input, and its output
/// and errors together, killed at the deadline or when the turn is stopped. `sandbox-exec` becomes the program, so killing
/// the one process kills the command.
fn sandboxed(program: &str, args: &[String], sb: &Sandbox, timeout: Duration, stop: &StopToken) -> Result<ToolOutcome, String> {
    let refused = sb.refused_paths();
    let mut cmd = Command::new(SANDBOX);
    cmd.arg("-p").arg(profile(refused.len()));
    for (i, p) in refused.iter().enumerate() {
        cmd.arg("-D").arg(format!("R{i}={}", p.display()));
    }
    cmd.arg(program).args(args).current_dir(&sb.home);
    collect(cmd, None, timeout, stop)
}

/// Start `cmd` with no environment but `PATH` and `LANG`, `input` (or nothing) on its input and its output and errors
/// together, and wait for it, stopping it at the deadline or when the turn is stopped: asked first (`TERM`, which `sudo`
/// passes on to a command it runs as another user, whom we may not signal), then made to (`KILL`).
fn collect(mut cmd: Command, input: Option<Vec<u8>>, timeout: Duration, stop: &StopToken) -> Result<ToolOutcome, String> {
    let (mut reader, writer) = std::io::pipe().map_err(|e| format!("run: {e}"))?;
    cmd.env_clear()
        .env("PATH", PATH)
        .env("LANG", "en_US.UTF-8")
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(writer.try_clone().map_err(|e| format!("run: {e}"))?)
        .stderr(writer);
    let mut child = cmd.spawn().map_err(|e| format!("run: could not start the sandbox: {e}"))?;
    drop(cmd); // our copies of the pipe's writing end, so that its end can be seen
    if let (Some(bytes), Some(mut to)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = to.write_all(&bytes);
        });
    }

    let collector = std::thread::spawn(move || {
        let (mut out, mut cut) = (Vec::new(), false);
        let mut buf = [0u8; 65536];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let room = MAX_OUTPUT.saturating_sub(out.len());
            cut |= n > room;
            out.extend_from_slice(&buf[..n.min(room)]);
        }
        (out, cut)
    });

    let deadline = Instant::now() + timeout;
    let (mut why_killed, mut kill_at) = (None, None);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("run: {e}"))? {
            break status;
        }
        let now = Instant::now();
        if why_killed.is_none() && (now >= deadline || stop.stop_requested()) {
            why_killed = Some(if stop.stop_requested() {
                "[killed: the turn was stopped]".to_string()
            } else {
                format!("[killed: it ran over {} seconds]", timeout.as_secs_f32())
            });
            let _ = Command::new("/bin/kill").args(["-TERM", &child.id().to_string()]).status();
            kill_at = Some(now + Duration::from_millis(500));
        }
        if kill_at.is_some_and(|t| now >= t) {
            let _ = child.kill();
            kill_at = None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let (out, cut) = collector.join().unwrap_or_default();
    let mut text = String::from_utf8_lossy(&out).into_owned();
    if cut {
        text.push_str("\n[output cut at 1 MB]");
    }
    let head = match (&why_killed, status.code()) {
        (Some(why), _) => why.clone(),
        (None, Some(code)) => format!("[exit {code}]"),
        (None, None) => "[killed by a signal]".to_string(),
    };
    Ok(ToolOutcome { text: format!("{head}\n{text}"), ok: why_killed.is_none() && status.success() })
}

/// The `run` tool. `told` hears each command and what came of it (cut as the model is given it), for the chat to show.
/// A command the same as the one just before it is not run again: its output is already there.
pub fn run_tool(sb: Sandbox, told: impl Fn(&str, &str) + Send + Sync + 'static) -> ToolSpec {
    let writing = if sb.writes {
        format!(
            " To write, there are also: {}. They work only inside folders the user marked for you, and every path they \
             are given must be a full one (~/folder/file or /Users/Shared/folder/file) in such a folder. trash moves \
             things into the folder's {TRASH_DIR}, from where they can be got back; there is no rm. To write a file's \
             text, use write_file.",
            writer_names()
        )
    } else {
        " The command cannot write.".to_string()
    };
    let description = format!(
        "Run one command on this Mac and get its exit status and output. To read, the programs are: {}. There is no \
         shell: pipes, redirects, `;`, `$VAR` and `*` do not work (to find files by name, use find DIR -name '*.pdf'), \
         but ~ is the home folder and quotes group words. find may not be given -exec or -delete. No command reaches \
         the network or reads keys, keychains, browser data, .env files or Coqui's vaults.{writing} A command is \
         stopped after {} seconds, and output over {} KB is cut.",
        names(),
        TIMEOUT.as_secs(),
        MAX_RESULT / 1024
    );
    let sb_writes = sb.writes;
    let last: Mutex<Option<Vec<String>>> = Mutex::new(None);
    let run = move |args: &serde_json::Value, stop: StopToken| -> Result<ToolOutcome, teke::error::ToolError> {
        let command = args.get("command").and_then(|c| c.as_str()).unwrap_or("").to_string();
        let outcome = (|| {
            let argv = split(&command)?;
            let (program, args) = check(&argv, &sb.home, sb.writes)?;
            let mut last = last.lock().map_err(|_| "run: poisoned".to_string())?;
            if last.as_deref() == Some(argv.as_slice()) {
                return Ok(ToolOutcome::failed(
                    "Not run: this is the command you just ran, and its output is above. Run another, or answer.",
                ));
            }
            *last = Some(argv);
            if program == "/usr/bin/which" {
                return Ok(which(&args));
            }
            if program == "trash" {
                return trash(&args, &sb, &stop);
            }
            if is_writer(program) {
                let roots = marked_roots(&args, &sb)?;
                return as_llm(program, &args, &roots, &sb, None, TIMEOUT, &stop);
            }
            sandboxed(program, &args, &sb, TIMEOUT, &stop)
        })()
        .unwrap_or_else(ToolOutcome::failed);
        let shown: String = outcome.text.chars().take(MAX_RESULT).collect();
        told(&command, &shown);
        Ok(outcome)
    };
    ToolSpec {
        name: "run".into(),
        description,
        arguments_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "The command line, such as: ls -la ~/Downloads" }
            },
            "required": ["command"]
        }),
        output_schema: serde_json::Value::Null,
        pure: false,
        effect: if sb_writes { ToolEffect::Stateful } else { ToolEffect::ReadOnly },
        // ours kills the command first; the executor's is the backstop
        timeout: TIMEOUT + Duration::from_secs(2),
        max_result_chars: MAX_RESULT,
        run: Arc::new(run),
    }
}

/// `write_file`: a file's text, written (or added to its end) as `llm`, by `tee`, in a folder marked for the model.
pub fn write_file_tool(sb: Sandbox, told: impl Fn(&str, &str) + Send + Sync + 'static) -> ToolSpec {
    let run = move |args: &serde_json::Value, stop: StopToken| -> Result<ToolOutcome, teke::error::ToolError> {
        let raw = args.get("path").and_then(|p| p.as_str()).unwrap_or("").to_string();
        let text = args.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string();
        let append = args.get("append").and_then(|a| a.as_bool()).unwrap_or(false);
        let outcome = (|| {
            let path = match raw.strip_prefix("~/") {
                Some(rest) => sb.home.join(rest),
                None => PathBuf::from(&raw),
            };
            let roots = marked_roots(&[path.display().to_string()], &sb)?;
            if !path.parent().is_some_and(Path::is_dir) {
                return Err(format!("write_file: the folder of '{raw}' does not exist; make it with mkdir first"));
            }
            let mut words = Vec::new();
            if append {
                words.push("-a".to_string());
            }
            words.push(path.display().to_string());
            let mut out = as_llm(TEE, &words, &roots, &sb, Some(text.clone().into_bytes()), TIMEOUT, &stop)?;
            if out.ok {
                // tee says the text again: it is not news
                out.text = format!("[exit 0]\n{} {} bytes to {raw}", if append { "added" } else { "wrote" }, text.len());
            }
            Ok(out)
        })()
        .unwrap_or_else(ToolOutcome::failed);
        let shown: String = outcome.text.chars().take(MAX_RESULT).collect();
        told(&format!("path={raw:?}, {} bytes{}", text.len(), if append { ", append" } else { "" }), &shown);
        Ok(outcome)
    };
    ToolSpec {
        name: "write_file".into(),
        description: format!(
            "Write a file's text, replacing what it held, or adding to its end with append. Only inside a folder the \
             user marked for you, with a full path (~/folder/file); the folder must exist. It is stopped after {} seconds.",
            TIMEOUT.as_secs()
        ),
        arguments_schema: serde_json::json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "The file, such as ~/Projects/scratch/notes.txt" },
                "text": { "type": "string", "description": "What the file is to hold" },
                "append": { "type": "boolean", "description": "Add to the end instead of replacing" }
            },
            "required": ["path", "text"]
        }),
        output_schema: serde_json::Value::Null,
        pure: false,
        effect: ToolEffect::Stateful,
        timeout: TIMEOUT + Duration::from_secs(2),
        max_result_chars: MAX_RESULT,
        run: Arc::new(run),
    }
}

/// Words, as a shell would split them but with nothing else of a shell: spaces separate, quotes group, a backslash keeps
/// the next character as it is. What a shell would read as more than words (a pipe, a redirect, `;`, `&&`, `$VAR`, `$(...)`,
/// a backquote, an unquoted `*`) is refused, so the model hears there is no shell instead of having it passed on as words.
pub(crate) fn split(command: &str) -> Result<Vec<String>, String> {
    let (mut out, mut word, mut in_word, mut quote) = (Vec::new(), String::new(), false, None::<char>);
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        let expands = c == '`' || (c == '$' && chars.peek().is_some_and(|n| n.is_alphanumeric() || "_{(".contains(*n)));
        if quote != Some('\'') && expands {
            return Err(no_shell(if c == '`' { "`" } else { "$" }));
        }
        if quote.is_none() {
            if let Some(op) = ["||", "&&", "2>&1", "2>", "&>", ">>", "|", ";", "&", ">", "<", "*"].iter().find(|op| {
                let mut ahead = std::iter::once(c).chain(chars.clone());
                op.chars().all(|o| ahead.next() == Some(o))
            }) {
                return Err(no_shell(op));
            }
        }
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => word.extend(chars.next()),
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                in_word = true;
            }
            (None, '\\') => {
                word.extend(chars.next());
                in_word = true;
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    out.push(std::mem::take(&mut word));
                }
                in_word = false;
            }
            (None, c) => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return Err("run: a quote is not closed".into());
    }
    if in_word {
        out.push(word);
    }
    Ok(out)
}

/// `which`, answered here: under the sandbox the real one asks whether a file may be run, and is told no of all but the
/// list, so it finds only those. This looks in `PATH`'s folders for a file of the name with a bit to run it; nothing runs.
/// `-a` gives every one found, `-s` says nothing and only the status tells.
fn which(args: &[String]) -> ToolOutcome {
    let (all, silent) = (args.iter().any(|a| a == "-a"), args.iter().any(|a| a == "-s"));
    let names: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
    if names.is_empty() {
        return ToolOutcome::failed("[exit 1]\nusage: which [-as] program ...");
    }
    let (mut out, mut missing) = (String::new(), false);
    for name in names {
        use std::os::unix::fs::PermissionsExt;
        let found: Vec<PathBuf> = if name.contains('/') {
            Vec::new()
        } else {
            PATH.split(':')
                .map(|dir| Path::new(dir).join(name))
                .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))
                .collect()
        };
        missing |= found.is_empty();
        for p in found.iter().take(if all { usize::MAX } else { 1 }) {
            if !silent {
                out.push_str(&format!("{}\n", p.display()));
            }
        }
    }
    let code = i32::from(missing);
    ToolOutcome { text: format!("[exit {code}]\n{out}"), ok: code == 0 }
}

fn no_shell(op: &str) -> String {
    format!(
        "Not run: there is no shell, so {op} does nothing here. Run one command at a time, with no pipes, redirects, \
         ;, && or $; put a * meant for find or grep in quotes. The output and exit status come back without 2>/dev/null."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        split(s).unwrap()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coqui-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn run_in(sb: &Sandbox, command: &str) -> ToolOutcome {
        let argv = words(command);
        let (program, args) = check(&argv, &sb.home, false).unwrap();
        sandboxed(program, &args, sb, TIMEOUT, &StopToken::default()).unwrap()
    }

    #[test]
    fn words_are_split_with_quotes_and_nothing_else_of_a_shell() {
        assert_eq!(words(r#"ls -la "My Files" it\'s 'a b'"#), ["ls", "-la", "My Files", "it's", "a b"]);
        assert!(split("ls 'open").is_err());
    }

    #[test]
    fn what_a_shell_would_do_is_refused_and_said_so() {
        for (command, op) in [
            ("ls /opt/homebrew/bin/brew 2>/dev/null || echo no", "2>"),
            ("ls a || ls b", "||"),
            ("cat a | grep b", "|"),
            ("ls; pwd", ";"),
            ("ls && pwd", "&&"),
            ("cat a > b", ">"),
            ("ls -l &> out", "&>"),
            ("ls $HOME", "$"),
            ("ls \"$HOME/x\"", "$"),
            ("ls $(pwd)", "$"),
            ("ls `pwd`", "`"),
            ("ls ~/Downloads/*.pdf", "*"),
        ] {
            let why = split(command).unwrap_err();
            assert!(why.contains(&format!("so {op} does")), "{command}: {why}");
        }
        // quoted, or inside a word, they are only characters
        assert_eq!(words("grep 'a|b; $x > *' log"), ["grep", "a|b; $x > *", "log"]);
        assert_eq!(words("find . -name \"*.pdf\""), ["find", ".", "-name", "*.pdf"]);
        assert_eq!(words("grep \\| log"), ["grep", "|", "log"]);
        assert!(split("grep a x2>y").unwrap_err().contains("there is no shell"), "a shell reads it as a redirect too");
        assert_eq!(words("echo $ 5$"), ["echo", "$", "5$"]);
    }

    #[test]
    fn only_listed_programs_run_and_find_is_kept_from_running_others() {
        let home = Path::new("/Users/someone");
        assert!(check(&words("rm -rf x"), home, false).unwrap_err().contains("'rm' is not allowed"));
        assert!(check(&words("sudo ls"), home, false).is_err());
        assert!(check(&words("/usr/bin/env ls"), home, false).is_err());
        assert!(check(&words("find . -name x -exec rm {} \\;"), home, false).unwrap_err().contains("-exec"));
        assert!(check(&words("find . -delete"), home, false).is_err());
        assert_eq!(check(&words("/bin/ls ~ ~/Downloads ~x"), home, false).unwrap(), ("/bin/ls", vec!["/Users/someone".into(), "/Users/someone/Downloads".into(), "~x".into()]));
        // what the model is told is what runs
        for (name, path, _) in PROGRAMS {
            assert!(Path::new(path).is_file(), "{name} is not at {path}");
        }
    }

    #[test]
    fn the_sandbox_reads_but_refuses_its_places_and_never_writes() {
        let home = scratch("home");
        std::fs::write(home.join("note.txt"), "hello").unwrap();
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        std::fs::write(home.join(".ssh/id_ed25519"), "secret").unwrap();
        std::fs::write(home.join(".env"), "TOKEN=1").unwrap();
        std::fs::create_dir_all(home.join("vaults")).unwrap();
        std::fs::write(home.join("vaults/main.coqui"), "db").unwrap();
        let sb = Sandbox::new(home.clone(), None, [home.join("vaults/main.coqui")]);

        let read = run_in(&sb, "cat note.txt");
        assert!(read.ok && read.text.ends_with("hello"), "{read:?}");
        assert!(run_in(&sb, "ls /usr").ok);
        for refused in ["cat .ssh/id_ed25519", "ls ~/.ssh", "cat .env", "cat vaults/main.coqui"] {
            let out = run_in(&sb, refused);
            assert!(!out.ok && out.text.contains("Operation not permitted"), "{refused}: {out:?}");
        }
        // through a link, too: the sandbox sees where it goes
        std::os::unix::fs::symlink(home.join(".ssh"), home.join("innocent")).unwrap();
        assert!(!run_in(&sb, "cat innocent/id_ed25519").ok);

        // nothing writes, even what the list did not stop
        let out = sandboxed("/usr/bin/find", &[".".into(), "-maxdepth".into(), "0".into(), "-fprint".into(), "made".into()], &sb, TIMEOUT, &StopToken::default()).unwrap();
        assert!(!out.ok && !home.join("made").exists(), "{out:?}");
        // and nothing off the list starts
        let out = sandboxed("/usr/bin/touch", &["made".into()], &sb, TIMEOUT, &StopToken::default()).unwrap();
        assert!(!out.ok && !home.join("made").exists(), "{out:?}");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn every_listed_program_starts_in_the_sandbox() {
        let home = scratch("each");
        let sb = Sandbox::new(home.clone(), None, []);
        for (name, path, _) in PROGRAMS {
            let args: Vec<String> = match *name {
                "cat" | "head" | "tail" | "wc" | "file" | "md5" | "stat" | "ls" | "du" => vec!["/etc/hosts".into()],
                "cmp" | "diff" => vec!["/etc/hosts".into(), "/etc/hosts".into()],
                "find" => vec!["/etc/hosts".into()],
                "grep" => vec!["localhost".into(), "/etc/hosts".into()],
                "which" => vec!["ls".into()],
                _ => vec![],
            };
            let out = sandboxed(path, &args, &sb, TIMEOUT, &StopToken::default()).unwrap();
            assert!(out.ok, "{name}: {out:?}");
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn which_finds_what_is_on_the_path_and_not_only_the_list() {
        let found = which(&["ls".into()]);
        assert_eq!(found.text, "[exit 0]\n/bin/ls\n");
        let missing = which(&["ls".into(), "no-such-program-here".into()]);
        assert!(!missing.ok && missing.text.contains("/bin/ls"), "{missing:?}");
        assert!(!which(&["../bin/ls".into()]).ok, "a name, not a path");
        assert_eq!(which(&["-s".into(), "ls".into()]).text, "[exit 0]\n");
        // something not on the list, wherever this runs: sandbox-exec itself
        assert!(which(&["sandbox-exec".into()]).text.contains("/usr/bin/sandbox-exec"));
    }

    #[test]
    fn a_command_that_runs_on_is_killed_at_the_deadline() {
        let home = scratch("slow");
        std::fs::write(home.join("log"), "x\n").unwrap();
        let sb = Sandbox::new(home.clone(), None, []);
        let started = Instant::now();
        let out = sandboxed("/usr/bin/tail", &["-f".into(), "log".into()], &sb, Duration::from_millis(300), &StopToken::default()).unwrap();
        assert!(!out.ok && out.text.starts_with("[killed: it ran over"), "{out:?}");
        assert!(started.elapsed() < Duration::from_secs(3));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_same_command_twice_in_a_row_is_not_run_again() {
        let home = scratch("twice");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        let tool = run_tool(Sandbox::new(home.clone(), None, []), move |cmd, out| kept.lock().unwrap().push((cmd.to_string(), out.to_string())));
        let call = |c: &str| (tool.run)(&serde_json::json!({ "command": c }), StopToken::default()).unwrap();
        assert!(call("pwd").ok);
        let again = call("pwd");
        assert!(!again.ok && again.text.contains("you just ran"));
        assert!(call("whoami").ok && call("pwd").ok);
        assert!(!call("rm x").ok);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 5);
        assert!(seen[0].1.starts_with("[exit 0]"), "{seen:?}");
        assert!(seen[4].1.contains("'rm' is not allowed"));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Whether this Mac lets Coqui run commands as `llm`; the writing tests are skipped, and say so, when not.
    fn llm_ready() -> bool {
        let ok = Command::new(SUDO)
            .args(["-n", "-u", LLM, SANDBOX, "-p", "(version 1)(allow default)", "/usr/bin/true"])
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success());
        if !ok {
            eprintln!("skipped: Coqui may not run commands as {LLM} here");
        }
        ok
    }

    /// A folder in /Users/Shared marked for the model as a person would: group `llm`, which may write, and an ACL that
    /// lets its owner change what `llm` makes in it.
    fn marked(name: &str) -> PathBuf {
        let dir = PathBuf::from(format!("/Users/Shared/coqui-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        let me = String::from_utf8(Command::new("/usr/bin/id").arg("-un").output().unwrap().stdout).unwrap();
        let acl = format!(
            "user:{} allow list,add_file,search,add_subdirectory,delete_child,read,write,append,readattr,writeattr,\
             readextattr,writeextattr,readsecurity,delete,file_inherit,directory_inherit",
            me.trim()
        );
        for args in [vec!["/usr/bin/chgrp", LLM], vec!["/bin/chmod", "775"], vec!["/bin/chmod", "+a", &acl]] {
            let (program, rest) = args.split_first().unwrap();
            assert!(Command::new(program).args(rest).arg(&dir).status().unwrap().success(), "{args:?}");
        }
        dir
    }

    /// The marked folder's contents, as `llm` left them, are removed by its owner: what the ACL is for.
    fn unmark(dir: &Path) {
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writing_runs_as_llm_inside_a_marked_folder_and_you_may_change_what_it_makes() {
        if !llm_ready() {
            return;
        }
        use std::os::unix::fs::MetadataExt;
        let dir = marked("writes");
        let d = dir.display();
        let sb = Sandbox::new(scratch("writes-home"), None, []).writing();
        let tool = run_tool(sb.clone(), |_, _| {});
        let call = |c: String| (tool.run)(&serde_json::json!({ "command": c }), StopToken::default()).unwrap();
        for c in [format!("mkdir -p {d}/a/b"), format!("touch {d}/a/b/one"), format!("cp {d}/a/b/one {d}/two"), format!("mv {d}/two {d}/three")] {
            let out = call(c.clone());
            assert!(out.ok, "{c}: {}", out.text);
        }
        assert!(dir.join("a/b/one").is_file() && dir.join("three").is_file() && !dir.join("two").exists());
        let llm = std::fs::metadata(dir.join("three")).unwrap();
        assert_eq!(llm.gid(), llm_gid().unwrap(), "what llm makes keeps the folder's group");
        assert_ne!(llm.uid(), std::fs::metadata(&dir).unwrap().uid(), "and is llm's");

        let write = write_file_tool(sb.clone(), |_, _| {});
        let file = |path: String, text: &str, append: bool| {
            (write.run)(&serde_json::json!({ "path": path, "text": text, "append": append }), StopToken::default()).unwrap()
        };
        assert!(file(format!("{d}/notes.txt"), "first\n", false).ok);
        let out = file(format!("{d}/notes.txt"), "second\n", true);
        assert!(out.ok && out.text.contains("added 7 bytes"), "{}", out.text);
        {
            use std::io::Write;
            let mut mine = std::fs::OpenOptions::new().append(true).open(dir.join("notes.txt")).expect("you may change llm's file");
            mine.write_all(b"third\n").unwrap();
        }
        assert_eq!(std::fs::read_to_string(dir.join("notes.txt")).unwrap(), "first\nsecond\nthird\n");
        assert!(!file(format!("{d}/none/notes.txt"), "x", false).ok, "the folder must exist");

        let out = call(format!("trash {d}/three {d}/a/b/one"));
        assert!(out.ok, "{}", out.text);
        assert!(!dir.join("three").exists() && !dir.join("a/b/one").exists());
        let bin: Vec<_> = std::fs::read_dir(dir.join(TRASH_DIR)).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(bin.len(), 2, "{bin:?}");
        assert!(bin.iter().any(|n| n.ends_with("-three")) && bin.iter().any(|n| n.ends_with("-one")), "{bin:?}");
        assert!(call(format!("rmdir {d}/a/b")).ok && !dir.join("a/b").exists());
        assert!(call(format!("trash {d}")).text.contains("marked folder itself"));
        unmark(&dir);
    }

    #[test]
    fn writing_is_refused_outside_a_marked_folder_by_the_check_and_by_the_sandbox() {
        if !llm_ready() {
            return;
        }
        let dir = marked("refuses");
        let d = dir.display();
        let home = scratch("refuses-home");
        let sb = Sandbox::new(home.clone(), None, []).writing();
        let tool = run_tool(sb.clone(), |_, _| {});
        let call = |c: String| (tool.run)(&serde_json::json!({ "command": c }), StopToken::default()).unwrap().text;
        let outside = PathBuf::from(format!("/Users/Shared/coqui-shell-unmarked-{}", std::process::id()));
        let o = outside.display();
        assert!(call(format!("touch {o}")).contains("not in a folder marked"));
        assert!(call(format!("cp {d}/x {o}")).contains("not in a folder marked"), "every path is checked");
        assert!(call("touch notes".into()).contains("not a full path"));
        assert!(call("touch ~/notes".into()).contains("not in a folder marked"));
        assert!(call(format!("touch -t 202001010000 {d}/x")).contains("-t"));
        // a link inside the folder that leads out of it is followed, and refused
        std::os::unix::fs::symlink("/Users/Shared", dir.join("out")).unwrap();
        assert!(call(format!("touch {d}/out/coqui-shell-link-{}", std::process::id())).contains("not in a folder marked"));
        // and were the check got around, the sandbox still holds, though llm may write in /Users/Shared
        let out = as_llm("/usr/bin/touch", &[o.to_string()], &[dir.clone()], &sb, None, TIMEOUT, &StopToken::default()).unwrap();
        assert!(!out.ok && out.text.contains("not permitted"), "{}", out.text);
        assert!(!outside.exists());
        // reading does not write, even in a marked folder
        assert!(!Sandbox::new(home.clone(), None, []).writes);
        let reader = run_tool(Sandbox::new(home.clone(), None, []), |_, _| {});
        let text = (reader.run)(&serde_json::json!({ "command": format!("touch {d}/x") }), StopToken::default()).unwrap().text;
        assert!(text.contains("'touch' is not allowed"), "{text}");
        unmark(&dir);
        std::fs::remove_dir_all(home).unwrap();
    }
}
