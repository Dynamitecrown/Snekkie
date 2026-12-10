//! A shell on this computer, in a pseudo-terminal: ConPTY on Windows,
//! openpty on Linux and macOS. alacritty_terminal already ships both, so
//! this only drives its `tty` module; its bytes go through the same
//! [`Sink`] as every remote session.

use std::collections::HashMap;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite, Options, Pty, Shell};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::mpsc::error::TryRecvError;

use super::{Command, Link, Sink};
use crate::profiles::Profile;

/// How long the worker sleeps when the shell has nothing to say.
// shortcut: sleep-polls instead of registering with a polling::Poller; upgrade if idle CPU or typing lag shows up.
const IDLE: Duration = Duration::from_millis(5);

/// Linux reports EIO on the terminal once the shell exits, just before the
/// exit itself is seen. How long to wait for that exit before calling it an error.
const EXIT_GRACE: Duration = Duration::from_secs(1);

/// False in the Flatpak build: the sandbox has no shell of the host's to run.
pub fn available() -> bool {
    std::env::var_os("FLATPAK_ID").is_none()
}

/// The program a profile runs, by name, for tab titles and log names.
pub fn program_name(profile: &Profile) -> String {
    let program = profile.device.trim().trim_matches('"');
    if program.is_empty() {
        return "Shell".into();
    }
    Path::new(program).file_stem().map_or_else(|| program.into(), |stem| stem.to_string_lossy().into_owned())
}

/// The program and its arguments, as the session list shows them.
pub fn command_line(profile: &Profile) -> String {
    let program = profile.device.trim();
    let program = if program.is_empty() { "default shell" } else { program };
    match profile.host.trim() {
        "" => program.into(),
        args => format!("{program} {args}"),
    }
}

pub fn description(profile: &Profile) -> String {
    let mut text = format!("Local  {}", program_name(profile));
    if !profile.host.trim().is_empty() {
        text = format!("{text} {}", profile.host.trim());
    }
    if !profile.explorer_local.trim().is_empty() {
        text = format!("{text}  in {}", profile.explorer_local.trim());
    }
    text
}

/// The shells found on this computer, as (label, program, arguments).
/// Looked up once, since the form draws every frame.
pub fn default_shells() -> &'static [(&'static str, String, String)] {
    static SHELLS: std::sync::OnceLock<Vec<(&'static str, String, String)>> = std::sync::OnceLock::new();
    SHELLS.get_or_init(find_shells)
}

fn find_shells() -> Vec<(&'static str, String, String)> {
    let mut shells = Vec::new();
    if cfg!(windows) {
        let comspec = std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into());
        shells.push(("Command Prompt", comspec, String::new()));
        shells.push(("Windows PowerShell", windows_powershell(), "-NoLogo".into()));
        if let Some(pwsh) = on_path("pwsh.exe") {
            shells.push(("PowerShell 7", pwsh.to_string_lossy().into_owned(), "-NoLogo".into()));
        }
        if let Some(wsl) = on_path("wsl.exe") {
            shells.push(("WSL", wsl.to_string_lossy().into_owned(), String::new()));
        }
    } else {
        let mut seen = Vec::new();
        let login = std::env::var("SHELL").ok().filter(|shell| !shell.is_empty());
        for program in login.into_iter().chain(["/bin/bash", "/bin/zsh", "/bin/sh"].map(String::from)) {
            if Path::new(&program).exists() && !seen.contains(&program) {
                let label = match Path::new(&program).file_name().and_then(|name| name.to_str()) {
                    Some("bash") => "Bash",
                    Some("zsh") => "Zsh",
                    Some("fish") => "Fish",
                    Some("sh") => "sh",
                    _ => "Login shell",
                };
                shells.push((label, program.clone(), String::new()));
                seen.push(program);
            }
        }
    }
    shells
}

/// Found in an absolute PATH folder. A bare name would let Windows look in
/// Snekkie's own and current folders first.
fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// Windows PowerShell by full path, for the same reason.
fn windows_powershell() -> String {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe")
}

fn window_size((columns, lines): (u16, u16)) -> WindowSize {
    WindowSize { num_lines: lines.max(1), num_cols: columns.max(1), cell_width: 1, cell_height: 1 }
}

