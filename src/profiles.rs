//! Saved sessions.
//!
//! Profiles are plain JSON in the user's config directory, in exactly the
//! format the Python releases wrote, so an existing sessions.json loads
//! unchanged. Passwords are deliberately *not* stored.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::terminal::keys::{Backspace, EnterSends};
use crate::{config, settings};

/// Deserialize a field, falling back to its default if the value has the
/// wrong type. sessions.json is a text file people edit by hand, and one bad
/// value shouldn't make every saved session disappear.
pub fn lenient<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ssh,
    /// Files only: a file explorer tab, with no shell.
    Sftp,
    Telnet,
    Raw,
    Serial,
    /// A shell on this computer in a pseudo-terminal. `device` holds the
    /// program (empty = the system default shell), `host` its arguments and
    /// `explorer_local` the folder it starts in.
    Local,
}

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Ssh, Kind::Sftp, Kind::Telnet, Kind::Raw, Kind::Serial, Kind::Local];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Ssh => "ssh",
            Kind::Sftp => "sftp",
            Kind::Telnet => "telnet",
            Kind::Raw => "raw",
            Kind::Serial => "serial",
            Kind::Local => "local",
        }
    }

    pub fn parse(s: &str) -> Kind {
        match s {
            "sftp" => Kind::Sftp,
            "telnet" => Kind::Telnet,
            "raw" => Kind::Raw,
            "serial" => Kind::Serial,
            "local" => Kind::Local,
            _ => Kind::Ssh,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Ssh => "SSH",
            Kind::Sftp => "SFTP",
            Kind::Telnet => "Telnet",
            Kind::Raw => "Raw TCP",
            Kind::Serial => "Serial",
            Kind::Local => "Local shell",
        }
    }

    /// The well-known port. Raw TCP has none: it's whatever port the
    /// console server maps to the line you want.
    pub fn default_port(self) -> Option<u16> {
        match self {
            Kind::Ssh | Kind::Sftp => Some(22),
            Kind::Telnet => Some(23),
            Kind::Raw | Kind::Serial | Kind::Local => None,
        }
    }

    /// Connects over the network, so has a host and port.
    pub fn is_network(self) -> bool {
        !matches!(self, Kind::Serial | Kind::Local)
    }

    /// Logs in over SSH.
    pub fn is_ssh(self) -> bool {
        matches!(self, Kind::Ssh | Kind::Sftp)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Auth {
    Password,
    Key,
    Agent,
}

impl Auth {
    pub const ALL: [Auth; 3] = [Auth::Password, Auth::Key, Auth::Agent];

    pub fn as_str(self) -> &'static str {
        match self {
            Auth::Password => "password",
            Auth::Key => "key",
            Auth::Agent => "agent",
        }
    }

    pub fn parse(s: &str) -> Auth {
        match s {
            "key" => Auth::Key,
            "agent" => Auth::Agent,
            _ => Auth::Password,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Auth::Password => "Password",
            Auth::Key => "Private key file",
            Auth::Agent => "SSH agent / default keys",
        }
    }
}

/// Whether Snekkie draws what you type itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalEcho {
    /// Telnet: until the device says it will echo. Everything else: off,
    /// since shells, network gear and console lines echo for themselves.
    Auto,
    On,
    Off,
}

impl LocalEcho {
    pub const ALL: [LocalEcho; 3] = [LocalEcho::Auto, LocalEcho::On, LocalEcho::Off];

    pub fn as_str(self) -> &'static str {
        match self {
            LocalEcho::Auto => "auto",
            LocalEcho::On => "on",
            LocalEcho::Off => "off",
        }
    }

    pub fn parse(s: &str) -> LocalEcho {
        match s {
            "on" => LocalEcho::On,
            "off" => LocalEcho::Off,
            _ => LocalEcho::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LocalEcho::Auto => "Auto",
            LocalEcho::On => "On",
            LocalEcho::Off => "Off",
        }
    }

    /// Whether to echo locally, given the session type and whether a
    /// telnet server has agreed to echo.
    pub fn applies(self, kind: Kind, remote_echo: bool) -> bool {
        match self {
            LocalEcho::On => true,
            LocalEcho::Off => false,
            LocalEcho::Auto => kind == Kind::Telnet && !remote_echo,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    #[serde(deserialize_with = "lenient")]
    pub name: String,
    /// "ssh", "telnet", "raw" or "serial". Kept as a string so the file
    /// stays readable by the Python releases; see [`Profile::kind`].
    #[serde(deserialize_with = "lenient")]
    pub kind: String,
    #[serde(deserialize_with = "lenient")]
    pub favorite: bool,
    /// Empty = the normal tab appearance; otherwise a saved #rrggbb color.
    #[serde(deserialize_with = "lenient")]
    pub tab_color: String,
    /// The saved-session folder this belongs to, as "Site/Core". Empty = none.
    #[serde(deserialize_with = "lenient")]
    pub folder: String,
    /// The folders a file explorer last showed, or a local shell's start
    /// folder. Paths on this computer, so not part of an export or import.
    #[serde(deserialize_with = "lenient")]
    pub explorer_local: String,
    #[serde(deserialize_with = "lenient")]
    pub explorer_remote: String,

    // SSH, telnet and raw TCP
    #[serde(deserialize_with = "lenient")]
    pub host: String,
    #[serde(deserialize_with = "lenient")]
    pub port: u16,
    /// Seconds between keepalives, so a firewall doesn't drop an idle
    /// session. 0 = off.
    #[serde(deserialize_with = "lenient")]
    pub keepalive: u32,

    // SSH
    #[serde(deserialize_with = "lenient")]
    pub username: String,
    /// "password", "key" or "agent".
    #[serde(deserialize_with = "lenient")]
    pub auth: String,
    #[serde(deserialize_with = "lenient")]
    pub key_file: String,
    /// The saved SSH session to log in to first and connect through
    /// (OpenSSH's ProxyJump), by name. Empty = connect directly.
    #[serde(deserialize_with = "lenient")]
    pub jump_host: String,
    /// Port forwards started with the shell; see [`Tunnel`].
    #[serde(deserialize_with = "lenient")]
    pub tunnels: Vec<Tunnel>,

    // Serial
    #[serde(deserialize_with = "lenient")]
    pub device: String,
    #[serde(deserialize_with = "lenient")]
    pub baud: u32,
    #[serde(deserialize_with = "lenient")]
    pub bytesize: u8,
    #[serde(deserialize_with = "lenient")]
    pub parity: String,
    #[serde(deserialize_with = "lenient")]
    pub stopbits: f32,
    #[serde(deserialize_with = "lenient")]
    pub rtscts: bool,
    #[serde(deserialize_with = "lenient")]
    pub xonxoff: bool,
    /// "cr", "lf" or "crlf"; see [`EnterSends`].
    #[serde(deserialize_with = "lenient")]
    pub enter_sends: String,
    /// Show each received bare LF as CR+LF, for devices that send only LF.
    #[serde(deserialize_with = "lenient")]
    pub lf_to_crlf: bool,

    // Terminal
    #[serde(deserialize_with = "lenient")]
    pub scrollback: u32,
    /// Empty = the platform's default monospace font.
    #[serde(deserialize_with = "lenient")]
    pub font_family: String,
    #[serde(deserialize_with = "lenient")]
    pub font_size: u32,
    /// Empty = no logging.
    #[serde(deserialize_with = "lenient")]
    pub log_path: String,
    /// Older profiles retain raw received-byte logs; new profiles use text.
    #[serde(default = "legacy_log_format", deserialize_with = "lenient_log_format")]
    pub log_format: String,
    #[serde(deserialize_with = "lenient")]
    pub log_passwords: bool,
    /// 0 disables size rotation; defaults preserve old log behavior on load.
    #[serde(default, deserialize_with = "lenient")]
    pub log_rotate_mb: u32,
    #[serde(default, deserialize_with = "lenient")]
    pub log_rotate_daily: bool,
    /// "auto", "on" or "off"; see [`LocalEcho`].
    #[serde(deserialize_with = "lenient")]
    pub local_echo: String,
    /// "del" or "ctrl-h"; see [`Backspace`].
    #[serde(deserialize_with = "lenient")]
    pub backspace: String,
    /// See `highlight::syntax_options`.
    #[serde(deserialize_with = "lenient")]
    pub device_syntax: String,

    // Sync bookkeeping, kept out of exports.
    /// Stable on every computer this session syncs to. Given on first save.
    #[serde(deserialize_with = "lenient")]
    pub sync_id: String,
    /// Unix seconds of the last change, so the newer copy wins a sync.
    #[serde(deserialize_with = "lenient")]
    pub changed: i64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            name: "New session".into(),
            kind: "ssh".into(),
            favorite: false,
            tab_color: String::new(),
            folder: String::new(),
            explorer_local: String::new(),
            explorer_remote: String::new(),
            host: String::new(),
            port: 22,
            keepalive: 60,
            username: String::new(),
            auth: "password".into(),
            key_file: String::new(),
            jump_host: String::new(),
            tunnels: Vec::new(),
            device: String::new(),
            baud: 9600,
            bytesize: 8,
            parity: "None".into(),
            stopbits: 1.0,
            rtscts: false,
            xonxoff: false,
            enter_sends: "cr".into(),
            lf_to_crlf: false,
            scrollback: 5000,
            font_family: String::new(),
            font_size: 11,
            log_path: String::new(),
            log_format: "text".into(),
            log_passwords: false,
            log_rotate_mb: 10,
            log_rotate_daily: true,
            local_echo: "auto".into(),
            backspace: "del".into(),
            device_syntax: "none".into(),
            sync_id: String::new(),
            changed: 0,
            extra: BTreeMap::new(),
        }
    }
}

