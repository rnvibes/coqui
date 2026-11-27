//! The commands a chat may run (`coqui:shell: on`), each a command line in a real shell (`zsh`):
//!
//! - `run`, under macOS's sandbox and without asking: it reads whatever you may, but for a few places (keys, keychains,
//!   what browsers, Mail and Messages keep, `.env` files, Coqui's vaults); it writes nothing but a folder of its own that is
//!   gone when it ends, and reaches no network. The sandbox is what holds, so the shell need not be fenced.
//! - `run_as_me`, as you, after you say yes: for what `run` cannot do, such as `brew upgrade`. It has no time limit; the
//!   turn's stop ends it.
//!
//! Neither runs `sudo`: what needs an administrator, the model says, and you run.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use teke::tool::{StopToken, ToolEffect, ToolOutcome, ToolSpec};

/// How long a command in the sandbox may run.
pub const TIMEOUT: Duration = Duration::from_secs(15);
/// What of a command's output is kept; the model is given at most `MAX_RESULT` of it.
const MAX_OUTPUT: usize = 1 << 20;
const MAX_RESULT: usize = 8192;
const SANDBOX: &str = "/usr/bin/sandbox-exec";
const SHELL: &str = "/bin/zsh";
/// Where programs are looked for.
const PATH: &str = "/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";
/// How long the output is waited for once the shell has ended (something it started may still hold it).
const DRAIN: Duration = Duration::from_secs(1);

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
        Sandbox { home, refused }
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
/// places (`R0`, `R1`… given as parameters, so no path is ever written into the rules), starting programs, and writing only
/// in the command's own folder (`T`) and to `/dev/null`. Nothing allows the network, so it is not allowed.
fn profile(refused: usize) -> String {
    let mut p = String::from(
        "(version 1)\n(deny default)\n(import \"system.sb\")\n(allow file-read*)\n(allow process-exec)\n(allow process-fork)\n\
         (allow signal (target same-sandbox))\n(allow file-write-data (literal \"/dev/null\"))\n(allow file-write* (subpath (param \"T\")))\n",
    );
    for i in 0..refused {
        p.push_str(&format!("(deny file-read* (subpath (param \"R{i}\")))\n"));
    }
    p.push_str("(deny file-read* (regex #\"/\\.env(\\.[^/]*)?$\"))\n");
    p
}

/// Whether a command line names `sudo` as a word: neither tool runs it.
fn names_sudo(command: &str) -> bool {
    command.split(|c: char| c.is_whitespace() || ";&|()`$\"'".contains(c)).any(|w| w == "sudo")
}

const NO_SUDO: &str = "Not run: sudo is never run here. Tell the user the command, and they will run it.";

/// A folder of its own for one command in the sandbox, its real path, removed when this is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("coqui-run-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).map_err(|e| format!("run: {e}"))?;
        Ok(Scratch(std::fs::canonicalize(&dir).map_err(|e| format!("run: {e}"))?))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run `command` in the shell under the sandbox, in the home folder, stopped at `timeout` or when the turn is.
fn sandboxed(command: &str, sb: &Sandbox, timeout: Duration, stop: &StopToken) -> Result<ToolOutcome, String> {
    let scratch = Scratch::new()?;
    let refused = sb.refused_paths();
    let mut cmd = Command::new(SANDBOX);
    cmd.arg("-p").arg(profile(refused.len())).arg("-D").arg(format!("T={}", scratch.0.display()));
    for (i, p) in refused.iter().enumerate() {
        cmd.arg("-D").arg(format!("R{i}={}", p.display()));
    }
    cmd.args([SHELL, "-f", "-c", command]).current_dir(&sb.home);
    let tmp = format!("{}/", scratch.0.display());
    collect(cmd, &sb.home, Some(&tmp), Some(timeout), stop)
}

/// Run `command` in the shell as you, in the home folder, until it ends or the turn is stopped.
fn as_you(command: &str, home: &Path, stop: &StopToken) -> Result<ToolOutcome, String> {
    let mut cmd = Command::new(SHELL);
    cmd.args(["-f", "-c", command]).current_dir(home);
    let tmp = std::env::var("TMPDIR").ok();
    collect(cmd, home, tmp.as_deref(), None, stop)
}