fn options(profile: &Profile) -> Options {
    let program = profile.device.trim();
    let args = profile.host.trim();
    let mut options = Options { drain_on_exit: true, ..Options::default() };
    // alacritty's own Windows default is a bare "powershell".
    #[cfg(windows)]
    let program = if program.is_empty() { windows_powershell() } else { program.to_string() };
    #[cfg(windows)]
    let program = program.as_str();
    if !program.is_empty() {
        #[cfg(windows)]
        let shell = {
            // alacritty pastes the program into the command line as it is, and
            // the arguments go raw so they read exactly as typed at a prompt.
            let program = if program.contains(' ') && !program.starts_with('"') {
                format!("\"{program}\"")
            } else {
                program.into()
            };
            Shell::new(program, if args.is_empty() { Vec::new() } else { vec![args.into()] })
        };
        // shortcut: arguments split on whitespace, no quoting; add a shell-words parser if someone needs spaces in one.
        #[cfg(not(windows))]
        let shell = Shell::new(program.into(), args.split_whitespace().map(String::from).collect());
        options.shell = Some(shell);
    }
    let folder = profile.explorer_local.trim();
    if !folder.is_empty() {
        options.working_directory = Some(folder.into());
    }
    #[cfg(not(windows))]
    {
        options.env = HashMap::from([("TERM".into(), super::TERM.into()), ("COLORTERM".into(), "truecolor".into())]);
    }
    #[cfg(windows)]
    {
        options.env = HashMap::new();
    }
    options
}

/// Open the pseudo-terminal and start the program in it. On Linux and macOS
/// this also returns a copy of the program's end of the terminal: macOS
/// discards output nobody has read yet once the last copy closes, so a
/// program that prints and exits at once would otherwise show nothing.
#[cfg(not(windows))]
fn open(options: &Options, size: WindowSize) -> std::io::Result<(Pty, Option<std::os::fd::OwnedFd>)> {
    use tty::ToWinsize;
    let pair = rustix_openpty::openpty(None, Some(&size.to_winsize()))?;
    let child_end = pair.user.try_clone()?;
    Ok((tty::from_fd(options, 0, pair.controller, pair.user)?, Some(child_end)))
}

#[cfg(windows)]
fn open(options: &Options, size: WindowSize) -> std::io::Result<(Pty, Option<()>)> {
    Ok((tty::new(options, size, 0)?, None))
}

/// Start the shell on its own thread. `size` is the terminal's (columns, lines).
pub fn start(profile: Profile, size: (u16, u16), sink: Arc<dyn Sink>) -> Link {
    let (link, commands) = Link::new();
    if !available() {
        sink.closed(Some("Local shells are not available in the Flatpak build".into()));
        return link;
    }
    let spawned = thread::Builder::new().name(format!("local {}", program_name(&profile))).spawn({
        let sink = sink.clone();
        move || {
            let folder = profile.explorer_local.trim();
            if !folder.is_empty() && !Path::new(folder).is_dir() {
                sink.closed(Some(format!("Folder not found: {folder}")));
                return;
            }
            match open(&options(&profile), window_size(size)) {
                // `_child_end` lives until the output is drained after the exit.
                Ok((pty, _child_end)) => {
                    sink.connected();
                    let reason = run(pty, commands, sink.as_ref());
                    sink.closed(reason);
                }
                Err(e) => sink.closed(Some(format!("Could not start {}: {e}", program_name(&profile)))),
            }
        }
    });
    if let Err(e) = spawned {
        sink.closed(Some(format!("Could not start the local shell worker: {e}")));
    }
    link
}