/// Which way an SSH port forward goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TunnelKind {
    /// `-L`: a port on this computer reaches host:port as the server sees it.
    #[default]
    Local,
    /// `-R`: a port on the server reaches host:port as this computer sees it.
    Remote,
    /// `-D`: a SOCKS5 proxy on this computer, connecting from the server.
    Dynamic,
}

impl TunnelKind {
    pub const ALL: [TunnelKind; 3] = [TunnelKind::Local, TunnelKind::Remote, TunnelKind::Dynamic];

    pub fn label(self) -> &'static str {
        match self {
            TunnelKind::Local => "Local",
            TunnelKind::Remote => "Remote",
            TunnelKind::Dynamic => "Dynamic (SOCKS)",
        }
    }
}

/// One SSH port forward rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tunnel {
    #[serde(deserialize_with = "lenient")]
    pub kind: TunnelKind,
    #[serde(deserialize_with = "lenient")]
    pub enabled: bool,
    #[serde(deserialize_with = "lenient")]
    pub listen_port: u16,
    /// Unused for dynamic forwards.
    #[serde(deserialize_with = "lenient")]
    pub host: String,
    #[serde(deserialize_with = "lenient")]
    pub port: u16,
    /// Listen on every interface instead of loopback only.
    #[serde(deserialize_with = "lenient")]
    pub allow_others: bool,
}

impl Default for Tunnel {
    fn default() -> Self {
        Tunnel {
            kind: TunnelKind::Local,
            enabled: true,
            listen_port: 0,
            host: "127.0.0.1".into(),
            port: 0,
            allow_others: false,
        }
    }
}

impl Tunnel {
    /// Like OpenSSH's arguments: "L 8080 → 10.0.0.1:80".
    pub fn label(&self) -> String {
        let letter = match self.kind {
            TunnelKind::Local => "L",
            TunnelKind::Remote => "R",
            TunnelKind::Dynamic => return format!("D {} (SOCKS)", self.listen_port),
        };
        if self.host.contains(':') {
            return format!("{letter} {} → [{}]:{}", self.listen_port, self.host, self.port);
        }
        format!("{letter} {} → {}:{}", self.listen_port, self.host, self.port)
    }

    /// Why the rule can't start, if it can't.
    pub fn problem(&self) -> Option<&'static str> {
        if self.listen_port == 0 {
            return Some("choose a listen port");
        }
        if self.kind != TunnelKind::Dynamic {
            let host = self.host.trim();
            if host.is_empty() || host.len() > 255 || host.chars().any(|c| c.is_control() || c.is_whitespace()) {
                return Some("enter a destination host");
            }
            if self.port == 0 {
                return Some("choose a destination port");
            }
        }
        None
    }
}

/// "host:port", "[v6]:port" or OpenSSH's "host/port", as used by forwarding
/// settings in OpenSSH and PuTTY.
pub fn parse_destination(text: &str) -> Option<(String, u16)> {
    let (host, port) = text.rsplit_once(':').or_else(|| text.rsplit_once('/'))?;
    let host = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    let port = port.parse::<u16>().ok().filter(|p| *p > 0)?;
    (!host.is_empty() && !host.contains(char::is_whitespace)).then(|| (host.to_string(), port))
}

/// "port" or "bind:port" as a listen port and whether it listens beyond
/// loopback. Other bind addresses are not supported.
pub fn parse_listen(text: &str) -> Option<(u16, bool)> {
    let (bind, port) = match text.rsplit_once(':') {
        Some((bind, port)) => (bind.trim_start_matches('[').trim_end_matches(']'), port),
        None => ("localhost", text),
    };
    let port = port.parse::<u16>().ok().filter(|p| *p > 0)?;
    match bind.to_ascii_lowercase().as_str() {
        "localhost" | "127.0.0.1" | "::1" => Some((port, false)),
        "" | "*" | "0.0.0.0" | "::" => Some((port, true)),
        _ => None,
    }
}

/// Tunnels from an import, keeping only well-formed rules. Listening beyond
/// loopback is never switched on by an import.
fn imported_tunnels(value: Option<&serde_json::Value>, notes: &mut Vec<String>) -> Result<Vec<Tunnel>, String> {
    let Some(value) = value else { return Ok(Vec::new()) };
    let rules = value.as_array().ok_or("tunnels must be a list")?;
    let mut tunnels = Vec::new();
    for (index, rule) in rules.iter().enumerate().take(64) {
        let valid = rule.as_object().filter(|fields| {
            fields.get("kind").and_then(|v| v.as_str()).is_some_and(|k| ["local", "remote", "dynamic"].contains(&k))
                && ["listen_port", "port"]
                    .iter()
                    .all(|f| fields.get(*f).is_none_or(|v| v.as_u64().is_some_and(|n| n <= 65535)))
                && ["enabled", "allow_others"].iter().all(|f| fields.get(*f).is_none_or(serde_json::Value::is_boolean))
                && fields.get("host").is_none_or(serde_json::Value::is_string)
        });
        let tunnel =
            valid.and_then(|_| serde_json::from_value::<Tunnel>(rule.clone()).ok()).filter(|t| t.problem().is_none());
        let Some(mut tunnel) = tunnel else {
            notes.push(format!("tunnel {} skipped: invalid rule", index + 1));
            continue;
        };
        tunnel.host = tunnel.host.trim().into();
        if tunnel.allow_others {
            tunnel.allow_others = false;
            notes.push(format!("tunnel {}: listening for other computers switched off on import", tunnel.label()));
        }
        tunnels.push(tunnel);
    }
    if rules.len() > 64 {
        notes.push("only the first 64 tunnels imported".into());
    }
    Ok(tunnels)
}

fn legacy_log_format() -> String {
    "raw".into()
}

fn lenient_log_format<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value.as_str() {
        Some("text") => "text",
        _ => "raw",
    }
    .into())
}

impl Profile {
    pub fn kind(&self) -> Kind {
        Kind::parse(&self.kind)
    }

    pub fn set_kind(&mut self, kind: Kind) {
        self.kind = kind.as_str().into();
    }

    pub fn auth(&self) -> Auth {
        Auth::parse(&self.auth)
    }

    pub fn local_echo(&self) -> LocalEcho {
        LocalEcho::parse(&self.local_echo)
    }

    pub fn backspace(&self) -> Backspace {
        Backspace::parse(&self.backspace)
    }

    /// Only serial lines use the Enter choice; network sessions always send CR.
    pub fn enter_sends(&self) -> EnterSends {
        if self.kind() == Kind::Serial { EnterSends::parse(&self.enter_sends) } else { EnterSends::Cr }
    }

    /// Replace values a hand-edited file could have made unusable.
    fn sanitize(mut self) -> Self {
        let defaults = Profile::default();
        self.folder = normalize_folder(&self.folder);
        if self.port == 0 {
            self.port = defaults.port;
        }
        if self.baud == 0 {
            self.baud = defaults.baud;
        }
        if !(5..=8).contains(&self.bytesize) {
            self.bytesize = defaults.bytesize;
        }
        if ![1.0, 1.5, 2.0].contains(&self.stopbits) {
            self.stopbits = defaults.stopbits;
        }
        if self.font_size == 0 {
            self.font_size = defaults.font_size;
        }
        if self.kind.is_empty() {
            self.kind = defaults.kind;
        }
        if self.auth.is_empty() {
            self.auth = defaults.auth;
        }
        if self.parity.is_empty() {
            self.parity = defaults.parity;
        }
        if self.device_syntax.is_empty() {
            self.device_syntax = defaults.device_syntax;
        }
        if self.local_echo.is_empty() {
            self.local_echo = defaults.local_echo;
        }
        if self.backspace.is_empty() {
            self.backspace = defaults.backspace;
        }
        if self.enter_sends.is_empty() {
            self.enter_sends = defaults.enter_sends;
        }
        self.tab_color = settings::parse_hex(&self.tab_color).map(settings::to_hex).unwrap_or_default();
        self
    }
}

/// Supported profiles and notes to review before importing. Reading this data
/// neither changes the saved collection nor opens a connection.
pub struct ProfileImport {
    pub profiles: Vec<Profile>,
    pub warnings: Vec<String>,
}