/// Start `cmd` in a process group of its own, with no environment but what a shell needs, nothing on its input and its
/// output and errors together, and wait for it, stopping the whole group at the deadline or when the turn is stopped:
/// asked first (`TERM`), then made to (`KILL`).
fn collect(mut cmd: Command, home: &Path, tmp: Option<&str>, timeout: Option<Duration>, stop: &StopToken) -> Result<ToolOutcome, String> {
    let (mut reader, writer) = std::io::pipe().map_err(|e| format!("run: {e}"))?;
    cmd.env_clear().env("PATH", PATH).env("LANG", "en_US.UTF-8").env("HOME", home);
    for name in ["USER", "LOGNAME"] {
        if let Ok(v) = std::env::var(name) {
            cmd.env(name, v);
        }
    }
    if let Some(tmp) = tmp {
        // zsh's here-documents go in TMPPREFIX, Homebrew's work in HOMEBREW_TEMP
        cmd.env("TMPDIR", tmp).env("TMPPREFIX", format!("{tmp}zsh")).env("HOMEBREW_TEMP", tmp);
    }
    cmd.stdin(Stdio::null())
        .stdout(writer.try_clone().map_err(|e| format!("run: {e}"))?)
        .stderr(writer)
        .process_group(0);
    let mut child = cmd.spawn().map_err(|e| format!("run: could not start the shell: {e}"))?;
    drop(cmd); // our copies of the pipe's writing end, so that its end can be seen
    let group = format!("-{}", child.id());
    let signal = |sig: &str| {
        let _ = Command::new("/bin/kill").args([sig, "--", &group]).stderr(Stdio::null()).status();
    };

    let kept = Arc::new(Mutex::new((Vec::new(), false)));
    let (done_tx, done) = std::sync::mpsc::channel::<()>();
    let into = Arc::clone(&kept);
    std::thread::spawn(move || {
        let mut buf = [0u8; 65536];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut kept = into.lock().unwrap_or_else(|p| p.into_inner());
            let room = MAX_OUTPUT.saturating_sub(kept.0.len());
            kept.1 |= n > room;
            kept.0.extend_from_slice(&buf[..n.min(room)]);
        }
        let _ = done_tx.send(());
    });

    let deadline = timeout.map(|t| Instant::now() + t);
    let (mut why_killed, mut kill_at) = (None, None);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("run: {e}"))? {
            break status;
        }
        let now = Instant::now();
        let late = deadline.is_some_and(|d| now >= d);
        if why_killed.is_none() && (late || stop.stop_requested()) {
            why_killed = Some(if stop.stop_requested() {
                "[killed: the turn was stopped]".to_string()
            } else {
                format!("[killed: it ran over {} seconds]", timeout.unwrap_or_default().as_secs_f32())
            });
            signal("-TERM");
            kill_at = Some(now + Duration::from_millis(500));
        }
        if kill_at.is_some_and(|t| now >= t) {
            signal("-KILL");
            kill_at = None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // what the shell left running holds the output open: it is let go, and so is the rest of the group
    if done.recv_timeout(DRAIN).is_err() {
        signal("-KILL");
        let _ = done.recv_timeout(DRAIN);
    }
    let (out, cut) = std::mem::take(&mut *kept.lock().unwrap_or_else(|p| p.into_inner()));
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

/// The command a tool was given, and whether it is the one it was given just before: that one is not run again.
fn command_of(args: &serde_json::Value, last: &Mutex<Option<String>>) -> Result<String, String> {
    let command = args.get("command").and_then(|c| c.as_str()).unwrap_or("").trim().to_string();
    if command.is_empty() {
        return Err("run: the command is empty".into());
    }
    if names_sudo(&command) {
        return Err(NO_SUDO.into());
    }
    let mut last = last.lock().map_err(|_| "run: poisoned".to_string())?;
    if last.as_deref() == Some(command.as_str()) {
        return Err("Not run: this is the command you just ran, and its output is above. Run another, or answer.".into());
    }
    *last = Some(command.clone());
    Ok(command)
}

fn command_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "command": { "type": "string", "description": "The command line, run by zsh, such as: ls -la ~/Downloads | head" }
        },
        "required": ["command"]
    })
}

