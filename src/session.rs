//! One tab = one session = transport + emulator + optional log file.
//!
//! The transport's worker feeds the emulator directly (under a lock), so a
//! big `show run` is parsed off the UI thread and nothing piles up while the
//! window is minimised. The UI thread only locks the emulator to draw it.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use parking_lot::Mutex;

use crate::logging::{LogHandle, Privacy};
use crate::profiles::{Kind, Profile};
use crate::settings::Theme;
use crate::terminal::emulator::{Emulator, Responder};
use crate::terminal::keys;
use crate::terminal::paging::{AutoPager, PROMPT_WAIT};
use crate::transport::ssh::{Credentials, HostKeyAsker, PromptAsker};
use crate::transport::transfer::{self, Direction, Progress};
use crate::transport::tunnel::TunnelStatus;
use crate::transport::{Command, Link, Sink, local, serial, ssh, tcp};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Connecting,
    Connected,
    /// Why it ended; `None` means the user closed it.
    Closed(Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Warning,
}

/// Something to tell the user that doesn't end the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub level: NoticeLevel,
    pub text: String,
}

/// Whether this session is currently recording output, including any failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogStatus {
    Off,
    Active,
    Failed(String),
}

enum SessionLog {
    Off,
    Active(Box<dyn Write + Send>),
    Failed,
}

impl SessionLog {
    fn stop(&mut self) -> bool {
        if matches!(self, Self::Active(_)) {
            *self = Self::Off;
            true
        } else {
            false
        }
    }
}

/// State shared between the UI and the transport worker.
pub struct Shared {
    pub emulator: Mutex<Emulator>,
    state: Mutex<State>,
    log: Mutex<SessionLog>,
    input_log: Mutex<Option<LogHandle>>,
    log_workers: Mutex<Vec<std::thread::JoinHandle<()>>>,
    privacy: Mutex<Privacy>,
    // UI status must never wait for a writer blocked on filesystem I/O.
    log_status: Mutex<LogStatus>,
    notices: Mutex<Vec<Notice>>,
    /// The SSH tunnels of the current connection.
    tunnels: Mutex<Vec<TunnelStatus>>,
    /// The far end has agreed to echo what's typed (telnet only).
    remote_echo: AtomicBool,
    pager: Mutex<AutoPager>,
    /// Bumped on every (re)connect, so a worker from a previous connection
    /// can't write into the new one.
    generation: AtomicU64,
    /// Copies of device output for whoever is waiting on it, such as an
    /// agent's command; dropped receivers fall away on the next output.
    taps: Mutex<Vec<std::sync::mpsc::Sender<Vec<u8>>>>,
    repaint: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn record_safe_input(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let result = self.input_log.lock().as_ref().map(|handle| handle.input(bytes));
        if let Some(Err(error)) = result {
            let message = format!("Session logging failed: {error}");
            let mut status = self.log_status.lock();
            if !matches!(*status, LogStatus::Failed(_)) {
                *status = LogStatus::Failed(message.clone());
                drop(status);
                *self.log.lock() = SessionLog::Failed;
                *self.input_log.lock() = None;
                self.notify(NoticeLevel::Warning, message);
            }
        }
    }

    fn fail_log(&self, generation: u64, message: String) {
        let first = {
            let mut log = self.log.lock();
            let mut status = self.log_status.lock();
            if !self.is_current(generation) || matches!(*status, LogStatus::Failed(_)) {
                false
            } else {
                *log = SessionLog::Failed;
                *status = LogStatus::Failed(message.clone());
                true
            }
        };
        if first {
            *self.input_log.lock() = None;
            self.notify(NoticeLevel::Warning, message);
        }
    }
    fn is_current(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    fn notify(&self, level: NoticeLevel, text: String) {
        self.notices.lock().push(Notice { level, text });
        (self.repaint)();
    }

    /// Put bytes on the screen and in the log.
    fn show(&self, bytes: &[u8]) {
        let safe = self.privacy.lock().output(bytes);
        let failure = {
            let mut log = self.log.lock();
            if let SessionLog::Active(writer) = &mut *log {
                match writer.write_all(&safe).and_then(|_| writer.flush()) {
                    Ok(()) => None,
                    Err(error) => {
                        let message = format!("Session logging failed: {error}");
                        // Drop the failed writer; later output must not repeatedly warn.
                        *log = SessionLog::Failed;
                        *self.log_status.lock() = LogStatus::Failed(message.clone());
                        Some(message)
                    }
                }
            } else {
                None
            }
        };
        // Notice/repaint callbacks must not run while holding the log lock.
        if let Some(message) = failure {
            *self.input_log.lock() = None;
            self.notify(NoticeLevel::Warning, message);
        }
        self.emulator.lock().feed(bytes);
        self.taps.lock().retain(|tap| tap.send(bytes.to_vec()).is_ok());
        (self.repaint)();
    }
}

/// Submit input only to the connection that was reviewed, preserving echo/paging.
fn submit(
    shared: &Shared,
    link: &Mutex<Option<Link>>,
    echo: bool,
    enter: keys::EnterSends,
    generation: u64,
    bytes: Vec<u8>,
) -> bool {
    if *shared.state.lock() != State::Connected || !shared.is_current(generation) {
        return false;
    }
    let echo = echo.then(|| keys::local_echo(&bytes));
    let visible = {
        let emu = shared.emulator.lock();
        emu.cursor_line_text()
    };
    let mut pager = shared.pager.lock();
    pager.sent(&bytes, &visible);
    // Arm suppression before the device can echo any of these bytes.
    let input = shared.privacy.lock().input(&bytes, &visible);
    let submitted = link.lock().as_ref().is_some_and(|link| link.try_write(enter.translate(bytes)));
    drop(pager);
    if submitted {
        shared.record_safe_input(input);
    }
    if submitted && let Some(echo) = echo.filter(|e| !e.is_empty()) {
        // Local echo is already recorded as TX. Never duplicate it as RX.
        shared.emulator.lock().feed(&echo);
        (shared.repaint)();
    }
    submitted
}

/// An open session as another thread sees it, such as the agent server.
/// Reconnecting the session carries over; closing it leaves this closed.
#[derive(Clone)]
pub struct Remote {
    pub id: u64,
    pub name: String,
    pub description: String,
    profile: Profile,
    shared: Arc<Shared>,
    link: Arc<Mutex<Option<Link>>>,
}

impl Remote {
    pub fn kind(&self) -> Kind {
        self.profile.kind()
    }