/// A deliberately explicit export schema. Arbitrary input fields, credentials,
/// key contents and host-key trust can never pass through a profile export.
#[derive(Serialize)]
struct ExportProfile<'a> {
    name: &'a str,
    kind: &'a str,
    favorite: bool,
    tab_color: String,
    folder: &'a str,
    host: &'a str,
    port: u16,
    keepalive: u32,
    username: &'a str,
    auth: &'a str,
    key_file: &'a str,
    jump_host: &'a str,
    tunnels: &'a [Tunnel],
    device: &'a str,
    baud: u32,
    bytesize: u8,
    parity: &'a str,
    stopbits: f32,
    rtscts: bool,
    xonxoff: bool,
    enter_sends: &'a str,
    lf_to_crlf: bool,
    scrollback: u32,
    font_family: &'a str,
    font_size: u32,
    log_path: &'a str,
    log_format: &'a str,
    log_passwords: bool,
    log_rotate_mb: u32,
    log_rotate_daily: bool,
    local_echo: &'a str,
    backspace: &'a str,
    device_syntax: &'a str,
}

impl<'a> From<&'a Profile> for ExportProfile<'a> {
    fn from(profile: &'a Profile) -> Self {
        Self {
            name: &profile.name,
            kind: &profile.kind,
            favorite: profile.favorite,
            tab_color: settings::parse_hex(&profile.tab_color).map(settings::to_hex).unwrap_or_default(),
            folder: &profile.folder,
            host: &profile.host,
            port: profile.port,
            keepalive: profile.keepalive,
            username: &profile.username,
            auth: &profile.auth,
            key_file: &profile.key_file,
            jump_host: &profile.jump_host,
            tunnels: &profile.tunnels,
            device: &profile.device,
            baud: profile.baud,
            bytesize: profile.bytesize,
            parity: &profile.parity,
            stopbits: profile.stopbits,
            rtscts: profile.rtscts,
            xonxoff: profile.xonxoff,
            enter_sends: &profile.enter_sends,
            lf_to_crlf: profile.lf_to_crlf,
            scrollback: profile.scrollback,
            font_family: &profile.font_family,
            font_size: profile.font_size,
            log_path: &profile.log_path,
            log_format: &profile.log_format,
            // Transfer never enables secret recording on another installation.
            log_passwords: false,
            log_rotate_mb: profile.log_rotate_mb,
            log_rotate_daily: profile.log_rotate_daily,
            local_echo: &profile.local_echo,
            backspace: &profile.backspace,
            device_syntax: &profile.device_syntax,
        }
    }
}

/// Export selected profiles using the same version-1 sessions envelope as the
/// saved store. A private-key path is only a reference; its file is never read.
pub fn export_profiles(profiles: &[Profile]) -> Result<String, String> {
    let sessions: Vec<_> = profiles.iter().map(ExportProfile::from).collect();
    serde_json::to_string_pretty(&serde_json::json!({ "version": 1, "sessions": sessions }))
        .map_err(|error| format!("Could not encode profiles: {error}"))
}

/// Read a profile export with strict envelope and destination validation.
/// Malformed or unsupported rows become notes instead of silently changing a
/// protocol/destination. Optional fields absent in older exports keep defaults.
pub fn parse_import(bytes: &[u8]) -> Result<ProfileImport, String> {
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("Profile exports must be no larger than 16 MiB.".into());
    }
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let payload: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|error| format!("Could not read profile JSON: {error}"))?;
    let object = payload.as_object().ok_or("Expected a version-1 profile export object.")?;
    if object.get("version").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err("Unsupported profile export version; expected version 1.".into());
    }
    let sessions = object
        .get("sessions")
        .and_then(serde_json::Value::as_array)
        .ok_or("The profile export must contain a sessions array.")?;
    let mut batch = ProfileImport { profiles: Vec::new(), warnings: Vec::new() };
    for (index, value) in sessions.iter().enumerate() {
        match imported_profile(value) {
            Ok((profile, notes)) => {
                batch.warnings.extend(notes.into_iter().map(|note| format!("{}: {note}", profile.name)));
                batch.profiles.push(profile);
            }
            Err(reason) => batch.warnings.push(format!("Session {} skipped: {reason}", index + 1)),
        }
    }
    if sessions.is_empty() {
        batch.warnings.push("This export contains no saved sessions.".into());
    }
    Ok(batch)
}

fn imported_profile(value: &serde_json::Value) -> Result<(Profile, Vec<String>), String> {
    let fields = value.as_object().ok_or("expected a session object")?;
    let name = fields
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or("missing session name")?;
    let kind = fields.get("kind").and_then(serde_json::Value::as_str).ok_or("missing protocol")?;
    if !Kind::ALL.iter().any(|supported| supported.as_str() == kind) {
        return Err(format!("{name}: unsupported protocol"));
    }
    let string_fields = [
        "name",
        "kind",
        "tab_color",
        "folder",
        "host",
        "username",
        "auth",
        "key_file",
        "jump_host",
        "device",
        "parity",
        "font_family",
        "log_path",
        "log_format",
        "local_echo",
        "backspace",
        "device_syntax",
        "enter_sends",
    ];
    let integer_fields = ["port", "keepalive", "baud", "bytesize", "scrollback", "font_size", "log_rotate_mb"];
    let boolean_fields = ["favorite", "rtscts", "xonxoff", "lf_to_crlf", "log_passwords", "log_rotate_daily"];
    for field in string_fields {
        if fields.get(field).is_some_and(|value| !value.is_string()) {
            return Err(format!("{name}: {field} must be text"));
        }
    }
    for field in integer_fields {
        let maximum = match field {
            "port" => u16::MAX as u64,
            "bytesize" => u8::MAX as u64,
            _ => u32::MAX as u64,
        };
        if fields.get(field).is_some_and(|value| value.as_u64().is_none_or(|number| number > maximum)) {
            return Err(format!("{name}: invalid {field}"));
        }
    }
    for field in boolean_fields {
        if fields.get(field).is_some_and(|value| !value.is_boolean()) {
            return Err(format!("{name}: {field} must be true or false"));
        }
    }
    if fields.get("stopbits").is_some_and(|value| value.as_f64().is_none()) {
        return Err(format!("{name}: invalid stopbits"));
    }
    let mut profile: Profile = serde_json::from_value(value.clone()).map_err(|error| format!("{name}: {error}"))?;
    // An import is a new session here, whatever ids the file carried.
    profile.sync_id.clear();
    profile.changed = 0;
    profile.extra.clear();
    profile.name = name.into();
    if profile.kind().is_network() {
        profile.host = profile.host.trim().into();
        if profile.host.is_empty() {
            return Err(format!("{name}: missing hostname or IP address"));
        }
        if !fields.contains_key("port") {
            profile.port = profile.kind().default_port().ok_or_else(|| format!("{name}: raw TCP requires a port"))?;
        }
        if profile.port == 0 {
            return Err(format!("{name}: port must be between 1 and 65535"));
        }
    } else if profile.kind() == Kind::Local {
        profile.device = profile.device.trim().into();
        profile.host = profile.host.trim().into();
        if profile.device.chars().chain(profile.host.chars()).any(char::is_control) {
            return Err(format!("{name}: invalid local shell command"));
        }
    } else {
        profile.device = profile.device.trim().into();
        if profile.device.is_empty() {
            return Err(format!("{name}: missing serial device"));
        }
        if profile.baud == 0
            || !(5..=8).contains(&profile.bytesize)
            || !["None", "Even", "Odd"].contains(&profile.parity.as_str())
            || ![1.0, 2.0].contains(&profile.stopbits)
        {
            return Err(format!("{name}: unsupported serial settings"));
        }
    }
    if !["password", "key", "agent"].contains(&profile.auth.as_str()) {
        return Err(format!("{name}: unsupported SSH authentication method"));
    }
    if profile.font_size == 0
        || !["auto", "on", "off"].contains(&profile.local_echo.as_str())
        || !["del", "ctrl-h"].contains(&profile.backspace.as_str())
        || !["cr", "lf", "crlf"].contains(&profile.enter_sends.as_str())
    {
        return Err(format!("{name}: unsupported terminal settings"));
    }
    // Folders on someone else's computer mean nothing here.
    profile.explorer_local.clear();
    profile.explorer_remote.clear();
    let mut notes = Vec::new();
    if profile.kind() == Kind::Local {
        notes.push(format!("runs {} on this computer", crate::transport::local::command_line(&profile)));
    }
    if !profile.log_path.is_empty() {
        profile.log_path.clear();
        notes.push("logging disabled on import; choose a local log path to enable it".into());
    }
    if profile.log_passwords {
        profile.log_passwords = false;
        notes.push("password logging disabled on import; enable it explicitly on this installation".into());
    }
    if fields.get("log_format").is_some_and(|value| !matches!(value.as_str(), Some("raw" | "text"))) {
        return Err(format!("{name}: unsupported log format"));
    }
    if !profile.tab_color.is_empty() && settings::parse_hex(&profile.tab_color).is_none() {
        notes.push("invalid tab color cleared".into());
    }
    profile.jump_host = profile.jump_host.trim().into();
    if profile.jump_host.len() > 256 || profile.jump_host.chars().any(char::is_control) {
        profile.jump_host.clear();
        notes.push("invalid jump host cleared".into());
    }
    profile.tunnels = imported_tunnels(fields.get("tunnels"), &mut notes).map_err(|e| format!("{name}: {e}"))?;
    let unsupported: Vec<_> = fields
        .keys()
        .filter(|field| {
            !string_fields.contains(&field.as_str())
                && !integer_fields.contains(&field.as_str())
                && !boolean_fields.contains(&field.as_str())
                && !["stopbits", "tunnels"].contains(&field.as_str())
        })
        .collect();
    if !unsupported.is_empty() {
        notes.push(format!(
            "{} unsupported field(s) ignored; only supported profile settings are imported",
            unsupported.len()
        ));
    }
    Ok((profile.sanitize(), notes))
}