/// The `run` tool. `told` hears each command and what came of it (cut as the model is given it), for the chat to show.
pub fn run_tool(sb: Sandbox, told: impl Fn(&str, &str) + Send + Sync + 'static) -> ToolSpec {
    let description = format!(
        "Run a command line on this Mac, in zsh (pipes, &&, globs and $VARS work), inside a sandbox, without asking the \
         user, and get its exit status and output. It may read files, but not keys, keychains, browser or mail data, \
         .env files or Coqui's vaults. It cannot write files (but in $TMPDIR, emptied after) or reach the network. It is \
         stopped after {} seconds, and output over {} KB is cut. For what it cannot do, such as installing or updating \
         software, use run_as_me.",
        TIMEOUT.as_secs(),
        MAX_RESULT / 1024
    );
    let last = Mutex::new(None);
    let run = move |args: &serde_json::Value, stop: StopToken| -> Result<ToolOutcome, teke::error::ToolError> {
        let given = args.get("command").and_then(|c| c.as_str()).unwrap_or("").to_string();
        let outcome = command_of(args, &last).and_then(|c| sandboxed(&c, &sb, TIMEOUT, &stop)).unwrap_or_else(ToolOutcome::failed);
        told(&given, &outcome.text.chars().take(MAX_RESULT).collect::<String>());
        Ok(outcome)
    };
    ToolSpec {
        name: "run".into(),
        description,
        arguments_schema: command_schema(),
        output_schema: serde_json::Value::Null,
        pure: false,
        effect: ToolEffect::ReadOnly,
        // ours kills the command first; the executor's is the backstop
        timeout: TIMEOUT + Duration::from_secs(2),
        max_result_chars: MAX_RESULT,
        run: Arc::new(run),
    }
}