    /// Borrow this session's login, while it's connected.
    pub fn share_connection(&self) -> Option<tokio::sync::oneshot::Receiver<ssh::Connection>> {
        if self.kind() != Kind::Ssh || self.state() != State::Connected {
            return None;
        }
        let (reply, connection) = tokio::sync::oneshot::channel();
        self.link.lock().as_ref()?.send(Command::ShareConnection(reply));
        Some(connection)
    }

    pub fn state(&self) -> State {
        self.shared.state.lock().clone()
    }

    /// Changes each time the session connects again.
    pub fn connection_generation(&self) -> u64 {
        self.shared.generation.load(Ordering::SeqCst)
    }

    /// Everything on the screen and in the scrollback, as the user sees it.
    pub fn text(&self) -> String {
        self.shared.emulator.lock().all_text()
    }

    /// The line the cursor is on, where a prompt waits.
    pub fn cursor_line(&self) -> String {
        self.shared.emulator.lock().cursor_line_text()
    }

    pub fn columns(&self) -> usize {
        self.shared.emulator.lock().columns()
    }

    /// Send input as if typed, logged the same way. False unless connected.
    pub fn write(&self, bytes: Vec<u8>) -> bool {
        let echo = self.profile.local_echo().applies(self.kind(), self.shared.remote_echo.load(Ordering::SeqCst));
        let generation = self.shared.generation.load(Ordering::SeqCst);
        submit(&self.shared, &self.link, echo, self.profile.enter_sends(), generation, bytes)
    }

    /// Device output from now until the receiver is dropped.
    pub fn tap(&self) -> std::sync::mpsc::Receiver<Vec<u8>> {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.shared.taps.lock().push(sender);
        receiver
    }
}

struct SessionSink {
    shared: Arc<Shared>,
    generation: u64,
    link: Arc<Mutex<Option<Link>>>,
    runtime: tokio::runtime::Handle,
}

impl Sink for SessionSink {
    fn connected(&self) {
        let mut state = self.shared.state.lock();
        if self.shared.is_current(self.generation) && !matches!(*state, State::Closed(_)) {
            *state = State::Connected;
            drop(state);
            (self.shared.repaint)();
        }
    }

    fn data(&self, bytes: &[u8]) {
        if self.shared.is_current(self.generation) {
            self.shared.show(bytes);
            let alt_screen = self.shared.emulator.lock().alt_screen();
            let ticket = self.shared.pager.lock().received(bytes, alt_screen);
            if let Some(ticket) = ticket {
                let shared = self.shared.clone();
                let link = self.link.clone();
                let generation = self.generation;
                self.runtime.spawn(async move {
                    tokio::time::sleep(PROMPT_WAIT).await;
                    let mut pager = shared.pager.lock();
                    let link = link.lock();
                    if shared.is_current(generation)
                        && *shared.state.lock() == State::Connected
                        && let Some(link) = link.as_ref()
                        && pager.advance(ticket)
                    {
                        // A pager response isn't typing or local echo.
                        link.write(vec![b' ']);
                        let logged = shared.input_log.lock().as_ref().map(|handle| handle.input(vec![b' ']));
                        if let Some(Err(error)) = logged {
                            shared.fail_log(generation, format!("Session logging failed: {error}"));
                        }
                    }
                });
            }
        }
    }

    fn closed(&self, reason: Option<String>) {
        if !self.shared.is_current(self.generation) {
            return;
        }
        {
            let mut pager = self.shared.pager.lock();
            if !self.shared.is_current(self.generation) {
                return;
            }
            pager.reset();
        }
        let mut state = self.shared.state.lock();
        if !self.shared.is_current(self.generation) {
            return;
        }
        if !matches!(*state, State::Closed(_)) {
            *state = State::Closed(reason);
        }
        drop(state);
        self.shared.tunnels.lock().clear();
        {
            let mut log = self.shared.log.lock();
            // Reconnecting may have replaced the log while this worker closed.
            if self.shared.is_current(self.generation) && log.stop() {
                *self.shared.log_status.lock() = LogStatus::Off;
                *self.shared.input_log.lock() = None;
            }
        }
        (self.shared.repaint)();
    }

    fn notice(&self, message: String) {
        if !self.shared.is_current(self.generation) {
            return;
        }
        let level = if message == "Break sent" { NoticeLevel::Info } else { NoticeLevel::Warning };
        self.shared.notify(level, message);
    }

    fn remote_echo(&self, on: bool) {
        if self.shared.is_current(self.generation) {
            self.shared.remote_echo.store(on, Ordering::SeqCst);
        }
    }