/// Most jump hosts one connection may go through.
pub const MAX_JUMP_HOSTS: usize = 5;

/// The saved SSH sessions `profile` connects through, first hop first.
pub fn jump_chain(profile: &Profile, saved: &[Profile]) -> Result<Vec<Profile>, String> {
    let mut chain: Vec<Profile> = Vec::new();
    let mut next = profile.jump_host.trim().to_string();
    while !next.is_empty() {
        let hop = saved
            .iter()
            .find(|p| p.name == next && p.kind().is_ssh())
            .ok_or_else(|| format!("Jump host \"{next}\" is not a saved SSH session."))?;
        if hop.name == profile.name || chain.iter().any(|p| p.name == hop.name) {
            return Err(format!(
                "The jump hosts of {} loop back to \"{}\". Check each session's Jump host setting.",
                profile.name, hop.name
            ));
        }
        if chain.len() == MAX_JUMP_HOSTS {
            return Err(format!("{} goes through more than {MAX_JUMP_HOSTS} jump hosts.", profile.name));
        }
        next = hop.jump_host.trim().to_string();
        chain.push(hop.clone());
    }
    chain.reverse();
    Ok(chain)
}

/// Keep existing profiles unchanged and give imports unique, case-insensitive
/// names. Order remains stable so a preview can show exactly what will be added.
pub fn merge_import(existing: &[Profile], incoming: impl IntoIterator<Item = Profile>) -> Vec<Profile> {
    let mut merged = existing.to_vec();
    let mut names: HashSet<_> = existing.iter().map(|profile| profile.name.to_lowercase()).collect();
    let mut renamed = std::collections::HashMap::new();
    let mut seen = HashSet::new();
    for mut profile in incoming {
        profile.extra.clear();
        let original = profile.name.clone();
        let mut suffix = 1;
        while !names.insert(profile.name.to_lowercase()) {
            profile.name = format!("{original} (Imported {suffix})");
            suffix += 1;
        }
        // A jump host name means the first imported session of that name.
        if seen.insert(original.clone()) && profile.name != original {
            renamed.insert(original, profile.name.clone());
        }
        merged.push(profile);
    }
    // An imported jump host keeps pointing at the imported session, not at an
    // existing one that happens to share its name.
    for profile in &mut merged[existing.len()..] {
        if let Some(name) = renamed.get(&profile.jump_host) {
            profile.jump_host = name.clone();
        }
    }
    merged
}

fn same_content(a: &Profile, b: &Profile) -> bool {
    Profile { changed: 0, ..a.clone() } == Profile { changed: 0, ..b.clone() }
}

/// How deep folders can nest, and how long one name can be.
pub const MAX_FOLDER_DEPTH: usize = 6;
const MAX_FOLDER_NAME: usize = 64;

/// A folder path from a file or an import, in the one form the app uses.
pub fn normalize_folder(path: &str) -> String {
    path.replace('\\', "/")
        .split('/')
        .map(|name| name.chars().filter(|c| !c.is_control()).take(MAX_FOLDER_NAME).collect::<String>())
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .take(MAX_FOLDER_DEPTH)
        .collect::<Vec<_>>()
        .join("/")
}

/// Why this can't be one folder's name, if it can't.
pub fn folder_name_error(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        Some("Enter a name for the folder.")
    } else if name.contains(['/', '\\']) {
        Some("A folder name can't contain / or \\.")
    } else if name.chars().any(char::is_control) {
        Some("A folder name can't contain control characters.")
    } else if name.chars().count() > MAX_FOLDER_NAME {
        Some("That folder name is too long.")
    } else {
        None
    }
}

pub fn folder_parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub fn folder_leaf(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, leaf)| leaf)
}

pub fn join_folder(parent: &str, name: &str) -> String {
    if parent.is_empty() { name.to_string() } else { format!("{parent}/{name}") }
}

pub fn folder_depth(path: &str) -> usize {
    if path.is_empty() { 0 } else { path.split('/').count() }
}