/// Pump the shell until it exits or the tab closes. Returns why it ended
/// (None = closed on purpose). Dropping the Pty ends the shell.
fn run(mut pty: Pty, mut commands: UnboundedReceiver<Command>, sink: &dyn Sink) -> Option<String> {
    let mut buf = vec![0u8; 64 * 1024];
    // Both ends are non-blocking: input the shell can't take yet waits here,
    // and the loop keeps reading meanwhile so a big paste the shell echoes can't jam.
    let mut pending: Vec<u8> = Vec::new();
    let mut read_failed: Option<(std::io::Error, Instant)> = None;
    loop {
        loop {
            match commands.try_recv() {
                Ok(Command::Write(bytes)) => pending.extend_from_slice(&bytes),
                Ok(Command::Resize { columns, lines }) => pty.on_resize(window_size((columns, lines))),
                Ok(Command::Break) => sink.notice("Break is not supported for local shells".into()),
                Ok(Command::Transfer(_) | Command::ShareConnection(_)) => {}
                Ok(Command::Close) | Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => break,
            }
        }
        let mut busy = false;
        if !pending.is_empty() {
            match pty.writer().write(&pending) {
                Ok(0) => {}
                Ok(n) => {
                    pending.drain(..n);
                    let _ = pty.writer().flush();
                    busy = true;
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                // Linux fails writes once the shell is gone; let its exit say why.
                Err(e) => {
                    pending.clear();
                    read_failed.get_or_insert((e, Instant::now()));
                }
            }
        }
        if read_failed.is_none() {
            // On Windows, Ok(0) means "nothing yet", not end of file: the
            // exit comes from next_child_event below.
            match pty.reader().read(&mut buf) {
                Ok(0) => {}
                Ok(n) => {
                    sink.data(&buf[..n]);
                    busy = true;
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                Err(e) => read_failed = Some((e, Instant::now())),
            }
        }
        if let Some(ChildEvent::Exited(status)) = pty.next_child_event() {
            if read_failed.is_none() {
                drain(&mut pty, &mut buf, sink);
            }
            return Some(match status.and_then(|status| status.code()) {
                Some(code) => format!("Process exited (code {code})"),
                None => "Process exited".into(),
            });
        }
        if let Some((e, at)) = &read_failed
            && at.elapsed() > EXIT_GRACE
        {
            return Some(format!("Shell error: {e}"));
        }
        if !busy {
            thread::sleep(IDLE);
        }
    }
}

/// Whatever the shell printed just before it exited.
fn drain(pty: &mut Pty, buf: &mut [u8], sink: &dyn Sink) {
    let deadline = Instant::now() + Duration::from_millis(200);
    while Instant::now() < deadline {
        match pty.reader().read(buf) {
            Ok(n) if n > 0 => sink.data(&buf[..n]),
            Ok(_) => thread::sleep(Duration::from_millis(10)),
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parking_lot::Mutex;
    use std::sync::mpsc;

    struct TestSink {
        data: Mutex<Vec<u8>>,
        closed: mpsc::Sender<Option<String>>,
    }

    impl Sink for TestSink {
        fn connected(&self) {}
        fn data(&self, bytes: &[u8]) {
            self.data.lock().extend_from_slice(bytes);
        }
        fn closed(&self, reason: Option<String>) {
            let _ = self.closed.send(reason);
        }
        fn notice(&self, _message: String) {}
    }

    fn profile(program: &str, args: &str) -> Profile {
        Profile { kind: "local".into(), device: program.into(), host: args.into(), ..Profile::default() }
    }

    fn run_to_exit(profile: Profile) -> (String, Option<String>) {
        let (tx, rx) = mpsc::channel();
        let sink = Arc::new(TestSink { data: Mutex::new(Vec::new()), closed: tx });
        let _link = start(profile, (80, 24), sink.clone());
        let reason = rx.recv_timeout(Duration::from_secs(20)).expect("the shell never exited");
        let output = String::from_utf8_lossy(&sink.data.lock()).into_owned();
        (output, reason)
    }

    #[test]
    fn a_command_runs_and_reports_its_exit() {
        let (program, args) =
            if cfg!(windows) { ("cmd.exe", "/c echo snekkie-hi") } else { ("/bin/echo", "snekkie-hi") };
        let (output, reason) = run_to_exit(profile(program, args));
        assert!(output.contains("snekkie-hi"), "{output:?}");
        assert_eq!(reason.as_deref(), Some("Process exited (code 0)"));
    }

    #[test]
    fn typed_input_reaches_the_shell() {
        let (tx, rx) = mpsc::channel();
        let sink = Arc::new(TestSink { data: Mutex::new(Vec::new()), closed: tx });
        let shell = if cfg!(windows) { profile("cmd.exe", "/q") } else { profile("/bin/sh", "") };
        let link = start(shell, (80, 24), sink.clone());
        link.write(b"echo typed-in\rexit 3\r".to_vec());
        let reason = rx.recv_timeout(Duration::from_secs(20)).expect("the shell never exited");
        let output = String::from_utf8_lossy(&sink.data.lock()).into_owned();
        assert!(output.contains("typed-in"), "{output:?}");
        assert_eq!(reason.as_deref(), Some("Process exited (code 3)"));
    }

    #[test]
    fn a_missing_folder_or_program_is_reported() {
        let mut missing_folder = profile("", "");
        missing_folder.explorer_local = "Z:/no/such/folder/snekkie".into();
        assert!(run_to_exit(missing_folder).1.unwrap().starts_with("Folder not found"));
        let (_, reason) = run_to_exit(profile("snekkie-no-such-program", ""));
        let reason = reason.unwrap();
        assert!(reason.starts_with("Could not start") || reason.starts_with("Process exited"), "{reason}");
    }

    #[test]
    fn names_and_descriptions_use_the_program() {
        assert_eq!(program_name(&profile("", "")), "Shell");
        assert_eq!(program_name(&profile("C:/Program Files/PowerShell/7/pwsh.exe", "")), "pwsh");
        let mut p = profile("/bin/bash", "-l");
        p.explorer_local = "/tmp".into();
        assert_eq!(description(&p), "Local  bash -l  in /tmp");
        assert!(!default_shells().is_empty());
    }
}