    fn tunnels(&self, status: Vec<TunnelStatus>) {
        let mut tunnels = self.shared.tunnels.lock();
        if self.shared.is_current(self.generation) && *self.shared.state.lock() == State::Connected {
            *tunnels = status;
            drop(tunnels);
            (self.shared.repaint)();
        }
    }
}

/// What a connection needs besides the profile.
pub struct ConnectContext<'a> {
    pub runtime: &'a tokio::runtime::Handle,
    pub ask_host_key: HostKeyAsker,
    /// Keyboard-interactive prompts the password can't answer, such as MFA codes.
    pub ask_prompts: Option<PromptAsker>,
    /// Saved SSH sessions to connect through first, first hop first.
    pub jumps: Vec<Profile>,
    pub password: String,
    pub key_passphrase: String,
    pub network: crate::network::NetworkAccess,
}

pub struct Session {
    pub id: u64,
    pub profile: Profile,
    pub shared: Arc<Shared>,
    /// The current transport, also used by the emulator to answer queries.
    link: Arc<Mutex<Option<Link>>>,
    resolved_log_path: std::path::PathBuf,
    /// The running file transfer: one at a time per session.
    transfer: Mutex<Option<(Direction, std::path::PathBuf, Arc<Progress>)>>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// An ID no other tab has, whatever its type, so agents can name any of them.
pub fn next_tab_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

impl Session {
    pub fn new(profile: Profile, theme: Theme, repaint: impl Fn() + Send + Sync + 'static) -> Session {
        let link: Arc<Mutex<Option<Link>>> = Arc::new(Mutex::new(None));
        let responder: Responder = {
            let link = link.clone();
            Arc::new(move |bytes| {
                if let Some(link) = link.lock().as_ref() {
                    link.write(bytes);
                }
            })
        };
        let mut emulator = Emulator::new(80, 24, profile.scrollback as usize, responder);
        emulator.set_theme(theme);
        let shared = Arc::new(Shared {
            emulator: Mutex::new(emulator),
            state: Mutex::new(State::Connecting),
            log: Mutex::new(SessionLog::Off),
            input_log: Mutex::new(None),
            log_workers: Mutex::new(Vec::new()),
            privacy: Mutex::new(Privacy::default()),
            log_status: Mutex::new(LogStatus::Off),
            notices: Mutex::new(Vec::new()),
            tunnels: Mutex::new(Vec::new()),
            remote_echo: AtomicBool::new(false),
            pager: Mutex::new(AutoPager::default()),
            generation: AtomicU64::new(0),
            taps: Mutex::new(Vec::new()),
            repaint: Box::new(repaint),
        });
        let id = next_tab_id();
        let resolved_log_path = Self::resolve_log_path(&profile, id);
        Session { id, profile, shared, link, resolved_log_path, transfer: Mutex::new(None) }
    }

    /// Start (or restart) the connection.
    pub fn connect(&mut self, cx: ConnectContext<'_>) {
        self.shared.pager.lock().reset();
        if let Some(old) = self.link.lock().take() {
            old.send(Command::Close);
        }
        // Together, so whoever sees the new generation also sees Connecting.
        let mut state = self.shared.state.lock();
        let generation = self.shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
        *state = State::Connecting;
        drop(state);
        self.shared.remote_echo.store(false, Ordering::SeqCst);
        self.shared.tunnels.lock().clear();
        *self.shared.privacy.lock() = Privacy::new(self.profile.log_passwords);
        self.open_log();

        if self.profile.log_passwords && !cx.password.is_empty() {
            self.record_input(format!("SSH authentication password: {}\n", cx.password).into_bytes(), "");
        }
        if self.profile.log_passwords && !cx.key_passphrase.is_empty() {
            self.record_input(format!("SSH key passphrase: {}\n", cx.key_passphrase).into_bytes(), "");
        }

        let sink: Arc<dyn Sink> = Arc::new(SessionSink {
            shared: self.shared.clone(),
            generation,
            link: self.link.clone(),
            runtime: cx.runtime.clone(),
        });
        let size = {
            let emu = self.shared.emulator.lock();
            (emu.columns() as u16, emu.lines() as u16)
        };
        let link = match self.profile.kind() {
            Kind::Serial => serial::start(self.profile.clone(), sink),
            Kind::Local => local::start(self.profile.clone(), size, sink),
            Kind::Telnet | Kind::Raw => {
                tcp::start_with_access(cx.runtime, self.profile.clone(), size, sink, cx.network)
            }
            Kind::Ssh | Kind::Sftp => {
                let credentials = Credentials {
                    password: cx.password,
                    key_passphrase: cx.key_passphrase,
                    known_hosts: ssh::known_hosts_path(),
                    ask_prompts: cx.ask_prompts,
                    jumps: cx.jumps,
                };
                ssh::start_with_access(
                    cx.runtime,
                    self.profile.clone(),
                    credentials,
                    size,
                    cx.ask_host_key,
                    sink,
                    cx.network,
                )
            }
        };
        *self.link.lock() = Some(link);
    }