/// This folder or something inside it. The separator keeps "Lab" from
/// matching "Lab 2".
pub fn in_folder(path: &str, folder: &str) -> bool {
    path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// `path` with the leading `from` replaced by `to`.
fn moved_path(path: &str, from: &str, to: &str) -> String {
    if in_folder(path, from) { format!("{to}{}", &path[from.len()..]) } else { path.to_string() }
}

/// `path` with `folder` itself taken out, so what was inside moves up a level.
fn without_folder(path: &str, folder: &str) -> String {
    if !in_folder(path, folder) {
        return path.to_string();
    }
    let parent = folder_parent(folder);
    match path[folder.len()..].trim_start_matches('/') {
        "" => parent.to_string(),
        rest => join_folder(parent, rest),
    }
}

/// Ordered collection of profiles, persisted to sessions.json.
pub struct ProfileStore {
    pub path: PathBuf,
    pub load_error: Option<String>,
    pub profiles: Vec<Profile>,
    /// Folders with no session in them yet. See [`ProfileStore::folders`].
    pub(crate) folders: Vec<String>,
    pub(crate) collapsed: Vec<String>,
    /// Sessions deleted here, so a sync deletes them elsewhere too.
    pub deleted: Vec<crate::sync::Tombstone>,
    /// The sessions as last read or written, to see what a save changes.
    saved: Vec<Profile>,
}

impl ProfileStore {
    pub fn open(path: PathBuf) -> Self {
        let mut store = ProfileStore {
            path,
            load_error: None,
            profiles: Vec::new(),
            folders: Vec::new(),
            collapsed: Vec::new(),
            deleted: Vec::new(),
            saved: Vec::new(),
        };
        store.load();
        store
    }

    pub fn default_path() -> PathBuf {
        config::config_dir().join("sessions.json")
    }

    /// A store holding `profiles`, not yet read from or written to `path`.
    pub fn with_profiles(path: PathBuf, profiles: Vec<Profile>) -> Self {
        ProfileStore {
            path,
            load_error: None,
            profiles,
            folders: Vec::new(),
            collapsed: Vec::new(),
            deleted: Vec::new(),
            saved: Vec::new(),
        }
    }

    pub fn load(&mut self) {
        *self = Self::with_profiles(self.path.clone(), Vec::new());
        let source = match fs::read(&self.path) {
            Ok(source) => source,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                self.load_error = Some(format!("Could not load sessions from {}: {error}", self.path.display()));
                return;
            }
        };
        let file: serde_json::Value = match serde_json::from_slice(&source) {
            Ok(file) => file,
            Err(error) => {
                self.load_error = Some(format!("Could not load sessions from {}: {error}", self.path.display()));
                return;
            }
        };
        let rows = file.get("sessions").and_then(|v| v.as_array());
        let mut damaged = rows.is_none() || file.get("version").is_some_and(|v| v.as_u64() != Some(1));
        let mut corrected = false;
        for row in rows.into_iter().flatten() {
            match serde_json::from_value::<Profile>(row.clone()) {
                Ok(profile) => {
                    // Lenient fields can substitute defaults even when the row parsed.
                    corrected |= !retains_fields(row, &serde_json::json!(&profile));
                    self.profiles.push(profile.sanitize());
                }
                Err(_) => damaged = true,
            }
        }
        let mut folders = |key: &str| {
            let Some(list) = file.get(key) else { return Vec::new() };
            let rows = list.as_array();
            damaged |= rows.is_none_or(|rows| rows.iter().any(|v| !v.is_string()));
            rows.into_iter()
                .flatten()
                .filter_map(|v| v.as_str())
                .map(normalize_folder)
                .filter(|p| !p.is_empty())
                .collect()
        };
        self.folders = folders("folders");
        self.collapsed = folders("collapsed_folders");
        if let Some(value) = file.get("deleted") {
            match serde_json::from_value(value.clone()) {
                Ok(deleted) => self.deleted = deleted,
                Err(_) => damaged = true,
            }
        }
        if damaged {
            self.load_error = Some(format!(
                "Could not load all sessions data from {}. Repair the file and reload before syncing.",
                self.path.display()
            ));
        }
        self.saved = self.profiles.clone();
        if self.load_error.is_none()
            && corrected
            && let Err(error) = backup_before_normalizing(&self.path)
        {
            self.load_error =
                Some(format!("Could not back up corrected sessions from {}: {error}", self.path.display()));
        }
        // Sessions from before sync get their ids once, so they stay the same.
        if self.load_error.is_none()
            && (corrected || self.profiles.iter().any(|p| p.sync_id.is_empty()))
            && let Err(error) = self.save()
        {
            self.load_error = Some(format!("Could not save session sync IDs: {error}"));
        }
    }

    /// Write the sessions, first giving new ones an id and stamping the
    /// change time of any that differ from the last save.
    pub fn save(&mut self) -> std::io::Result<()> {
        let now = crate::sync::now();
        let mut ids = HashSet::new();
        for profile in &mut self.profiles {
            if profile.sync_id.is_empty() || !ids.insert(profile.sync_id.clone()) {
                profile.sync_id = crate::sync::crypto::random_id();
                ids.insert(profile.sync_id.clone());
            }
            let before = self.saved.iter().find(|old| old.sync_id == profile.sync_id);
            let edited = before.is_some_and(|old| old.changed == profile.changed && !same_content(old, profile));
            if edited {
                profile.changed = crate::sync::edit_time(now, profile.changed).map_err(std::io::Error::other)?;
            } else if before.is_none() && profile.changed == 0 {
                profile.changed = now;
            }
        }
        let mut deleted = self.deleted.clone();
        for old in &self.saved {
            if !old.sync_id.is_empty() && !ids.contains(&old.sync_id) && !deleted.iter().any(|t| t.id == old.sync_id) {
                deleted.push(crate::sync::Tombstone { id: old.sync_id.clone(), at: now.max(old.changed) });
            }
        }
        crate::sync::prune(&mut deleted, now);
        self.write(deleted)
    }

    pub(crate) fn write(&mut self, deleted: Vec<crate::sync::Tombstone>) -> std::io::Result<()> {
        let payload = serde_json::json!({
            "version": 1,
            "sessions": self.profiles,
            "folders": self.folders(),
            "collapsed_folders": self.collapsed,
            "deleted": deleted,
        });
        let text = serde_json::to_string_pretty(&payload).map_err(std::io::Error::other)?;
        config::write_atomic(&self.path, &text)?;
        self.deleted = deleted;
        self.saved = self.profiles.clone();
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.name == name)
    }

    /// Insert or overwrite by name, then persist.
    pub fn put(&mut self, profile: Profile) -> std::io::Result<()> {
        self.change(|store| {
            if let Some(existing) = store.profiles.iter_mut().find(|p| p.name == profile.name) {
                // An edit keeps the session's sync identity, whatever the form held.
                let (sync_id, changed) = (existing.sync_id.clone(), existing.changed);
                *existing = Profile { sync_id, changed, extra: std::mem::take(&mut existing.extra), ..profile };
            } else {
                // Saving under a new name makes a separate session.
                store.profiles.push(Profile { sync_id: String::new(), changed: 0, ..profile });
                store.profiles.sort_by_key(|p| p.name.to_lowercase());
            }
        })
    }

    pub fn remove(&mut self, name: &str) -> std::io::Result<()> {
        if self.get(name).is_none() {
            return Ok(());
        }
        self.change(|store| store.profiles.retain(|p| p.name != name))
    }

    /// Every folder, parents right before their children, ignoring case.
    pub fn folders(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for path in self.folders.iter().chain(self.profiles.iter().map(|p| &p.folder)) {
            let mut current = path.as_str();
            while !current.is_empty() {
                if !all.iter().any(|known| known == current) {
                    all.push(current.to_string());
                }
                current = folder_parent(current);
            }
        }
        all.sort_by_key(|path| path.split('/').map(str::to_lowercase).collect::<Vec<_>>());
        all
    }

    pub fn is_collapsed(&self, path: &str) -> bool {
        self.collapsed.iter().any(|folder| folder == path)
    }

    /// Saved sessions in this folder and the folders inside it.
    pub fn sessions_in(&self, path: &str) -> usize {
        self.profiles.iter().filter(|p| in_folder(&p.folder, path)).count()
    }

    fn folder_taken(&self, path: &str) -> bool {
        self.folders().iter().any(|folder| folder.to_lowercase() == path.to_lowercase())
    }

    /// Why a folder can't be created at this path, if it can't.
    pub fn folder_create_error(&self, path: &str) -> Option<String> {
        if folder_depth(path) > MAX_FOLDER_DEPTH {
            Some(format!("Folders can only nest {MAX_FOLDER_DEPTH} levels deep."))
        } else if self.folder_taken(path) {
            Some(format!("There's already a folder called “{}” there.", folder_leaf(path)))
        } else {
            None
        }
    }

    /// Why a folder can't be renamed or moved to this path, if it can't.
    pub fn folder_move_error(&self, from: &str, to: &str) -> Option<String> {
        if in_folder(to, from) {
            return Some("A folder can't move inside itself.".into());
        }
        let deepest = self.folders().iter().filter(|f| in_folder(f, from)).map(|f| folder_depth(f)).max().unwrap_or(0);
        if folder_depth(to) + deepest - folder_depth(from) > MAX_FOLDER_DEPTH {
            return Some(format!("Folders can only nest {MAX_FOLDER_DEPTH} levels deep."));
        }
        // Renaming only the capitals of a name is not a clash with itself.
        if from.to_lowercase() != to.to_lowercase() && self.folder_taken(to) {
            return Some(format!("There's already a folder called “{}” there.", folder_leaf(to)));
        }
        None
    }

    /// Apply a change and persist it, or put everything back if that fails.
    fn change(&mut self, apply: impl FnOnce(&mut Self)) -> std::io::Result<()> {
        let before = (self.profiles.clone(), self.folders.clone(), self.collapsed.clone());
        self.folders = self.folders();
        apply(self);
        let saved = self.save();
        if saved.is_err() {
            (self.profiles, self.folders, self.collapsed) = before;
        }
        saved
    }

    /// Change every folder path the store holds.
    fn map_folders(&mut self, map: impl Fn(&str) -> String) {
        for profile in &mut self.profiles {
            profile.folder = map(&profile.folder);
        }
        for path in self.folders.iter_mut().chain(self.collapsed.iter_mut()) {
            *path = map(path);
        }
        self.folders.retain(|path| !path.is_empty());
        self.collapsed.retain(|path| !path.is_empty());
        self.folders.dedup();
    }

    pub fn create_folder(&mut self, path: &str) -> std::io::Result<()> {
        self.change(|store| store.folders.push(path.to_string()))
    }

    pub fn rename_folder(&mut self, from: &str, to: &str) -> std::io::Result<()> {
        self.change(|store| store.map_folders(|path| moved_path(path, from, to)))
    }

    /// Remove a folder and keep what's in it, one level up. Never deletes a session.
    pub fn delete_folder(&mut self, path: &str) -> std::io::Result<()> {
        self.change(|store| {
            store.collapsed.retain(|folder| folder != path);
            store.folders.retain(|folder| folder != path);
            store.map_folders(|current| without_folder(current, path));
        })
    }

    pub fn move_session(&mut self, name: &str, folder: &str) -> std::io::Result<()> {
        self.change(|store| {
            if let Some(profile) = store.profiles.iter_mut().find(|p| p.name == name) {
                profile.folder = folder.to_string();
            }
        })
    }

    pub fn toggle_collapsed(&mut self, path: &str) -> std::io::Result<()> {
        self.change(|store| {
            if store.is_collapsed(path) {
                store.collapsed.retain(|folder| folder != path);
            } else {
                store.collapsed.push(path.to_string());
            }
        })
    }

    pub fn names(&self) -> Vec<String> {
        self.profiles.iter().map(|p| p.name.clone()).collect()
    }
}

fn retains_fields(input: &serde_json::Value, loaded: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (input, loaded) {
        (Value::Object(a), Value::Object(b)) => a.iter().all(|(k, v)| b.get(k).is_some_and(|w| retains_fields(v, w))),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(v, w)| retains_fields(v, w)),
        (Value::Number(a), Value::Number(b)) if b.is_f64() => a.as_f64() == b.as_f64(),
        _ => input == loaded,
    }
}