/// The `run_as_me` tool: the command runs as you, once `ask` says you said yes to it (`Err` is why not).
pub fn run_as_me_tool(
    home: PathBuf,
    ask: impl Fn(&str) -> Result<(), String> + Send + Sync + 'static,
    told: impl Fn(&str, &str) + Send + Sync + 'static,
) -> ToolSpec {
    let description = format!(
        "Run a command line as the user, with all their rights, outside the sandbox, in zsh: for what run cannot do, \
         such as brew update, brew upgrade, or changing files. The user is asked first and may say no; ask for one \
         thing at a time. It has no time limit. Never use sudo: when something needs an administrator, tell the user \
         the command and let them run it. Output over {} KB is cut.",
        MAX_RESULT / 1024
    );
    let last = Mutex::new(None);
    let run = move |args: &serde_json::Value, stop: StopToken| -> Result<ToolOutcome, teke::error::ToolError> {
        let given = args.get("command").and_then(|c| c.as_str()).unwrap_or("").to_string();
        let outcome = command_of(args, &last)
            .and_then(|c| ask(&c).map(|()| c))
            .and_then(|c| as_you(&c, &home, &stop))
            .unwrap_or_else(ToolOutcome::failed);
        told(&given, &outcome.text.chars().take(MAX_RESULT).collect::<String>());
        Ok(outcome)
    };
    ToolSpec {
        name: "run_as_me".into(),
        description,
        arguments_schema: command_schema(),
        output_schema: serde_json::Value::Null,
        pure: false,
        effect: ToolEffect::Stateful,
        // no deadline: the stop ends it
        timeout: Duration::ZERO,
        max_result_chars: MAX_RESULT,
        run: Arc::new(run),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("coqui-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn run_in(sb: &Sandbox, command: &str) -> ToolOutcome {
        sandboxed(command, sb, TIMEOUT, &StopToken::default()).unwrap()
    }

    #[test]
    fn the_sandbox_has_a_real_shell_that_reads_but_refuses_its_places_and_writes_nothing() {
        let home = scratch("home");
        std::fs::write(home.join("note.txt"), "hello").unwrap();
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        std::fs::write(home.join(".ssh/id_ed25519"), "secret").unwrap();
        std::fs::write(home.join(".env"), "TOKEN=1").unwrap();
        std::fs::create_dir_all(home.join("vaults")).unwrap();
        std::fs::write(home.join("vaults/main.coqui"), "db").unwrap();
        let sb = Sandbox::new(home.clone(), None, [home.join("vaults/main.coqui")]);

        let read = run_in(&sb, "cat note.txt | tr a-z A-Z && ls *.txt ~/note.txt 2>/dev/null; echo $HOME");
        assert!(read.ok && read.text.contains("HELLO") && read.text.contains(&home.display().to_string()), "{read:?}");
        let here = run_in(&sb, "cat <<EOF\nmade in its own folder\nEOF");
        assert!(here.ok && here.text.contains("made in its own folder"), "{here:?}");
        for refused in ["cat .ssh/id_ed25519", "ls ~/.ssh", "cat .env", "cat vaults/main.coqui"] {
            let out = run_in(&sb, refused);
            assert!(!out.ok && out.text.contains("ermitted"), "{refused}: {out:?}");
        }
        // through a link, too: the sandbox sees where it goes
        std::os::unix::fs::symlink(home.join(".ssh"), home.join("innocent")).unwrap();
        assert!(!run_in(&sb, "cat innocent/id_ed25519").ok);
        // nothing is written, however it is asked for
        for write in ["echo x > made", "touch made", "cp note.txt made", "mv note.txt made", "rm note.txt", "find . -name note.txt -delete"] {
            run_in(&sb, write);
            assert!(!home.join("made").exists() && home.join("note.txt").is_file(), "{write}");
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_sandbox_reaches_no_network() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let sb = Sandbox::new(scratch("net"), None, []);
        let out = run_in(&sb, &format!("curl -sS --max-time 3 http://127.0.0.1:{port}/"));
        assert!(!out.ok, "{out:?}");
        assert!(listener.accept().is_err(), "nothing reached the listener");
    }

    #[test]
    fn a_command_that_runs_on_is_killed_at_the_deadline_with_what_it_started() {
        let sb = Sandbox::new(scratch("slow"), None, []);
        let started = Instant::now();
        let out = sandboxed("sleep 30 | cat; echo never", &sb, Duration::from_millis(300), &StopToken::default()).unwrap();
        assert!(!out.ok && out.text.starts_with("[killed: it ran over") && !out.text.contains("never"), "{out:?}");
        assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
        // and one that leaves something running is not waited for
        let started = Instant::now();
        let out = sandboxed("sleep 30 & echo left", &sb, TIMEOUT, &StopToken::default()).unwrap();
        assert!(out.ok && out.text.contains("left"), "{out:?}");
        assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    fn the_same_command_twice_in_a_row_is_not_run_again_and_sudo_never_is() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        let tool = run_tool(Sandbox::new(scratch("twice"), None, []), move |cmd, out| kept.lock().unwrap().push((cmd.to_string(), out.to_string())));
        let call = |c: &str| (tool.run)(&serde_json::json!({ "command": c }), StopToken::default()).unwrap();
        assert!(call("pwd").ok);
        let again = call("pwd");
        assert!(!again.ok && again.text.contains("you just ran"));
        assert!(call("whoami").ok && call("pwd").ok);
        for c in ["sudo ls", "ls && sudo -n true", "echo hi | (sudo tee x)"] {
            assert_eq!(call(c).text, NO_SUDO, "{c}");
        }
        assert!(call("echo sudoku").ok, "a word with sudo in it is not sudo");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 8);
        assert!(seen[0].1.starts_with("[exit 0]"), "{seen:?}");
    }

    #[test]
    fn run_as_me_asks_first_and_runs_as_you_only_on_a_yes() {
        let home = scratch("as-me");
        let answer = Arc::new(Mutex::new(Err("No".to_string())));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (a, q) = (Arc::clone(&answer), Arc::clone(&asked));
        let tool = run_as_me_tool(home.clone(), move |c| {
            q.lock().unwrap().push(c.to_string());
            a.lock().unwrap().clone()
        }, |_, _| {});
        let call = |c: &str| (tool.run)(&serde_json::json!({ "command": c }), StopToken::default()).unwrap();
        let no = call("echo made > made");
        assert!(!no.ok && no.text == "No" && !home.join("made").exists(), "{no:?}");
        *answer.lock().unwrap() = Ok(());
        let yes = call("echo made > made && cat made");
        assert!(yes.ok && yes.text.contains("made") && home.join("made").is_file(), "it writes, outside any sandbox: {yes:?}");
        assert_eq!(call("sudo rm made").text, NO_SUDO);
        assert_eq!(asked.lock().unwrap().as_slice(), ["echo made > made", "echo made > made && cat made"], "sudo is not even asked about");
        assert_eq!(tool.timeout, Duration::ZERO, "no deadline");
        std::fs::remove_dir_all(home).unwrap();
    }
}