    fn open_log(&mut self) {
        self.resolved_log_path = Self::resolve_log_path(&self.profile, self.id);
        let path = self.profile.log_path.trim();
        let mut log = self.shared.log.lock();
        *log = SessionLog::Off;
        *self.shared.input_log.lock() = None;
        *self.shared.log_status.lock() = LogStatus::Off;
        if path.is_empty() {
            return;
        }
        let path = self.log_path();
        let limit = u64::from(self.profile.log_rotate_mb) * 1024 * 1024;
        let shared = Arc::downgrade(&self.shared);
        let generation = self.connection_generation();
        let failure: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |message| {
            if let Some(shared) = shared.upgrade() {
                shared.fail_log(generation, message);
            }
        });
        let opened = LogHandle::start(
            &path,
            limit,
            self.profile.log_rotate_daily,
            self.profile.log_passwords,
            self.profile.log_format != "text",
            failure,
        )
        .map(|(handle, worker)| {
            self.shared.log_workers.lock().retain(|worker| !worker.is_finished());
            self.shared.log_workers.lock().push(worker);
            *self.shared.input_log.lock() = Some(handle.clone());
            Box::new(handle) as Box<dyn Write + Send>
        });
        match opened {
            Ok(file) => {
                *log = SessionLog::Active(file);
                *self.shared.log_status.lock() = LogStatus::Active;
            }
            Err(e) => {
                let message = format!("Could not open log file: {e}");
                *log = SessionLog::Failed;
                *self.shared.log_status.lock() = LogStatus::Failed(message.clone());
                drop(log);
                self.shared.notify(NoticeLevel::Warning, message);
            }
        }
    }

    pub fn log_path(&self) -> std::path::PathBuf {
        self.resolved_log_path.clone()
    }

    fn resolve_log_path(profile: &Profile, id: u64) -> std::path::PathBuf {
        let program;
        let target = match profile.kind() {
            Kind::Serial => &profile.device,
            Kind::Local => {
                program = local::program_name(profile);
                &program
            }
            _ => &profile.host,
        };
        crate::logging::resolved_path(profile.log_path.trim(), target)
            .as_os_str()
            .to_string_lossy()
            .replace("{session}", &format!("{}-{}", std::process::id(), id))
            .into()
    }

    pub fn private_input(&self) -> bool {
        self.shared.privacy.lock().manual
    }

    /// Called once input is closed at application exit, outside frame rendering.
    pub fn finish_logs(&self) {
        let workers = self.take_log_workers();
        for worker in workers {
            let _ = worker.join();
        }
    }

    pub fn take_log_workers(&self) -> Vec<std::thread::JoinHandle<()>> {
        std::mem::take(&mut *self.shared.log_workers.lock())
    }

    pub fn set_private_input(&self, enabled: bool) {
        self.shared.privacy.lock().manual = enabled;
    }

    pub fn password_input_protected(&self) -> bool {
        let prompt = self.shared.emulator.lock().cursor_line_text();
        self.shared.privacy.lock().protected(&prompt)
    }

    fn record_input(&self, bytes: Vec<u8>, prompt: &str) {
        let bytes = self.shared.privacy.lock().input(&bytes, prompt);
        self.shared.record_safe_input(bytes);
    }

    pub fn state(&self) -> State {
        self.shared.state.lock().clone()
    }

    pub fn log_status(&self) -> LogStatus {
        self.shared.log_status.lock().clone()
    }

    pub fn is_connected(&self) -> bool {
        self.state() == State::Connected
    }

    /// Identifies the connection reviewed by a command preview.
    pub fn connection_generation(&self) -> u64 {
        self.shared.generation.load(Ordering::SeqCst)
    }

    /// Connected or still trying: closing it would cut something off.
    pub fn is_live(&self) -> bool {
        !matches!(self.state(), State::Closed(_))
    }

    /// The current connection's SSH tunnels and what each is doing.
    pub fn tunnels(&self) -> Vec<TunnelStatus> {
        self.shared.tunnels.lock().clone()
    }

    pub fn take_notices(&self) -> Vec<Notice> {
        std::mem::take(&mut *self.shared.notices.lock())
    }

    /// Send what the user typed, and draw it too if the far end won't.
    /// Dropped unless connected.
    pub fn write(&self, bytes: Vec<u8>) {
        self.write_reviewed(self.connection_generation(), bytes);
    }

    /// Submit input only to the connection that was reviewed, preserving echo/paging.
    pub fn write_reviewed(&self, generation: u64, bytes: Vec<u8>) -> bool {
        submit(&self.shared, &self.link, self.echoes_locally(), self.profile.enter_sends(), generation, bytes)
    }

    pub fn remote(&self) -> Remote {
        Remote {
            id: self.id,
            name: self.profile.name.clone(),
            description: self.description(),
            profile: self.profile.clone(),
            shared: self.shared.clone(),
            link: self.link.clone(),
        }
    }

    pub fn echoes_locally(&self) -> bool {
        self.profile.local_echo().applies(self.profile.kind(), self.shared.remote_echo.load(Ordering::SeqCst))
    }

    /// Applies immediately, including cancelling any scheduled pager reply.
    pub fn set_auto_paging(&self, enabled: bool) {
        self.shared.pager.lock().configure(enabled);
    }

    pub fn resize(&self, columns: usize, lines: usize) {
        if let Some(link) = self.link.lock().as_ref() {
            link.send(Command::Resize { columns: columns as u16, lines: lines as u16 });
        }
    }

    pub fn send_break(&self) {
        match (self.profile.kind(), self.state()) {
            (Kind::Ssh | Kind::Sftp | Kind::Raw | Kind::Local, _) => {
                let text = format!("{} sessions do not support break", self.profile.kind().label());
                self.shared.notify(NoticeLevel::Warning, text);
            }
            (Kind::Serial | Kind::Telnet, State::Connected) => {
                if let Some(link) = self.link.lock().as_ref() {
                    link.send(Command::Break);
                }
                self.record_input(b"[BREAK]\n".to_vec(), "");
            }
            (Kind::Serial | Kind::Telnet, _) => self.shared.notify(NoticeLevel::Warning, "Not connected".into()),
        }
    }