fn backup_before_normalizing(path: &std::path::Path) -> std::io::Result<()> {
    let name = path.file_name().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "no file name"))?;
    let base = path.with_file_name(format!("{}.bak", name.to_string_lossy()));
    let target = if base.is_file() {
        path.with_file_name(format!("{}.bak-{}", name.to_string_lossy(), crate::sync::now()))
    } else {
        base
    };
    fs::copy(path, target).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by the Python release (json.dumps(indent=2) of the dataclass).
    const PYTHON_SESSIONS: &str = r#"{
  "version": 1,
  "sessions": [
    {
      "name": "core-switch",
      "kind": "ssh",
      "host": "10.0.0.1",
      "port": 2222,
      "username": "admin",
      "auth": "key",
      "key_file": "C:\\Users\\me\\.ssh\\id_ed25519",
      "device": "",
      "baud": 9600,
      "bytesize": 8,
      "parity": "None",
      "stopbits": 1,
      "rtscts": false,
      "xonxoff": false,
      "scrollback": 5000,
      "font_family": "",
      "font_size": 11,
      "log_path": "",
      "device_syntax": "cisco_ios"
    },
    {
      "name": "console",
      "kind": "serial",
      "device": "COM4",
      "baud": 115200,
      "parity": "Even",
      "stopbits": 1.5,
      "some_future_field": true
    }
  ]
}"#;

    fn store_with(text: &str) -> (tempfile::TempDir, ProfileStore) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        fs::write(&path, text).unwrap();
        let store = ProfileStore::open(path);
        (dir, store)
    }

    #[test]
    fn loads_sessions_written_by_the_python_release() {
        let (_dir, store) = store_with(PYTHON_SESSIONS);
        assert_eq!(store.names(), ["core-switch", "console"]);

        let ssh = store.get("core-switch").unwrap();
        assert_eq!(ssh.kind(), Kind::Ssh);
        assert_eq!(ssh.port, 2222);
        assert_eq!(ssh.auth(), Auth::Key);
        assert_eq!(ssh.device_syntax, "cisco_ios");

        let serial = store.get("console").unwrap();
        assert_eq!(serial.kind(), Kind::Serial);
        assert_eq!(serial.device, "COM4");
        assert_eq!(serial.baud, 115200);
        assert_eq!(serial.stopbits, 1.5);
        // Missing fields fall back to the defaults.
        assert_eq!(serial.font_size, 11);
        assert_eq!(serial.bytesize, 8);
    }

    #[test]
    fn a_bad_value_does_not_lose_the_session() {
        let (_dir, store) =
            store_with(r#"{"version": 1, "sessions": [{"name": "lab", "port": "twenty-two", "baud": null}]}"#);
        let lab = store.get("lab").unwrap();
        assert_eq!(lab.port, 22);
        assert_eq!(lab.baud, 9600);
    }

    #[test]
    fn corrected_values_are_backed_up_before_normalizing() {
        let original = br#"{"version":1,"sessions":[{"name":"lab","log_format":"future","favorite":"yes"}]}"#;
        let (dir, store) = store_with(std::str::from_utf8(original).unwrap());
        assert!(store.load_error.is_none());
        assert_eq!(fs::read(dir.path().join("sessions.json.bak")).unwrap(), original);
        assert!(!store.get("lab").unwrap().favorite);
        assert_eq!(store.get("lab").unwrap().log_format, "raw");

        let reloaded = ProfileStore::open(store.path.clone());
        assert!(reloaded.load_error.is_none());
        let backups = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("sessions.json.bak"))
            .count();
        assert_eq!(backups, 1);
    }

    #[test]
    fn damaged_files_still_block_without_backups() {
        for input in [
            "not json",
            r#"{"version":1}"#,
            r#"{"version":1,"sessions":{}}"#,
            r#"{"version":1,"sessions":[null]}"#,
            r#"{"version":2,"sessions":[]}"#,
            r#"{"version":1,"sessions":[],"folders":"nope"}"#,
            r#"{"version":1,"sessions":[],"collapsed_folders":[false]}"#,
            r#"{"version":1,"sessions":[],"deleted":"nope"}"#,
        ] {
            let (dir, store) = store_with(input);
            assert!(store.load_error.is_some(), "{input}");
            assert!(!dir.path().join("sessions.json.bak").exists(), "{input}");
        }
    }

    #[test]
    fn failed_correction_backup_keeps_the_error_and_original() {
        let original = br#"{"version":1,"sessions":[{"name":"lab","log_format":"future"}]}"#;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        fs::write(&path, original).unwrap();
        fs::create_dir(path.with_file_name("sessions.json.bak")).unwrap();

        let store = ProfileStore::open(path.clone());
        assert!(store.load_error.is_some());
        assert_eq!(fs::read(path).unwrap(), original);
    }

    #[test]
    fn older_sessions_get_keepalives_and_new_kinds_round_trip() {
        let (_dir, mut store) = store_with(PYTHON_SESSIONS);
        assert_eq!(store.get("core-switch").unwrap().keepalive, 60);

        for kind in Kind::ALL {
            let name = kind.as_str();
            store.put(Profile { name: name.into(), kind: name.into(), keepalive: 0, ..Profile::default() }).unwrap();
        }
        let reloaded = ProfileStore::open(store.path.clone());
        for kind in Kind::ALL {
            let profile = reloaded.get(kind.as_str()).unwrap();
            assert_eq!(profile.kind(), kind);
            assert_eq!(profile.keepalive, 0);
        }
    }

    #[test]
    fn older_sessions_get_auto_echo_and_del() {
        let (_dir, store) = store_with(PYTHON_SESSIONS);
        let profile = store.get("console").unwrap();
        assert_eq!(profile.local_echo(), LocalEcho::Auto);
        assert_eq!(profile.backspace(), Backspace::Del);
    }

    #[test]
    fn older_sessions_get_no_favorite_or_saved_color() {
        let (_dir, store) = store_with(PYTHON_SESSIONS);
        for profile in store.profiles {
            assert!(!profile.favorite);
            assert!(profile.tab_color.is_empty());
        }
    }

    #[test]
    fn logging_preferences_preserve_old_formats_and_require_explicit_password_opt_in() {
        let (_old_dir, old) = store_with(
            r#"{"version":1,"sessions":[{"name":"old"},{"name":"bad","log_passwords":"yes","log_format":42}]}"#,
        );
        for profile in &old.profiles {
            assert_eq!(profile.log_format, "raw");
            assert!(!profile.log_passwords);
            assert_eq!(profile.log_rotate_mb, 0);
            assert!(!profile.log_rotate_daily);
        }
        let dir = tempfile::tempdir().unwrap();
        let mut store = ProfileStore::open(dir.path().join("sessions.json"));
        let profile =
            Profile { name: "Lab".into(), host: "192.0.2.3".into(), log_passwords: true, ..Default::default() };
        store.put(profile.clone()).unwrap();
        let loaded = ProfileStore::open(store.path.clone());
        assert!(same_content(
            loaded.get("Lab").unwrap(),
            &Profile { sync_id: loaded.profiles[0].sync_id.clone(), ..profile.clone() }
        ));
        let export = export_profiles(&[profile]).unwrap();
        assert!(!parse_import(export.as_bytes()).unwrap().profiles[0].log_passwords);
        let imported = parse_import(
            br#"{"version":1,"sessions":[{"name":"Imported","kind":"ssh","host":"192.0.2.3","log_passwords":true}]}"#,
        )
        .unwrap();
        assert!(!imported.profiles[0].log_passwords);
        assert!(imported.warnings.iter().any(|note| note.contains("password logging disabled")));
    }

    #[test]
    fn favorite_and_saved_color_round_trip_and_load_leniently() {
        let (_dir, mut store) = store_with(
            r##"{"version":1,"sessions":[{"name":"bad","favorite":"yes","tab_color":17},{"name":"invalid","tab_color":"#gg0000"},{"name":"normalized","favorite":true,"tab_color":" AABBCC "}]}"##,
        );
        assert!(!store.get("bad").unwrap().favorite);
        assert!(store.get("bad").unwrap().tab_color.is_empty());
        assert!(store.get("invalid").unwrap().tab_color.is_empty());
        assert_eq!(store.get("normalized").unwrap().tab_color, "#aabbcc");
        store
            .put(Profile { name: "favorite".into(), favorite: true, tab_color: "#112233".into(), ..Profile::default() })
            .unwrap();
        let loaded = ProfileStore::open(store.path.clone());
        let favorite = loaded.get("favorite").unwrap();
        assert!(favorite.favorite);
        assert_eq!(favorite.tab_color, "#112233");
    }

    #[test]
    fn profile_exports_round_trip_all_protocols_and_supported_fields() {
        let profiles = Kind::ALL.map(|kind| Profile {
            name: format!("Lab {}", kind.label()),
            kind: kind.as_str().into(),
            host: "192.0.2.10".into(),
            port: 2222,
            username: "operator".into(),
            auth: "key".into(),
            key_file: "C:/example/id_ed25519".into(),
            jump_host: "bastion".into(),
            tunnels: vec![
                Tunnel { listen_port: 8080, host: "10.0.0.1".into(), port: 80, ..Tunnel::default() },
                Tunnel { kind: TunnelKind::Dynamic, listen_port: 1080, enabled: false, ..Tunnel::default() },
            ],
            device: "COM4".into(),
            baud: 115200,
            favorite: true,
            tab_color: "#aabbcc".into(),
            keepalive: 15,
            log_path: "example.log".into(),
            local_echo: "off".into(),
            backspace: "ctrl-h".into(),
            device_syntax: "cisco_ios".into(),
            enter_sends: "crlf".into(),
            lf_to_crlf: true,
            ..Profile::default()
        });
        let text = export_profiles(&profiles).unwrap();
        let payload: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(payload["version"], 1);
        assert_eq!(payload["sessions"].as_array().unwrap().len(), Kind::ALL.len());
        let imported = parse_import(text.as_bytes()).unwrap();
        // One "logging disabled" note each, plus the local shell's "runs … on this computer".
        assert_eq!(imported.warnings.len(), profiles.len() + 1);
        let expected = profiles.map(|mut profile| {
            profile.log_path.clear();
            profile
        });
        assert_eq!(imported.profiles, expected);
    }

    #[test]
    fn imports_disable_logging_without_touching_files_or_existing_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("startup.sh");
        fs::write(&target, "original startup contents\n").unwrap();
        let existing = Profile {
            name: "Existing".into(),
            host: "192.0.2.1".into(),
            log_path: target.display().to_string(),
            ..Default::default()
        };
        let incoming = ["raw", "text"].map(|format| Profile {
            name: format!("Imported {format}"),
            log_format: format.into(),
            log_passwords: true,
            ..existing.clone()
        });
        let mut payload: serde_json::Value = serde_json::from_str(&export_profiles(&incoming).unwrap()).unwrap();
        // An untrusted export may try to enable password logging as well.
        for profile in payload["sessions"].as_array_mut().unwrap() {
            profile["log_passwords"] = true.into();
        }
        let imported = parse_import(payload.to_string().as_bytes()).unwrap();
        assert_eq!(imported.profiles.len(), 2);
        assert!(imported.profiles.iter().all(|p| p.log_path.is_empty() && !p.log_passwords));
        assert_eq!(imported.warnings.iter().filter(|note| note.contains("choose a local log path")).count(), 2);
        let mut store = ProfileStore::with_profiles(
            dir.path().join("sessions.json"),
            merge_import(std::slice::from_ref(&existing), imported.profiles),
        );
        store.save().unwrap();
        let loaded = ProfileStore::open(store.path);
        let saved = loaded.get("Existing").unwrap();
        assert_eq!(saved, &Profile { sync_id: saved.sync_id.clone(), changed: saved.changed, ..existing });
        assert!(loaded.profiles[1..].iter().all(|p| p.log_path.is_empty() && !p.log_passwords));
        assert_eq!(fs::read_to_string(target).unwrap(), "original startup contents\n");
    }

    #[test]
    fn imported_unsupported_fields_do_not_pass_through_export_or_persistence() {
        let input = br#"{"version":1,"sessions":[{"name":"Lab","kind":"ssh","host":"192.0.2.1","password":"secret-password","private_key":"secret-key-material","known_hosts":"secret-trust"}]}"#;
        let imported = parse_import(input).unwrap();
        assert_eq!(imported.profiles.len(), 1);
        assert_eq!(imported.warnings.len(), 1);
        let text = export_profiles(&imported.profiles).unwrap();
        for secret in ["secret-password", "secret-key-material", "secret-trust", "known_hosts", "private_key"] {
            assert!(!text.contains(secret));
        }
        let dir = tempfile::tempdir().unwrap();
        let mut store = ProfileStore::with_profiles(dir.path().join("sessions.json"), imported.profiles);
        store.save().unwrap();
        let saved = fs::read_to_string(&store.path).unwrap();
        assert!(!saved.contains("secret-"));
    }

    #[test]
    fn import_rejects_invalid_envelopes_and_oversized_inputs() {
        for input in [
            "invalid",
            "[]",
            "{}",
            r#"{"version":2,"sessions":[]}"#,
            r#"{"version":"1","sessions":[]}"#,
            r#"{"version":1,"sessions":{}}"#,
        ] {
            assert!(parse_import(input.as_bytes()).is_err(), "{input}");
        }
        assert!(parse_import(&vec![b' '; 16 * 1024 * 1024 + 1]).is_err());
        assert!(parse_import(b"\xef\xbb\xbf{\"version\":1,\"sessions\":[]}").is_ok());
    }

    #[test]
    fn import_skips_malformed_and_incompatible_entries_without_changing_destination() {
        let input = br#"{"version":1,"sessions":[
            {"name":"SSH","kind":"ssh","host":"192.0.2.1"},
            {"name":"Telnet","kind":"telnet","host":"192.0.2.2"},
            {"name":"Bad port","kind":"ssh","host":"192.0.2.3","port":"22"},
            {"name":"Zero port","kind":"ssh","host":"192.0.2.3","port":0},
            {"name":"Huge port","kind":"ssh","host":"192.0.2.3","port":65536},
            {"name":"Missing host","kind":"ssh"},
            {"name":"Unsupported","kind":"ftp","host":"192.0.2.3"},
            {"name":"Missing protocol","host":"192.0.2.3"},
            {"name":"Raw no port","kind":"raw","host":"192.0.2.3"},
            {"name":"Bad serial","kind":"serial","device":"COM4","stopbits":1.5},
            {"name":"No serial device","kind":"serial"},
            {"name":"Bad bool","kind":"ssh","host":"192.0.2.3","favorite":"yes"},
            {"name":"Bad font","kind":"ssh","host":"192.0.2.3","font_size":-1},
            {"name":"Bad enter","kind":"serial","device":"COM4","enter_sends":"nl"},
            {"name":"Valid serial","kind":"serial","device":"COM4"},
            false
        ]}"#;
        let imported = parse_import(input).unwrap();
        assert_eq!(
            imported.profiles.iter().map(|profile| profile.name.as_str()).collect::<Vec<_>>(),
            ["SSH", "Telnet", "Valid serial"]
        );
        assert_eq!(imported.profiles[0].port, 22);
        assert_eq!(imported.profiles[1].port, 23);
        assert_eq!(imported.warnings.len(), 13);
        assert_eq!((imported.profiles[2].enter_sends.as_str(), imported.profiles[2].lf_to_crlf), ("cr", false));
    }

    #[test]
    fn local_shells_import_with_a_note_naming_what_runs() {
        let imported = parse_import(
            br#"{"version":1,"sessions":[
                {"name":"PS","kind":"local","device":" pwsh.exe ","host":"-NoLogo","explorer_local":"//attacker/share"},
                {"name":"Default","kind":"local"},
                {"name":"Sneaky","kind":"local","device":"cmd.exe","host":"/k echo\u0007"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(imported.profiles.len(), 2);
        assert_eq!(imported.profiles[0].kind(), Kind::Local);
        assert_eq!(imported.profiles[0].device, "pwsh.exe");
        assert_eq!(imported.profiles[0].host, "-NoLogo");
        // A start folder is a path on the exporting computer: never imported.
        assert_eq!(imported.profiles[0].explorer_local, "");
        assert_eq!(
            imported.warnings,
            [
                "PS: runs pwsh.exe -NoLogo on this computer",
                "PS: 1 unsupported field(s) ignored; only supported profile settings are imported",
                "Default: runs default shell on this computer",
                "Session 3 skipped: Sneaky: invalid local shell command",
            ]
        );
        assert!(!Kind::Local.is_network() && !Kind::Local.is_ssh());
        assert_eq!(Kind::parse("local"), Kind::Local);
    }

    #[test]
    fn import_clears_invalid_colors_with_a_preview_note() {
        let imported = parse_import(
            br#"{"version":1,"sessions":[{"name":"Lab","kind":"ssh","host":"192.0.2.1","tab_color":"invalid"}]}"#,
        )
        .unwrap();
        assert!(imported.profiles[0].tab_color.is_empty());
        assert_eq!(imported.warnings, ["Lab: invalid tab color cleared"]);
    }

    #[test]
    fn merge_import_preserves_existing_profiles_and_reserves_case_insensitive_suffixes() {
        let profile = |name: &str| Profile { name: name.into(), host: "192.0.2.1".into(), ..Profile::default() };
        let existing = [profile("LAB"), profile("Lab (Imported 1)")];
        let merged = merge_import(&existing, [profile("lab"), profile("Lab"), profile("Other")]);
        assert_eq!(merged[..2], existing);
        assert_eq!(
            merged.iter().map(|profile| profile.name.as_str()).collect::<Vec<_>>(),
            ["LAB", "Lab (Imported 1)", "lab (Imported 2)", "Lab (Imported 3)", "Other"]
        );
    }

    #[test]
    fn auto_echo_is_only_for_telnet_servers_that_do_not_echo() {
        for kind in Kind::ALL {
            assert!(LocalEcho::On.applies(kind, true));
            assert!(!LocalEcho::Off.applies(kind, false));
            assert_eq!(LocalEcho::Auto.applies(kind, false), kind == Kind::Telnet, "{kind:?}");
            assert!(!LocalEcho::Auto.applies(kind, true));
        }
        for option in LocalEcho::ALL {
            assert_eq!(LocalEcho::parse(option.as_str()), option);
        }
    }

    #[test]
    fn jump_chains_resolve_first_hop_first_and_refuse_loops_and_long_chains() {
        let hop = |name: &str, jump: &str| Profile { name: name.into(), jump_host: jump.into(), ..Profile::default() };
        let saved = vec![hop("edge", ""), hop("core", "edge"), hop("a", "b"), hop("b", "a")];
        let names = |chain: Vec<Profile>| chain.into_iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(names(jump_chain(&hop("router", "core"), &saved).unwrap()), ["edge", "core"]);
        assert!(jump_chain(&hop("router", ""), &saved).unwrap().is_empty());
        assert!(jump_chain(&hop("router", "a"), &saved).unwrap_err().contains("loop back"));
        assert!(jump_chain(&hop("edge", "edge"), &saved).unwrap_err().contains("loop back"));
        assert!(jump_chain(&hop("router", "gone"), &saved).unwrap_err().contains("not a saved SSH session"));
        let serial = vec![Profile { name: "console".into(), kind: "serial".into(), ..Profile::default() }];
        assert!(jump_chain(&hop("router", "console"), &serial).is_err());

        // h0 -> h1 -> ... -> h6, which connects directly.
        let long: Vec<_> =
            (0..7).map(|i| hop(&format!("h{i}"), &if i < 6 { format!("h{}", i + 1) } else { String::new() })).collect();
        assert_eq!(jump_chain(&hop("router", "h2"), &long).unwrap().len(), MAX_JUMP_HOSTS);
        assert!(jump_chain(&hop("router", "h1"), &long).unwrap_err().contains("more than 5"));
    }

    #[test]
    fn imported_tunnels_keep_valid_rules_and_never_listen_beyond_loopback() {
        // Older files have no tunnels; a bad list loads as none rather than losing the session.
        let old: Profile = serde_json::from_str(r#"{"name":"a","host":"h"}"#).unwrap();
        assert!(old.tunnels.is_empty());
        let bad: Profile = serde_json::from_str(r#"{"name":"a","tunnels":"nope"}"#).unwrap();
        assert!(bad.tunnels.is_empty());

        let text = r#"{"version":1,"sessions":[
            {"name":"r","kind":"ssh","host":"h","tunnels":[
                {"kind":"local","listen_port":8080,"host":" 10.0.0.1 ","port":80,"allow_others":true},
                {"kind":"remote","listen_port":2222,"host":"localhost","port":22,"enabled":false},
                {"kind":"dynamic","listen_port":1080},
                {"kind":"sideways","listen_port":1,"host":"h","port":1},
                {"kind":"local","listen_port":70000,"host":"h","port":1},
                {"kind":"local","listen_port":1,"host":"","port":1},
                {"kind":"local","listen_port":1,"host":"h","port":1,"allow_others":"yes"},
                "L8080"
            ]},
            {"name":"s","kind":"ssh","host":"h","tunnels":{"kind":"local"}}
        ]}"#;
        let batch = parse_import(text.as_bytes()).unwrap();
        assert_eq!(batch.profiles.len(), 1, "{:?}", batch.warnings);
        let tunnels = &batch.profiles[0].tunnels;
        let labels: Vec<String> = tunnels.iter().map(Tunnel::label).collect();
        assert_eq!(labels, ["L 8080 → 10.0.0.1:80", "R 2222 → localhost:22", "D 1080 (SOCKS)"]);
        assert!(tunnels.iter().all(|t| !t.allow_others));
        assert_eq!(tunnels.iter().map(|t| t.enabled).collect::<Vec<_>>(), [true, false, true]);
        let notes = batch.warnings.join("\n");
        assert!(notes.contains("listening for other computers switched off"), "{notes}");
        for skipped in 4..=8 {
            assert!(notes.contains(&format!("tunnel {skipped} skipped")), "{notes}");
        }
        assert!(notes.contains("s: tunnels must be a list"), "{notes}");
        assert!(!notes.contains("unsupported field"), "{notes}");
    }

    #[test]
    fn forward_settings_parse_simple_listen_and_destination_forms() {
        assert_eq!(parse_listen("8080"), Some((8080, false)));
        assert_eq!(parse_listen("localhost:8080"), Some((8080, false)));
        assert_eq!(parse_listen("[::1]:8080"), Some((8080, false)));
        assert_eq!(parse_listen("*:8080"), Some((8080, true)));
        assert_eq!(parse_listen(":8080"), Some((8080, true)));
        assert_eq!(parse_listen("192.0.2.5:8080"), None);
        assert_eq!(parse_listen("0"), None);
        assert_eq!(parse_listen("/tmp/sock"), None);
        assert_eq!(parse_destination("host:80"), Some(("host".into(), 80)));
        assert_eq!(parse_destination("[fd00::1]:443"), Some(("fd00::1".into(), 443)));
        assert_eq!(parse_destination("host/22"), Some(("host".into(), 22)));
        assert_eq!(parse_destination("host"), None);
        assert_eq!(parse_destination(":80"), None);
        assert_eq!(parse_destination("host:0"), None);
    }

    #[test]
    fn imports_keep_jump_hosts_pointing_at_the_imported_session() {
        let existing = vec![Profile { name: "bastion".into(), ..Profile::default() }];
        let incoming = vec![
            Profile { name: "bastion".into(), host: "192.0.2.1".into(), ..Profile::default() },
            Profile { name: "router".into(), jump_host: "bastion".into(), ..Profile::default() },
        ];
        let merged = merge_import(&existing, incoming);
        assert_eq!(merged[2].jump_host, "bastion (Imported 1)");
        assert_eq!(merged[0].jump_host, "");
        // A duplicate inside the import doesn't capture the first one's name.
        let twins = vec![
            Profile { name: "edge".into(), ..Profile::default() },
            Profile { name: "edge".into(), ..Profile::default() },
            Profile { name: "router".into(), jump_host: "edge".into(), ..Profile::default() },
        ];
        assert_eq!(merge_import(&[], twins)[2].jump_host, "edge");

        let text = r#"{"version":1,"sessions":[{"name":"r","kind":"ssh","host":"h","jump_host":"bad\u0007"},{"name":"s","kind":"ssh","host":"h","jump_host":5}]}"#;
        let batch = parse_import(text.as_bytes()).unwrap();
        assert_eq!(batch.profiles.len(), 1);
        assert_eq!(batch.profiles[0].jump_host, "");
        assert!(batch.warnings.iter().any(|w| w.contains("invalid jump host cleared")), "{:?}", batch.warnings);
        assert!(batch.warnings.iter().any(|w| w.contains("jump_host must be text")), "{:?}", batch.warnings);
    }

    #[test]
    fn garbage_file_loads_as_empty() {
        let (_dir, store) = store_with("{ not json");
        assert!(store.profiles.is_empty());
    }

    #[test]
    fn saving_under_a_new_name_keeps_the_original_sync_identity() {
        let (_dir, mut store) = store_with(PYTHON_SESSIONS);
        let original = store.get("core-switch").unwrap().clone();
        store.put(Profile { name: "A copy".into(), ..original.clone() }).unwrap();
        assert_eq!(store.get("core-switch"), Some(&original));
        let copy_id = store.get("A copy").unwrap().sync_id.clone();
        assert_ne!(copy_id, original.sync_id);
        store.remove("A copy").unwrap();
        assert_eq!(store.deleted[0].id, copy_id);
    }

    #[test]
    fn failed_profile_changes_leave_the_sync_payload_intact() {
        let (dir, mut store) = store_with(PYTHON_SESSIONS);
        let original = store.profiles.clone();
        store.path = dir.path().to_owned();
        assert!(store.remove("core-switch").is_err());
        assert_eq!(store.profiles, original);
        assert!(store.deleted.is_empty());
        assert!(store.put(Profile { host: "edited".into(), ..original[0].clone() }).is_err());
        assert_eq!(store.profiles, original);
    }

    #[test]
    fn put_sorts_new_names_and_overwrites_existing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ProfileStore::open(dir.path().join("sessions.json"));
        for name in ["beta", "Alpha", "gamma"] {
            store.put(Profile { name: name.into(), ..Profile::default() }).unwrap();
        }
        assert_eq!(store.names(), ["Alpha", "beta", "gamma"]);

        store.put(Profile { name: "beta".into(), host: "new".into(), ..Profile::default() }).unwrap();
        assert_eq!(store.names(), ["Alpha", "beta", "gamma"]);
        assert_eq!(store.get("beta").unwrap().host, "new");

        store.remove("Alpha").unwrap();
        let reloaded = ProfileStore::open(store.path.clone());
        assert_eq!(reloaded.names(), ["beta", "gamma"]);
    }

    #[test]
    fn saved_file_keeps_the_python_layout() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ProfileStore::open(dir.path().join("sessions.json"));
        store.put(Profile { name: "lab".into(), ..Profile::default() }).unwrap();
        let raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(&store.path).unwrap()).unwrap();
        assert_eq!(raw["version"], 1);
        let session = &raw["sessions"][0];
        for key in [
            "name",
            "kind",
            "favorite",
            "tab_color",
            "host",
            "port",
            "keepalive",
            "username",
            "auth",
            "key_file",
            "device",
            "baud",
            "bytesize",
            "parity",
            "stopbits",
            "rtscts",
            "xonxoff",
            "scrollback",
            "font_family",
            "font_size",
            "log_path",
            "local_echo",
            "backspace",
            "device_syntax",
        ] {
            assert!(session.get(key).is_some(), "missing {key}");
        }
    }
}