    /// Whether a file transfer could start right now.
    pub fn can_transfer(&self) -> bool {
        self.profile.kind() == Kind::Ssh && self.is_connected() && self.transfer.lock().is_none()
    }

    /// Borrow this session's login for a file explorer, while it's connected.
    pub fn share_connection(&self) -> Option<tokio::sync::oneshot::Receiver<ssh::Connection>> {
        self.remote().share_connection()
    }

    /// Start moving a file beside the shell, if [`Self::can_transfer`].
    pub fn start_transfer(&self, direction: Direction, local: std::path::PathBuf, remote: String, replace: bool) {
        if !self.can_transfer() {
            self.shared.notify(NoticeLevel::Warning, "File transfer needs a connected SSH session".into());
            return;
        }
        let request = transfer::Request::new(direction, local.clone(), remote, replace);
        *self.transfer.lock() = Some((direction, local, request.progress.clone()));
        if let Some(link) = self.link.lock().as_ref() {
            link.send(Command::Transfer(request));
        }
    }

    /// The running transfer, if any.
    pub fn transfer_progress(&self) -> Option<(Direction, std::path::PathBuf, Arc<Progress>)> {
        self.transfer.lock().clone()
    }

    /// Report a transfer that has finished. Returns whether one is still running.
    pub fn poll_transfer(&self) -> bool {
        let mut transfer = self.transfer.lock();
        let Some((direction, local, progress)) = transfer.as_ref() else { return false };
        let Some(outcome) = progress.outcome() else { return true };
        let verb = if *direction == Direction::Upload { "Upload" } else { "Download" };
        let file = local.file_name().unwrap_or_default().to_string_lossy();
        match outcome {
            Ok(protocol) => self.shared.notify(NoticeLevel::Info, format!("{verb} of {file} finished ({protocol})")),
            Err(reason) if reason == "Canceled" => {
                self.shared.notify(NoticeLevel::Info, format!("{verb} of {file} canceled"));
            }
            Err(reason) => self.shared.notify(NoticeLevel::Warning, format!("{verb} of {file} failed: {reason}")),
        }
        *transfer = None;
        false
    }

    /// Hang up. Safe to call more than once.
    pub fn shutdown(&self) {
        self.shared.pager.lock().reset();
        if let Some(link) = self.link.lock().take() {
            link.send(Command::Close);
        }
        let mut state = self.shared.state.lock();
        if !matches!(*state, State::Closed(_)) {
            *state = State::Closed(None);
        }
        drop(state);
        if self.shared.log.lock().stop() {
            *self.shared.log_status.lock() = LogStatus::Off;
        }
        *self.shared.input_log.lock() = None;
        self.shared.tunnels.lock().clear();
    }

    pub fn description(&self) -> String {
        match self.profile.kind() {
            Kind::Ssh | Kind::Sftp => ssh::description(&self.profile),
            Kind::Telnet | Kind::Raw => tcp::description(&self.profile),
            Kind::Serial => serial::description(&self.profile),
            Kind::Local => local::description(&self.profile),
        }
    }

    pub fn title(&self) -> String {
        match self.state() {
            State::Closed(_) => format!("{} (closed)", self.profile.name),
            _ => self.profile.name.clone(),
        }
    }

    pub fn status_text(&self) -> String {
        let state = match self.state() {
            State::Connecting => "connecting",
            State::Connected => "connected",
            State::Closed(_) => "disconnected",
        };
        let emu = self.shared.emulator.lock();
        format!("{}   [{state}]   {}x{}", self.description(), emu.columns(), emu.lines())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod logging_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn wait_until(mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    struct Console {
        session: Session,
        peer: TcpStream,
        listener: TcpListener,
        runtime: tokio::runtime::Runtime,
    }

    impl Console {
        fn new(path: &Path) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            let profile = Profile {
                kind: "raw".into(),
                host: "127.0.0.1".into(),
                port: listener.local_addr().unwrap().port(),
                log_path: path.display().to_string(),
                log_format: "raw".into(),
                log_passwords: true,
                ..Profile::default()
            };
            let mut session = Session::new(profile, Theme::default(), || {});
            assert_eq!(session.log_status(), LogStatus::Off, "a configured path is not an active writer");
            Self::connect(&mut session, &runtime);
            let (peer, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            wait_until(|| session.is_connected());
            Self { session, peer, listener, runtime }
        }

        fn connect(session: &mut Session, runtime: &tokio::runtime::Runtime) {
            session.connect(ConnectContext {
                runtime: runtime.handle(),
                ask_host_key: Arc::new(|_| {}),
                ask_prompts: None,
                jumps: Vec::new(),
                password: String::new(),
                key_passphrase: String::new(),
                network: Default::default(),
            });
        }

        fn reconnect(&mut self) {
            Self::connect(&mut self.session, &self.runtime);
            let (peer, _) = self.listener.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            self.peer = peer;
            wait_until(|| self.session.is_connected());
        }

        fn send(&mut self, bytes: &[u8], visible: &str) {
            self.peer.write_all(bytes).unwrap();
            wait_until(|| self.session.shared.emulator.lock().screen_text().contains(visible));
        }
    }

    #[derive(Default)]
    struct WriterState {
        bytes: Vec<u8>,
        writes: usize,
        flushes: usize,
        fail_write: bool,
        fail_flush: bool,
        dropped: bool,
    }

    struct InjectedWriter(Arc<Mutex<WriterState>>);

    impl Write for InjectedWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let mut state = self.0.lock();
            state.writes += 1;
            if state.fail_write {
                return Err(std::io::Error::other("injected write failure"));
            }
            state.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            let mut state = self.0.lock();
            state.flushes += 1;
            if state.fail_flush {
                return Err(std::io::Error::other("injected flush failure"));
            }
            Ok(())
        }
    }

    impl Drop for InjectedWriter {
        fn drop(&mut self) {
            self.0.lock().dropped = true;
        }
    }

    fn logging_failure_keeps_connection_alive(fail_write: bool) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.log");
        let mut console = Console::new(&path);
        assert_eq!(console.session.log_status(), LogStatus::Active);
        console.send(b"Switch#", "Switch#");
        wait_until(|| std::fs::read(&path).unwrap() == b"Switch#");
        assert_eq!(std::fs::read(&path).unwrap(), b"Switch#");

        let writer = Arc::new(Mutex::new(WriterState::default()));
        *console.session.shared.log.lock() = SessionLog::Active(Box::new(InjectedWriter(writer.clone())));
        console.send(b" before", "Switch# before");
        assert_eq!(writer.lock().bytes, b" before");
        {
            let mut state = writer.lock();
            state.fail_write = fail_write;
            state.fail_flush = !fail_write;
        }
        console.send(b" failed", "Switch# before failed");
        let message =
            format!("Session logging failed: injected {} failure", if fail_write { "write" } else { "flush" });
        assert_eq!(console.session.log_status(), LogStatus::Failed(message.clone()));
        assert_eq!(console.session.take_notices(), vec![Notice { level: NoticeLevel::Warning, text: message }]);
        assert!(writer.lock().dropped, "the failed writer must close immediately");
        console.send(b" after", "Switch# before failed after");
        assert!(console.session.take_notices().is_empty());
        {
            let state = writer.lock();
            assert_eq!(state.writes, 2);
            assert_eq!(state.flushes, if fail_write { 1 } else { 2 });
            assert_eq!(state.bytes, if fail_write { b" before".as_slice() } else { b" before failed".as_slice() });
        }
        assert!(console.session.is_connected());
        console.session.write(b"show version\r".to_vec());
        let mut command = [0u8; 13];
        console.peer.read_exact(&mut command).unwrap();
        assert_eq!(&command, b"show version\r");

        console.session.shutdown();
        assert!(matches!(console.session.log_status(), LogStatus::Failed(_)));
        console.reconnect();
        assert_eq!(console.session.log_status(), LogStatus::Active);
        console.send(b" recovered", "recovered");
        wait_until(|| std::fs::read(&path).unwrap() == b"Switch# recovered");
        assert_eq!(std::fs::read(&path).unwrap(), b"Switch# recovered");
    }

    #[test]
    fn write_failure_warns_once_without_interrupting_the_session() {
        logging_failure_keeps_connection_alive(true);
    }

    #[test]
    fn flush_failure_warns_once_without_interrupting_the_session() {
        logging_failure_keeps_connection_alive(false);
    }

    #[test]
    fn log_bytes_append_exactly_and_status_tracks_shutdown_and_remote_close() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs").join("session.log");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"previous\r\n").unwrap();
        let mut console = Console::new(&path);
        let chunks: &[&[u8]] = &[b"\x1b[31mSwitch#\x1b[0m\r\ncaf\xc3", b"\xa9\xff\r\n"];
        console.send(chunks[0], "Switch#");
        console.send(chunks[1], "caf\u{e9}");
        let expected = [b"previous\r\n".as_slice(), chunks[0], chunks[1]].concat();
        wait_until(|| std::fs::read(&path).unwrap() == expected);
        assert_eq!(std::fs::read(&path).unwrap(), expected);
        assert_eq!(console.session.log_status(), LogStatus::Active);
        console.session.shutdown();
        assert_eq!(console.session.log_status(), LogStatus::Off);
        console.reconnect();
        assert_eq!(console.session.log_status(), LogStatus::Active);
        console.peer.shutdown(Shutdown::Both).unwrap();
        wait_until(|| !console.session.is_live());
        wait_until(|| console.session.log_status() == LogStatus::Off);
        assert_eq!(std::fs::read(&path).unwrap(), expected);
    }

    #[test]
    fn initial_open_failure_is_visible_and_can_be_retried_or_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("file");
        std::fs::write(&blocker, "").unwrap();
        let mut console = Console::new(&blocker.join("session.log"));
        let LogStatus::Failed(message) = console.session.log_status() else {
            panic!("an unavailable log must report failure");
        };
        assert!(message.starts_with("Could not open log file:"));
        assert_eq!(console.session.take_notices(), vec![Notice { level: NoticeLevel::Warning, text: message }]);
        console.send(b"Switch#", "Switch#");
        assert!(console.session.take_notices().is_empty());
        assert!(console.session.is_connected());
        console.peer.shutdown(Shutdown::Both).unwrap();
        wait_until(|| !console.session.is_live());
        assert!(matches!(console.session.log_status(), LogStatus::Failed(_)));
        console.session.profile.log_path = dir.path().join("working.log").display().to_string();
        console.reconnect();
        assert_eq!(console.session.log_status(), LogStatus::Active);
        console.session.shutdown();
        console.session.profile.log_path.clear();
        console.reconnect();
        assert_eq!(console.session.log_status(), LogStatus::Off);
        console.send(b" no log", "no log");
        assert!(console.session.is_connected());
    }

    #[test]
    fn failure_notice_and_repaint_run_after_releasing_the_log_lock() {
        let shared_slot: Arc<Mutex<Option<std::sync::Weak<Shared>>>> = Arc::new(Mutex::new(None));
        let on_repaint = shared_slot.clone();
        let session = Session::new(Profile::default(), Theme::default(), move || {
            let shared = on_repaint.lock().as_ref().unwrap().upgrade().unwrap();
            assert!(shared.log.try_lock().is_some(), "repaint must not hold the log lock");
        });
        *shared_slot.lock() = Some(Arc::downgrade(&session.shared));
        let writer = Arc::new(Mutex::new(WriterState { fail_flush: true, ..Default::default() }));
        *session.shared.log.lock() = SessionLog::Active(Box::new(InjectedWriter(writer)));
        session.shared.show(b"Switch#");
        assert_eq!(session.shared.emulator.lock().line_text(0), "Switch#");
        assert_eq!(session.take_notices().len(), 1);
    }

    #[test]
    fn reading_log_status_does_not_wait_for_a_blocked_writer() {
        struct BlockingWriter {
            entered: std::sync::mpsc::Sender<()>,
            resume: std::sync::mpsc::Receiver<()>,
        }

        impl Write for BlockingWriter {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.entered.send(()).unwrap();
                self.resume.recv().unwrap();
                Ok(bytes.len())
            }

            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let session = Arc::new(Session::new(Profile::default(), Theme::default(), || {}));
        let (entered, started) = std::sync::mpsc::channel();
        let (resume, released) = std::sync::mpsc::channel();
        *session.shared.log.lock() = SessionLog::Active(Box::new(BlockingWriter { entered, resume: released }));
        *session.shared.log_status.lock() = LogStatus::Active;
        let output_session = session.clone();
        let output = std::thread::spawn(move || output_session.shared.show(b"Switch#"));
        started.recv_timeout(Duration::from_secs(5)).unwrap();

        let (reported, received) = std::sync::mpsc::channel();
        let status_session = session.clone();
        let status = std::thread::spawn(move || reported.send(status_session.log_status()).unwrap());
        let result = received.recv_timeout(Duration::from_secs(1));
        // Always release/join both threads before asserting so a regression
        // cannot leave a worker stuck during test cleanup.
        resume.send(()).unwrap();
        output.join().unwrap();
        status.join().unwrap();
        assert_eq!(result.unwrap(), LogStatus::Active);
        assert_eq!(session.shared.emulator.lock().line_text(0), "Switch#");
    }

    #[test]
    fn stale_callbacks_cannot_change_a_reconnected_session_or_its_log() {
        let dir = tempfile::tempdir().unwrap();
        let profile = Profile { log_path: dir.path().join("session.log").display().to_string(), ..Profile::default() };
        let mut session = Session::new(profile, Theme::default(), || {});
        session.open_log();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let sink = Arc::new(SessionSink {
            shared: session.shared.clone(),
            generation: 0,
            link: session.link.clone(),
            runtime: runtime.handle().clone(),
        });

        let state = session.shared.state.lock();
        let callback_sink = sink.clone();
        let (started, waiting) = std::sync::mpsc::channel();
        let connected = std::thread::spawn(move || {
            started.send(()).unwrap();
            callback_sink.connected();
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        session.shared.generation.fetch_add(1, Ordering::SeqCst);
        drop(state);
        connected.join().unwrap();
        sink.closed(Some("old connection closed".into()));
        assert_eq!(session.state(), State::Connecting);
        assert_eq!(session.log_status(), LogStatus::Active);

        let current_sink = SessionSink {
            shared: session.shared.clone(),
            generation: 1,
            link: session.link.clone(),
            runtime: runtime.handle().clone(),
        };
        session.shutdown();
        current_sink.connected();
        assert_eq!(session.state(), State::Closed(None));
        assert_eq!(session.log_status(), LogStatus::Off);
    }

    #[test]
    fn text_logs_both_directions_redacts_echo_and_flushes_partial_lines_on_close() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.log");
        let mut console = Console::new(&path);
        console.session.profile.log_format = "text".into();
        console.session.profile.log_passwords = false;
        console.reconnect();
        console.send(b"\x1b[32mPassword:\x1b[0m ", "Password:");
        console.session.write(b"top-secret\r".to_vec());
        let mut command = [0; 11];
        console.peer.read_exact(&mut command).unwrap();
        assert_eq!(&command, b"top-secret\r");
        console.send(b"top-", "top-");
        console.send(b"secret\r\nWelcome\r\n", "Welcome");
        console.session.write(b"show version\r".to_vec());
        console.peer.read_exact(&mut [0; 13]).unwrap();
        console.send(b"caf\xc3", "caf");
        console.send(b"\xa9\r\nlast partial", "last partial");
        console.session.shutdown();
        console.session.finish_logs();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("top-secret"), "{text}");
        assert!(text.contains("[private input]") && text.contains("[private output]"));
        assert!(text.contains("TX show version") && text.contains("RX Welcome"));
        assert!(text.contains("RX café") && text.contains("RX last partial"));
        assert!(!text.contains('\x1b'));
    }

    #[test]
    fn explicit_password_logging_and_private_input_work_for_text_and_raw() {
        for format in ["text", "raw"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("session.log");
            let mut console = Console::new(&path);
            console.session.profile.log_format = format.into();
            console.session.profile.log_passwords = true;
            console.reconnect();
            console.send(b"Password: ", "Password:");
            console.session.write(b"allowed-secret\r".to_vec());
            console.peer.read_exact(&mut [0; 15]).unwrap();
            console.send(b"allowed-secret\r\nready\r\n", "ready");
            console.session.set_private_input(true);
            console.session.write(b"private-override\r".to_vec());
            console.peer.read_exact(&mut [0; 17]).unwrap();
            console.send(b"private-override\r\n", "private-override");
            console.session.set_private_input(false);
            console.send(b"\r\npublic output\r\n", "public output");
            console.session.shutdown();
            console.session.finish_logs();
            let mut text = std::fs::read_to_string(&path).unwrap();
            if format == "raw" {
                text.push_str(&std::fs::read_to_string(path.with_file_name("session.log.input.log")).unwrap());
            }
            assert!(text.contains("allowed-secret"));
            assert!(!text.contains("private-override"), "{format}: {text}");
            assert!(text.contains("public output"));
        }
    }

    #[test]
    fn asynchronous_writer_failure_disables_logging_once_without_closing_the_device() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.log");
        let mut console = Console::new(&path);
        let shared = Arc::downgrade(&console.session.shared);
        let generation = console.session.connection_generation();
        let failure = Arc::new(move |message| {
            if let Some(shared) = shared.upgrade() {
                shared.fail_log(generation, message);
            }
        });
        let writer = Arc::new(Mutex::new(WriterState { fail_write: true, ..Default::default() }));
        let (handle, worker) = LogHandle::start_test(Box::new(InjectedWriter(writer)), failure).unwrap();
        *console.session.shared.log.lock() = SessionLog::Active(Box::new(handle.clone()));
        *console.session.shared.input_log.lock() = Some(handle);
        console.session.shared.log_workers.lock().push(worker);
        console.send(b"trigger failure\r\n", "trigger failure");
        wait_until(|| matches!(console.session.log_status(), LogStatus::Failed(_)));
        assert_eq!(console.session.take_notices().len(), 1);
        console.send(b"output continues\r\n", "output continues");
        console.session.write(b"show version\r".to_vec());
        let mut command = [0; 13];
        console.peer.read_exact(&mut command).unwrap();
        assert_eq!(&command, b"show version\r");
        assert!(console.session.is_connected());
        assert!(console.session.take_notices().is_empty());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serialport::{SerialPort, TTYPort};
    use std::io::Read;
    use std::time::{Duration, Instant};

    fn wait_until(mut f: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !f() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn serial_session(log_path: &str) -> (Session, TTYPort, tokio::runtime::Runtime) {
        let (mut master, slave) = TTYPort::pair().unwrap();
        let device = slave.name().unwrap();
        std::mem::forget(slave);
        master.set_timeout(Duration::from_millis(100)).unwrap();
        let profile = Profile {
            name: "lab".into(),
            kind: "serial".into(),
            device,
            log_path: log_path.into(),
            log_format: "raw".into(),
            log_passwords: true,
            ..Profile::default()
        };
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut session = Session::new(profile, Theme::default(), || {});
        session.connect(ConnectContext {
            runtime: runtime.handle(),
            ask_host_key: Arc::new(|_| {}),
            ask_prompts: None,
            jumps: Vec::new(),
            password: String::new(),
            key_passphrase: String::new(),
            network: Default::default(),
        });
        wait_until(|| session.is_connected());
        (session, master, runtime)
    }

    #[test]
    fn output_reaches_the_screen_and_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("logs").join("lab.log");
        let (session, mut master, _rt) = serial_session(log.to_str().unwrap());
        std::io::Write::write_all(&mut master, b"Switch#").unwrap();
        wait_until(|| session.shared.emulator.lock().line_text(0) == "Switch#");
        wait_until(|| std::fs::read(&log).unwrap() == b"Switch#");
        assert_eq!(std::fs::read(&log).unwrap(), b"Switch#");
        assert_eq!(session.status_text(), format!("{}   [connected]   80x24", session.description()));
    }

    #[test]
    fn device_queries_are_answered_over_the_link() {
        let (session, mut master, _rt) = serial_session("");
        // Cursor position report request.
        std::io::Write::write_all(&mut master, b"\x1b[6n").unwrap();
        let mut got = Vec::new();
        let mut buf = [0u8; 32];
        let deadline = Instant::now() + Duration::from_secs(5);
        while !got.ends_with(b"R") && Instant::now() < deadline {
            if let Ok(n) = master.read(&mut buf) {
                got.extend_from_slice(&buf[..n]);
            }
        }
        assert_eq!(got, b"\x1b[1;1R");
        drop(session);
    }

    #[test]
    fn shutdown_marks_the_session_closed_on_purpose() {
        let (session, _master, _rt) = serial_session("");
        session.shutdown();
        assert_eq!(session.state(), State::Closed(None));
        assert_eq!(session.title(), "lab (closed)");
        assert!(!session.is_live());
    }

    #[test]
    fn break_on_ssh_is_explained() {
        let session = Session::new(Profile::default(), Theme::default(), || {});
        session.send_break();
        let notices = session.take_notices();
        assert_eq!(notices[0].text, "SSH sessions do not support break");
        assert!(session.take_notices().is_empty());
    }

    #[test]
    fn unwritable_log_is_reported_but_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("file");
        std::fs::write(&blocker, "").unwrap();
        // A path "inside" a regular file can't be created.
        let (session, _master, _rt) = serial_session(blocker.join("x.log").to_str().unwrap());
        let notices = session.take_notices();
        assert!(notices.iter().any(|n| n.text.starts_with("Could not open log file")), "{notices:?}");
        assert!(session.is_connected());
    }
}
