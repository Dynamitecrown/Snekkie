//! App-wide preferences: color theme and defaults for new sessions.
//!
//! Distinct from a Profile (one saved connection): this is the one set of
//! look-and-feel settings shared by the whole app. Same settings.json as the
//! Python releases.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::config;
use crate::profiles::lenient;

/// Keys every theme carries.
pub const THEME_KEYS: [&str; 4] = ["fg", "bg", "cursor", "selection"];

pub const DEFAULT_THEME: &str = "Snekkie Dark";

/// Built-in presets: foreground, background, cursor, selection.
pub const THEMES: [(&str, [&str; 4]); 30] = [
    ("Snekkie Dark", ["#e1e4df", "#151716", "#9bc88a", "#334436"]),
    ("Solarized Dark", ["#93a1a1", "#002b36", "#268bd2", "#073642"]),
    ("Solarized Light", ["#52676f", "#fdf6e3", "#268bd2", "#eee8d5"]),
    ("Monokai", ["#f8f8f2", "#272822", "#a6e22e", "#49483e"]),
    ("Classic Green", ["#33ff33", "#0c0c0c", "#33ff33", "#1f4d1f"]),
    ("High Contrast", ["#ffffff", "#000000", "#ffff00", "#444444"]),
    ("Monochrome Green", ["#66ff66", "#081008", "#99ff99", "#205020"]),
    ("CRT", ["#72f792", "#07110b", "#a4ffbb", "#214b30"]),
    ("CRT Super", ["#72f792", "#07110b", "#a4ffbb", "#214b30"]),
    ("E-Ink Super", ["#252722", "#ecece2", "#343830", "#c6c9bb"]),
    ("Blueprint Super", ["#ccecff", "#102c49", "#73d5ff", "#284e6b"]),
    ("Amber Super", ["#ffd078", "#1c1209", "#ffe0a3", "#634323"]),
    ("Space Super", ["#e6ecff", "#060a18", "#8fb8ff", "#2c3f73"]),
    ("Neon Super", ["#f4ebff", "#0f0a22", "#ff5fd9", "#4a2a7a"]),
    ("Sonar Super", ["#9df6e2", "#04181b", "#41ffcb", "#11504d"]),
    ("Amber Terminal", ["#ffbf5a", "#171008", "#ffda91", "#604018"]),
    ("Midnight Blue", ["#d7e3ff", "#101827", "#82b5ff", "#29466d"]),
    ("Ocean", ["#c7ece8", "#0c242b", "#5de0c7", "#24535d"]),
    ("Purple Haze", ["#e8dcf5", "#21182d", "#c19aff", "#4b3665"]),
    ("Soft Grey", ["#dddddd", "#242424", "#f0f0f0", "#505050"]),
    ("Paper Light", ["#30372f", "#f3f3ed", "#496b49", "#d6dfcf"]),
    ("Frost Light", ["#293b44", "#f0f5f5", "#236d7b", "#c9dfe2"]),
    ("Copper Night", ["#eee2d6", "#1c1a18", "#d5a57e", "#4b3b30"]),
    ("Forest Night", ["#dce8dd", "#171d19", "#94c6a3", "#33493a"]),
    ("Aurora", ["#d9f2e6", "#0e1b22", "#5ff0b0", "#234a4a"]),
    ("Rose Dusk", ["#f2dfe3", "#241820", "#f08aa8", "#553044"]),
    ("Graphite", ["#d4d7dc", "#1b1d21", "#7fb2ff", "#3a404a"]),
    ("Ember", ["#f3e2cf", "#1d1310", "#ff8a4c", "#5a3022"]),
    ("Sandstone Light", ["#3f352a", "#f4ecdd", "#9a5620", "#e3d3b8"]),
    ("Harbor Light", ["#22364a", "#eef3f8", "#1f6fb2", "#c9dcec"]),
];

/// Themes that have been renamed. A settings.json written before the app
/// was renamed still says "PyTerm Dark".
const THEME_ALIASES: [(&str, &str); 1] = [("PyTerm Dark", "Snekkie Dark")];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppAppearance {
    #[default]
    Standard,
    Crt,
    EInk,
    Blueprint,
    Amber,
    Space,
    Neon,
    Sonar,
}

impl AppAppearance {
    pub const ALL: [Self; 8] =
        [Self::Standard, Self::Crt, Self::EInk, Self::Blueprint, Self::Amber, Self::Space, Self::Neon, Self::Sonar];
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Crt => "CRT monitor",
            Self::EInk => "E-Ink reader",
            Self::Blueprint => "Blueprint console",
            Self::Amber => "Amber workstation",
            Self::Space => "Space observatory",
            Self::Neon => "Neon grid",
            Self::Sonar => "Sonar console",
        }
    }
}

/// Static terminal effects, independent of the animation settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeEffects {
    #[serde(deserialize_with = "lenient")]
    pub monochrome: bool,
    #[serde(deserialize_with = "lenient")]
    pub crt: bool,
    #[serde(deserialize_with = "lenient")]
    pub retro_ui: bool,
    #[serde(deserialize_with = "lenient")]
    pub appearance: AppAppearance,
}

impl ThemeEffects {
    pub fn appearance(self) -> AppAppearance {
        if self.appearance == AppAppearance::Standard && self.retro_ui { AppAppearance::Crt } else { self.appearance }
    }
    pub fn is_super(self) -> bool {
        self.appearance() != AppAppearance::Standard
    }
}

/// A theme's resolved colors and terminal effects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub fg: Color32,
    pub bg: Color32,
    pub cursor: Color32,
    pub selection: Color32,
    pub effects: ThemeEffects,
}

impl Default for Theme {
    fn default() -> Self {
        preset(DEFAULT_THEME).unwrap()
    }
}

/// Parse "#rrggbb" (or "rrggbb").
pub fn parse_hex(s: &str) -> Option<Color32> {
    let hex = s.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub fn to_hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

fn preset(name: &str) -> Option<Theme> {
    let name = THEME_ALIASES.iter().find(|(old, _)| *old == name).map_or(name, |(_, new)| new);
    THEMES.iter().find(|(n, _)| *n == name).map(|(_, [fg, bg, cursor, selection])| Theme {
        fg: parse_hex(fg).unwrap(),
        bg: parse_hex(bg).unwrap(),
        cursor: parse_hex(cursor).unwrap(),
        selection: parse_hex(selection).unwrap(),
        effects: ThemeEffects {
            monochrome: matches!(
                name,
                "Monochrome Green"
                    | "CRT"
                    | "CRT Super"
                    | "Amber Terminal"
                    | "Paper Light"
                    | "Frost Light"
                    | "E-Ink Super"
                    | "Blueprint Super"
                    | "Amber Super"
                    | "Sonar Super"
            ),
            crt: matches!(name, "CRT" | "CRT Super" | "Amber Super"),
            retro_ui: name == "CRT Super",
            appearance: match name {
                "E-Ink Super" => AppAppearance::EInk,
                "Blueprint Super" => AppAppearance::Blueprint,
                "Amber Super" => AppAppearance::Amber,
                "Space Super" => AppAppearance::Space,
                "Neon Super" => AppAppearance::Neon,
                "Sonar Super" => AppAppearance::Sonar,
                _ => AppAppearance::Standard,
            },
        },
    })
}

pub fn is_builtin(name: &str) -> bool {
    THEMES.iter().any(|(n, _)| *n == name)
}

/// A theme saved by the user, as stored in settings.json.
pub type Scheme = BTreeMap<String, String>;

impl Theme {
    /// Build from a stored scheme, falling back per key to the default
    /// theme so a hand-edited file missing one color still works.
    pub fn from_scheme(scheme: &Scheme) -> Theme {
        let base = Theme::default();
        let get = |key: &str, fallback: Color32| scheme.get(key).and_then(|v| parse_hex(v)).unwrap_or(fallback);
        Theme {
            fg: get("fg", base.fg),
            bg: get("bg", base.bg),
            cursor: get("cursor", base.cursor),
            selection: get("selection", base.selection),
            effects: ThemeEffects {
                monochrome: scheme.get("monochrome").is_some_and(|v| v == "true"),
                crt: scheme.get("crt").is_some_and(|v| v == "true"),
                retro_ui: scheme.get("retro_ui").is_some_and(|v| v == "true"),
                appearance: scheme
                    .get("appearance")
                    .and_then(|v| serde_json::from_value(serde_json::Value::String(v.clone())).ok())
                    .unwrap_or_default(),
            },
        }
    }

    pub fn to_scheme(self) -> Scheme {
        let mut scheme: Scheme =
            [("fg", self.fg), ("bg", self.bg), ("cursor", self.cursor), ("selection", self.selection)]
                .into_iter()
                .map(|(k, v)| (k.to_string(), to_hex(v)))
                .collect();
        // Ordinary themes keep the original four-key format.
        for (key, enabled) in
            [("monochrome", self.effects.monochrome), ("crt", self.effects.crt), ("retro_ui", self.effects.retro_ui)]
        {
            if enabled {
                scheme.insert(key.into(), "true".into());
            }
        }
        if self.effects.appearance != AppAppearance::Standard {
            scheme.insert(
                "appearance".into(),
                serde_json::to_value(self.effects.appearance).unwrap().as_str().unwrap().into(),
            );
        }
        scheme
    }
}

/// One of the user's own highlights, drawn over device highlighting in
/// every session. Display only, like device highlighting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HighlightRule {
    #[serde(deserialize_with = "lenient")]
    pub text: String,
    /// `text` is a regular expression rather than plain text.
    #[serde(deserialize_with = "lenient")]
    pub regex: bool,
    #[serde(deserialize_with = "lenient")]
    pub match_case: bool,
    /// "#rrggbb" text color.
    #[serde(deserialize_with = "lenient")]
    pub color: String,
    #[serde(deserialize_with = "lenient")]
    pub bold: bool,
}

impl Default for HighlightRule {
    fn default() -> Self {
        HighlightRule { text: String::new(), regex: false, match_case: false, color: "#ffd75f".into(), bold: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    #[serde(deserialize_with = "lenient")]
    pub theme: String,
    #[serde(deserialize_with = "lenient")]
    pub custom_fg: String,
    #[serde(deserialize_with = "lenient")]
    pub custom_bg: String,
    #[serde(deserialize_with = "lenient")]
    pub custom_cursor: String,
    #[serde(deserialize_with = "lenient")]
    pub custom_selection: String,
    #[serde(deserialize_with = "lenient")]
    pub custom_effects: ThemeEffects,
    /// Themes the user saved, including any optional terminal effects.
    #[serde(deserialize_with = "lenient_themes")]
    pub saved_themes: BTreeMap<String, Scheme>,
    // Defaults filled into a brand-new session's Advanced tab.
    #[serde(deserialize_with = "lenient")]
    pub font_family: String,
    #[serde(deserialize_with = "lenient")]
    pub font_size: u32,
    #[serde(deserialize_with = "lenient")]
    pub scrollback: u32,
    #[serde(deserialize_with = "lenient")]
    pub show_sidebar: bool,
    /// Ask GitHub for a newer release each time Snekkie starts.
    #[serde(deserialize_with = "lenient")]
    pub check_for_updates: bool,
    /// No update requests; ask before DNS and non-local connections.
    #[serde(deserialize_with = "lenient")]
    pub offline_mode: bool,
    /// Let AI agents on this computer use open sessions over MCP.
    #[serde(deserialize_with = "lenient")]
    pub agent_access: bool,
    /// Agents may also transfer and change files, on servers and this computer.
    #[serde(deserialize_with = "lenient")]
    pub agent_file_access: bool,
    /// Agents may also see and type into local shell tabs, which run on this computer.
    #[serde(deserialize_with = "lenient")]
    pub agent_local_shells: bool,
    /// Glow, sweep and pulse while an agent reads or types; off holds the cues steady.
    #[serde(deserialize_with = "lenient_right_click_paste")]
    pub agent_animations: bool,
    /// File explorers list names starting with a dot.
    #[serde(deserialize_with = "lenient_right_click_paste")]
    pub explorer_show_hidden: bool,
    /// The program Edit opens server files in. Empty means the system's default app.
    #[serde(deserialize_with = "lenient")]
    pub explorer_editor: String,
    /// Automatically press Space at paging prompts during show commands.
    #[serde(deserialize_with = "lenient")]
    pub auto_paging: bool,
    /// The hidden Invade game, revealed in About Snekkie. Off until turned on there.
    #[serde(deserialize_with = "lenient")]
    pub invade: bool,
    /// The hidden Network Farm, revealed in About Snekkie. Off until turned on there.
    #[serde(deserialize_with = "lenient")]
    pub network_farm: bool,
    /// PuTTY-style direct paste; false opens the terminal menu on right-click.
    #[serde(deserialize_with = "lenient_right_click_paste")]
    pub right_click_paste: bool,
    /// Review multiline clipboard text before it reaches the device.
    #[serde(deserialize_with = "lenient_right_click_paste")]
    pub preview_multiline_paste: bool,
    #[serde(deserialize_with = "lenient_paste_delay")]
    pub paste_delay_ms: u64,
    /// Remote programs may write the local clipboard with OSC 52. Never read.
    #[serde(deserialize_with = "lenient")]
    pub remote_clipboard: bool,
    /// Tabs show the window title the far end sets instead of the profile name.
    #[serde(deserialize_with = "lenient")]
    pub remote_titles: bool,
    /// Shared by every device syntax and all open sessions.
    #[serde(deserialize_with = "lenient")]
    pub highlighting_intensity: u8,
    /// At most `highlight::MAX_USER_RULES`, applied in order.
    #[serde(deserialize_with = "lenient")]
    pub highlight_rules: Vec<HighlightRule>,
    #[serde(deserialize_with = "lenient")]
    pub animations: Animations,
    /// A row of pinned snippet buttons above the terminal.
    #[serde(deserialize_with = "lenient")]
    pub button_bar: bool,
    /// Reopen saved-session tabs, disconnected, on the next start.
    #[serde(deserialize_with = "lenient")]
    pub restore_tabs: bool,
    /// The tabs open when Snekkie last closed, while `restore_tabs` is on.
    #[serde(deserialize_with = "lenient")]
    pub last_tabs: LastTabs,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub sync_gist_id: Option<String>,
    #[serde(deserialize_with = "lenient")]
    pub sync_discovered_at: i64,
}

/// Open tabs by saved profile name. No connection details, never secrets.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastTabs {
    pub tabs: Vec<LastTab>,
    /// Split view columns, top to bottom, as indexes into `tabs`.
    pub split: Vec<Vec<usize>>,
    pub active: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LastTab {
    pub profile: String,
    /// A file explorer tab rather than a terminal.
    pub explorer: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            theme: DEFAULT_THEME.into(),
            custom_fg: "#e1e4df".into(),
            custom_bg: "#151716".into(),
            custom_cursor: "#9bc88a".into(),
            custom_selection: "#334436".into(),
            custom_effects: ThemeEffects::default(),
            saved_themes: BTreeMap::new(),
            font_family: String::new(),
            font_size: 11,
            scrollback: 5000,
            show_sidebar: true,
            check_for_updates: true,
            offline_mode: false,
            agent_access: false,
            agent_file_access: false,
            agent_local_shells: false,
            agent_animations: true,
            explorer_show_hidden: true,
            explorer_editor: String::new(),
            auto_paging: false,
            invade: false,
            network_farm: false,
            right_click_paste: true,
            preview_multiline_paste: true,
            paste_delay_ms: crate::paste::DEFAULT_DELAY_MS,
            remote_clipboard: false,
            remote_titles: false,
            highlighting_intensity: crate::terminal::highlight::DEFAULT_INTENSITY,
            highlight_rules: Vec::new(),
            animations: Animations::default(),
            button_bar: false,
            restore_tabs: false,
            last_tabs: LastTabs::default(),
            sync_gist_id: None,
            sync_discovered_at: 0,
        }
    }
}

fn lenient_right_click_paste<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_bool().unwrap_or(true))
}

fn lenient_paste_delay<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_u64().unwrap_or(crate::paste::DEFAULT_DELAY_MS).min(crate::paste::MAX_DELAY_MS))
}

/// Declares one kind of animation: its styles, each with the name stored in
/// settings.json, the label Preferences shows and a line of hover help. An
/// unknown name in the file falls back to the default style.
macro_rules! animation_kind {
    (
        $(#[$meta:meta])*
        $name:ident, default $default:ident,
        { $($variant:ident = $key:literal, $label:literal, $help:literal;)+ }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $key)] $variant,)+
        }

        impl Default for $name {
            fn default() -> Self {
                $name::$default
            }
        }

        impl $name {
            pub const ALL: &[$name] = &[$($name::$variant),+];

            pub fn label(self) -> &'static str {
                match self {
                    $($name::$variant => $label,)+
                }
            }

            pub fn help(self) -> &'static str {
                match self {
                    $($name::$variant => $help,)+
                }
            }
        }
    };
}

animation_kind! {
    /// How the cursor gets from one cell to the next.
    CursorMotion, default Glide, {
        Off = "off", "Off", "The cursor jumps straight to its new cell.";
        Glide = "glide", "Glide", "The cursor slides to its new cell and eases to a stop.";
        Spring = "spring", "Spring", "The cursor springs to its new cell, overshooting a little before settling.";
        Smear = "smear", "Smear", "The cursor stretches toward its new cell and its tail catches up.";
        Ghost = "ghost", "Ghost", "The cursor jumps, leaving fading afterimages along the way it went.";
    }
}

animation_kind! {
    /// How the cursor blinks while the terminal has the keyboard.
    CursorBlink, default Fade, {
        Classic = "classic", "Classic", "The cursor switches on and off, as it does with animations off.";
        Fade = "fade", "Fade", "The cursor fades out and back in.";
        Pulse = "pulse", "Pulse", "The cursor dims and brightens without ever disappearing.";
        Glow = "glow", "Glow", "The cursor stays on, with a soft halo that swells and fades around it.";
        Heartbeat = "heartbeat", "Heartbeat", "The cursor rests dim and gives two quick pulses, then waits.";
        Steady = "steady", "Steady", "The cursor stays fully visible without blinking or a halo.";
    }
}

animation_kind! {
    /// What a character you type does when it lands on the screen.
    TypedText, default Pop, {
        Off = "off", "Off", "Typed characters appear as they are.";
        Pop = "pop", "Pop", "Each character pops in a little larger, in the cursor color, then settles.";
        Bounce = "bounce", "Bounce", "Each character drops into place with a small bounce.";
        Flash = "flash", "Flash", "The cell behind each character flashes the cursor color and fades.";
        Fade = "fade", "Fade", "Each character fades in.";
        Stamp = "stamp", "Stamp", "Each character stamps down from above and settles into the cell.";
        Laser = "laser", "Laser", "A bright laser pulse writes each character, then cools.";
        Jelly = "jelly", "Jelly", "Each character lands soft and wobbles in size before it settles.";
        Neon = "neon", "Neon", "Each character stutters on in the cursor color, like a neon tube.";
    }
}

animation_kind! {
    /// Particles thrown off the cursor on each keystroke.
    KeystrokeBurst, default Sparks, {
        Off = "off", "Off", "Nothing comes off the cursor.";
        Sparks = "sparks", "Sparks", "A spray of sparks in the cursor color that fall away.";
        Confetti = "confetti", "Confetti", "A pinch of colorful confetti that tumbles down.";
        Embers = "embers", "Embers", "Warm embers that drift upward and die out.";
        Bubbles = "bubbles", "Bubbles", "Small bubbles that float up and fade.";
        Stars = "stars", "Stars", "A few twinkling stars that scatter outward.";
        Ripple = "ripple", "Ripple", "A ring that spreads out from the cursor.";
        Explosion = "explosion", "Explosion", "A miniature fireball throws sparks and an expanding shockwave.";
        Lasers = "lasers", "Lasers", "Glowing laser bolts shoot outward from the cursor.";
        Lightning = "lightning", "Lightning", "Short branching bolts of electricity crackle around the cursor.";
        Portal = "portal", "Portal", "A ring opens with orbiting sparks, then fades closed.";
        Comet = "comet", "Comet", "A comet streaks away from the cursor with a trail of dust.";
        Fireflies = "fireflies", "Fireflies", "A few slow, glowing fireflies wander off and blink out.";
        Orbit = "orbit", "Orbit", "Small moons circle the cursor once and fade.";
    }
}

animation_kind! {
    /// A jolt of the whole terminal on each keystroke.
    Shake, default Off, {
        Off = "off", "Off", "The terminal stays still.";
        Gentle = "gentle", "Gentle", "The terminal nudges a pixel or two with each keystroke.";
        Strong = "strong", "Strong", "The terminal shakes with each keystroke.";
    }
}

animation_kind! {
    /// How characters arriving from the device appear.
    NewText, default Fade, {
        Off = "off", "Off", "New text appears as it is.";
        Fade = "fade", "Fade", "New text fades in from the background.";
        Rise = "rise", "Rise", "New text rises into place as it fades in.";
        Drop = "drop", "Drop", "New text drops into place as it fades in.";
        Zoom = "zoom", "Zoom", "New text grows from small to full size.";
        Decode = "decode", "Decode", "New text flickers through random symbols before settling, like decrypting.";
        Heat = "heat", "Heat", "New text arrives in the cursor color and cools to its own color.";
        Hologram = "hologram", "Hologram", "New text materializes with a gentle holographic shimmer.";
        Matrix = "matrix", "Binary decode", "A shower of binary digits resolves into the actual output.";
        Focus = "focus", "Focus", "New text fades in at almost full size and gently settles into focus.";
        Flicker = "flicker", "Flicker", "New text stutters on like a fluorescent tube warming up.";
        Glitch = "glitch", "Glitch", "A few characters of new text scramble in the cursor color, then snap to what they are.";
    }
}

animation_kind! {
    /// Whether output is held back to be drawn a piece at a time. Big bursts
    /// always catch up quickly, so you're never left waiting.
    Reveal, default Instant, {
        Instant = "instant", "Instant", "Output is drawn the moment it arrives.";
        Typewriter = "typewriter", "Typewriter", "Output is typed out a character at a time.";
        Words = "words", "Word by word", "Output appears a word at a time.";
        Lines = "lines", "Line by line", "Output appears a line at a time.";
    }
}

animation_kind! {
    /// How the screen moves when new lines push it up, or when you scroll.
    Scrolling, default Smooth, {
        Off = "off", "Off", "The screen jumps a whole line at a time.";
        Smooth = "smooth", "Smooth", "The screen glides up and eases to a stop.";
        Float = "float", "Float", "The screen drifts more slowly, easing in and out.";
        Spring = "spring", "Spring", "The screen springs into place, overshooting a little.";
    }
}

animation_kind! {
    /// A mark on each line of fresh output, so it stands out as it arrives.
    NewLines, default Glow, {
        Off = "off", "Off", "New lines are not marked.";
        Glow = "glow", "Glow", "New lines get a faint glow in the cursor color that fades away.";
        Flash = "flash", "Flash", "New lines flash briefly.";
        Marker = "marker", "Marker", "A bar in the margin marks new lines, then fades.";
        Underline = "underline", "Underline", "A line sweeps under new text, then fades.";
        Shimmer = "shimmer", "Shimmer", "A band of light passes across new lines.";
        Laser = "laser", "Laser sweep", "A glowing laser head sweeps across each new line.";
        Radar = "radar", "Radar pulse", "An expanding radar ring marks fresh output.";
        Bookends = "bookends", "Bookends", "Short brackets mark the ends of fresh output and quickly fade without moving the text.";
        Outline = "outline", "Outline", "A thin outline briefly frames fresh output, then fades without covering the text.";
        Wipe = "wipe", "Wipe", "A soft band of the cursor color opens across new lines and is gone.";
        Beacon = "beacon", "Beacon", "A small light in the margin blinks twice beside new lines.";
    }
}

pub const ANIMATION_SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;

/// Terminal animations. Off unless turned on; each kind can then be turned
/// off on its own or given another style.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Animations {
    #[serde(deserialize_with = "lenient")]
    pub enabled: bool,
    /// Pace of every animation: 2.0 plays them twice as fast.
    #[serde(deserialize_with = "lenient")]
    pub speed: f32,
    // Typing.
    #[serde(deserialize_with = "lenient")]
    pub cursor_motion: CursorMotion,
    #[serde(deserialize_with = "lenient")]
    pub cursor_blink: CursorBlink,
    #[serde(deserialize_with = "lenient")]
    pub typed_text: TypedText,
    #[serde(deserialize_with = "lenient")]
    pub keystroke_burst: KeystrokeBurst,
    #[serde(deserialize_with = "lenient")]
    pub shake: Shake,
    // Output.
    #[serde(deserialize_with = "lenient")]
    pub new_text: NewText,
    #[serde(deserialize_with = "lenient")]
    pub reveal: Reveal,
    #[serde(deserialize_with = "lenient")]
    pub scrolling: Scrolling,
    #[serde(deserialize_with = "lenient")]
    pub new_lines: NewLines,
}

impl Default for Animations {
    fn default() -> Self {
        Animations {
            enabled: false,
            speed: 1.0,
            cursor_motion: CursorMotion::default(),
            cursor_blink: CursorBlink::default(),
            typed_text: TypedText::default(),
            keystroke_burst: KeystrokeBurst::default(),
            shake: Shake::default(),
            new_text: NewText::default(),
            reveal: Reveal::default(),
            scrolling: Scrolling::default(),
            new_lines: NewLines::default(),
        }
    }
}

impl Animations {
    /// A quiet preset: immediate input, a steady cursor, and opacity-only output.
    pub fn reduced_motion() -> Self {
        Self {
            enabled: true,
            speed: 1.0,
            cursor_motion: CursorMotion::Off,
            cursor_blink: CursorBlink::Steady,
            typed_text: TypedText::Off,
            keystroke_burst: KeystrokeBurst::Off,
            shake: Shake::Off,
            new_text: NewText::Fade,
            reveal: Reveal::Instant,
            scrolling: Scrolling::Off,
            new_lines: NewLines::Off,
        }
    }

    /// The speed, kept within the range Preferences offers. A hand-edited
    /// or unreadable value plays at normal speed.
    pub fn pace(&self) -> f32 {
        if self.speed.is_finite() && self.speed > 0.0 {
            self.speed.clamp(*ANIMATION_SPEED_RANGE.start(), *ANIMATION_SPEED_RANGE.end())
        } else {
            1.0
        }
    }
}

/// Keep only well-formed saved themes: a malformed one would otherwise
/// surface far from the cause, at paint time.
fn lenient_themes<'de, D>(deserializer: D) -> Result<BTreeMap<String, Scheme>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    let mut clean = BTreeMap::new();
    if let serde_json::Value::Object(themes) = value {
        for (name, scheme) in themes {
            let serde_json::Value::Object(scheme) = scheme else { continue };
            let colors: Scheme = scheme
                .into_iter()
                .filter(|(k, _)| {
                    THEME_KEYS.contains(&k.as_str())
                        || matches!(k.as_str(), "monochrome" | "crt" | "retro_ui" | "appearance")
                })
                .filter_map(|(k, v)| {
                    let value = v.as_str().map(str::to_string).or_else(|| {
                        matches!(k.as_str(), "monochrome" | "crt" | "retro_ui")
                            .then(|| v.as_bool().map(|b| b.to_string()))
                            .flatten()
                    })?;
                    Some((k, value))
                })
                .collect();
            if THEME_KEYS.iter().any(|key| colors.contains_key(*key)) {
                clean.insert(name, colors);
            }
        }
    }
    Ok(clean)
}

impl AppSettings {
    /// The unsaved, currently-being-edited custom scheme.
    pub fn custom_theme(&self) -> Theme {
        let base = Theme::default();
        Theme {
            fg: parse_hex(&self.custom_fg).unwrap_or(base.fg),
            bg: parse_hex(&self.custom_bg).unwrap_or(base.bg),
            cursor: parse_hex(&self.custom_cursor).unwrap_or(base.cursor),
            selection: parse_hex(&self.custom_selection).unwrap_or(base.selection),
            effects: self.custom_effects,
        }
    }

    pub fn set_custom_theme(&mut self, theme: Theme) {
        self.custom_fg = to_hex(theme.fg);
        self.custom_bg = to_hex(theme.bg);
        self.custom_cursor = to_hex(theme.cursor);
        self.custom_selection = to_hex(theme.selection);
        self.custom_effects = theme.effects;
    }

    /// Colors for any theme name: preset, saved, or "Custom".
    pub fn theme_named(&self, name: &str) -> Theme {
        if name == "Custom" {
            return self.custom_theme();
        }
        if let Some(scheme) = self.saved_themes.get(name) {
            return Theme::from_scheme(scheme);
        }
        preset(name).unwrap_or_default()
    }

    /// Colors of the active theme.
    pub fn colors(&self) -> Theme {
        self.theme_named(&self.theme)
    }

    /// Built-in presets and the user's own in alphabetical order, then Custom.
    pub fn theme_names(&self) -> Vec<String> {
        let mut names: Vec<String> = THEMES
            .iter()
            .map(|(n, _)| n.to_string())
            .chain(self.saved_themes.keys().filter(|n| !is_builtin(n) && *n != "Custom").cloned())
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.push("Custom".into());
        names
    }
}

pub struct SettingsStore {
    pub path: PathBuf,
}

impl SettingsStore {
    pub fn new(path: PathBuf) -> Self {
        SettingsStore { path }
    }

    pub fn default_path() -> PathBuf {
        config::config_dir().join("settings.json")
    }

    pub fn load(&self) -> AppSettings {
        let mut settings: AppSettings =
            fs::read_to_string(&self.path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        if settings.font_size == 0 {
            settings.font_size = 11;
        }
        if settings.theme.is_empty() {
            settings.theme = DEFAULT_THEME.into();
        }
        settings.animations.speed = settings.animations.pace();
        settings.highlighting_intensity =
            crate::terminal::highlight::normalize_intensity(settings.highlighting_intensity);
        settings.highlight_rules.truncate(crate::terminal::highlight::MAX_USER_RULES);
        // The installer writes only this small policy file, leaving all existing
        // themes, profiles and JSON preferences intact. Preferences keeps it in sync.
        let policy_path = self.path.with_file_name("network.ini");
        if policy_path.exists() {
            let text = fs::read_to_string(policy_path).unwrap_or_default();
            let read = |key: &str| {
                text.lines().find_map(|line| {
                    let (name, value) = line.trim().split_once('=')?;
                    (name.trim() == key).then(|| value.trim())
                })
            };
            settings.offline_mode = read("OfflineMode") != Some("0");
            settings.check_for_updates = !settings.offline_mode && read("CheckForUpdates") == Some("1");
        }
        if settings.offline_mode {
            settings.check_for_updates = false;
        }
        settings
    }

    pub fn save(&self, settings: &AppSettings) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(settings).map_err(std::io::Error::other)?;
        config::write_atomic(&self.path, &text)?;
        let policy_path = self.path.with_file_name("network.ini");
        if policy_path.exists() || settings.offline_mode {
            config::write_atomic(
                &policy_path,
                &format!(
                    "[Network]\nOfflineMode={}\nCheckForUpdates={}\n",
                    u8::from(settings.offline_mode),
                    u8::from(settings.check_for_updates && !settings.offline_mode)
                ),
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str) -> AppSettings {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, text).unwrap();
        SettingsStore::new(path).load()
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let settings = SettingsStore::new(dir.path().join("nope.json")).load();
        assert_eq!(settings, AppSettings::default());
        assert_eq!(settings.colors(), Theme::default());
    }

    #[test]
    fn installer_policy_disables_online_updates_and_preferences_can_change_it() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        store.save(&AppSettings::default()).unwrap();
        fs::write(dir.path().join("network.ini"), "[Network]\r\nOfflineMode=1\r\nCheckForUpdates=1\r\n").unwrap();
        let mut settings = store.load();
        assert!(settings.offline_mode);
        assert!(!settings.check_for_updates);
        settings.offline_mode = false;
        settings.check_for_updates = false;
        store.save(&settings).unwrap();
        assert_eq!(store.load(), settings);
        settings.check_for_updates = true;
        store.save(&settings).unwrap();
        assert_eq!(store.load(), settings);
        fs::write(dir.path().join("network.ini"), "damaged").unwrap();
        assert!(store.load().offline_mode);
        assert!(!store.load().check_for_updates);
    }

    #[test]
    fn all_super_appearances_round_trip_and_legacy_crt_still_loads() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        for name in
            ["E-Ink Super", "Blueprint Super", "Amber Super", "CRT Super", "Space Super", "Neon Super", "Sonar Super"]
        {
            let mut settings = AppSettings::default();
            let theme = settings.theme_named(name);
            assert!(theme.effects.is_super());
            settings.saved_themes.insert("My setup".into(), theme.to_scheme());
            settings.theme = "My setup".into();
            store.save(&settings).unwrap();
            assert_eq!(store.load().colors(), theme);
            settings.set_custom_theme(theme);
            settings.theme = "Custom".into();
            store.save(&settings).unwrap();
            assert_eq!(store.load().colors(), theme);
        }
        let legacy = load(r##"{"saved_themes":{"Old CRT":{"fg":"#33ff33","retro_ui":true}},"theme":"Old CRT"}"##);
        assert_eq!(legacy.colors().effects.appearance(), AppAppearance::Crt);
    }

    #[test]
    fn new_presets_and_appearances_load_and_older_files_are_untouched() {
        for (name, appearance) in [
            ("Space Super", AppAppearance::Space),
            ("Neon Super", AppAppearance::Neon),
            ("Sonar Super", AppAppearance::Sonar),
            ("Aurora", AppAppearance::Standard),
            ("Rose Dusk", AppAppearance::Standard),
            ("Graphite", AppAppearance::Standard),
            ("Ember", AppAppearance::Standard),
            ("Sandstone Light", AppAppearance::Standard),
            ("Harbor Light", AppAppearance::Standard),
        ] {
            assert!(is_builtin(name));
            assert_eq!(AppSettings::default().theme_named(name).effects.appearance(), appearance);
        }
        // Stored names, so files stay readable by name and not by position.
        let custom = load(r##"{"theme":"Custom","custom_fg":"#112233","custom_effects":{"appearance":"space"}}"##);
        assert_eq!(custom.colors().effects.appearance(), AppAppearance::Space);
        let saved = load(r##"{"theme":"Sky","saved_themes":{"Sky":{"fg":"#112233","appearance":"space"}}}"##);
        assert_eq!(saved.colors().effects.appearance(), AppAppearance::Space);
        // A saved theme from before these existed keeps its name and colors, even a clashing one.
        let older = load(r##"{"theme":"Ember","saved_themes":{"Ember":{"fg":"#112233","bg":"#445566"}}}"##);
        assert_eq!(older.colors().fg, parse_hex("#112233").unwrap());
        assert!(!older.colors().effects.is_super());
        // An appearance this version doesn't know is the standard one, and the rest still loads.
        let future = load(r##"{"theme":"F","saved_themes":{"F":{"fg":"#112233","appearance":"hologram"}}}"##);
        assert_eq!(future.colors().effects.appearance(), AppAppearance::Standard);
        // New animation choices are saved by name, and an unknown one falls back.
        let styles = load(
            r##"{"animations":{"keystroke_burst":"comet","new_text":"glitch","new_lines":"beacon","typed_text":"nope"}}"##,
        );
        assert_eq!(styles.animations.keystroke_burst, KeystrokeBurst::Comet);
        assert_eq!(styles.animations.new_text, NewText::Glitch);
        assert_eq!(styles.animations.new_lines, NewLines::Beacon);
        assert_eq!(styles.animations.typed_text, TypedText::default());
    }

    #[test]
    fn loads_python_settings_and_saved_themes() {
        let settings = load(
            r##"{
              "theme": "Mine",
              "custom_fg": "#111111", "custom_bg": "#222222",
              "custom_cursor": "#333333", "custom_selection": "#444444",
              "saved_themes": {
                "Mine": {"fg": "#010203", "bg": "#040506"},
                "Broken": "not a dict",
                "Empty": {"nonsense": "#ffffff"}
              },
              "font_family": "Consolas", "font_size": 13,
              "scrollback": 20000, "show_sidebar": false
            }"##,
        );
        assert_eq!(settings.saved_themes.keys().collect::<Vec<_>>(), ["Mine"]);
        let theme = settings.colors();
        assert_eq!(theme.fg, Color32::from_rgb(1, 2, 3));
        assert_eq!(theme.bg, Color32::from_rgb(4, 5, 6));
        // Missing keys fall back to the default theme's.
        assert_eq!(theme.cursor, Theme::default().cursor);
        assert_eq!(settings.font_family, "Consolas");
        assert!(!settings.show_sidebar);
        // Written before update checks existed: they're on.
        assert!(settings.check_for_updates);
        assert_eq!(settings.theme_names().last().unwrap(), "Custom");
        assert!(settings.theme_names().contains(&"Mine".to_string()));
        let names = settings.theme_names();
        let listed = &names[..names.len() - 1];
        assert!(listed.is_sorted_by_key(|n| n.to_lowercase()), "{listed:?}");
        assert_eq!(listed.first().unwrap(), "Amber Super");
    }

    #[test]
    fn renamed_theme_resolves() {
        let settings = load(r#"{"theme": "PyTerm Dark"}"#);
        assert_eq!(settings.colors(), Theme::default());
    }

    #[test]
    fn custom_theme_round_trips_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        let mut settings = AppSettings { theme: "Custom".into(), ..AppSettings::default() };
        let theme = Theme {
            fg: Color32::from_rgb(10, 20, 30),
            bg: Color32::from_rgb(40, 50, 60),
            cursor: Color32::from_rgb(70, 80, 90),
            selection: Color32::from_rgb(100, 110, 120),
            effects: ThemeEffects::default(),
        };
        settings.set_custom_theme(theme);
        store.save(&settings).unwrap();
        assert_eq!(store.load().colors(), theme);
    }

    #[test]
    fn paste_preferences_default_safely_and_round_trip() {
        for json in ["{}", r#"{"preview_multiline_paste":"bad","paste_delay_ms":-1}"#] {
            let settings = load(json);
            assert!(settings.preview_multiline_paste);
            assert_eq!(settings.paste_delay_ms, 100);
            assert!(!settings.remote_clipboard && !settings.remote_titles);
            assert!(settings.highlight_rules.is_empty());
            assert!(!settings.button_bar && !settings.restore_tabs);
            assert_eq!(settings.last_tabs, LastTabs::default());
        }
        let bad = load(r#"{"restore_tabs":true,"last_tabs":{"tabs":"oops"}}"#);
        assert!(bad.restore_tabs && bad.last_tabs.tabs.is_empty());
        assert_eq!(load(r#"{"paste_delay_ms":999999}"#).paste_delay_ms, crate::paste::MAX_DELAY_MS);
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        let settings = AppSettings { preview_multiline_paste: false, paste_delay_ms: 250, ..Default::default() };
        store.save(&settings).unwrap();
        assert_eq!(store.load(), settings);
    }

    #[test]
    fn terminal_effects_survive_custom_and_named_theme_saves() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        for name in ["Monochrome Green", "CRT", "CRT Super", "Amber Terminal"] {
            let mut settings = AppSettings::default();
            let mut edited = settings.theme_named(name);
            edited.fg = Color32::from_rgb(120, 240, 140);
            settings.set_custom_theme(edited);
            settings.theme = "Custom".into();
            store.save(&settings).unwrap();
            assert_eq!(store.load().colors(), edited);

            settings.saved_themes.insert("My theme".into(), edited.to_scheme());
            settings.theme = "My theme".into();
            store.save(&settings).unwrap();
            assert_eq!(store.load().colors(), edited);
            assert_ne!(store.load().theme_named(name).fg, edited.fg);
        }
    }

    #[test]
    fn old_and_malformed_themes_keep_effects_off() {
        let settings = load(
            r##"{
            "theme": "Old theme",
            "custom_effects": {"monochrome": "yes", "crt": null},
            "saved_themes": {
                "Old theme": {"fg": "#ffffff", "crt": "yes", "monochrome": 42},
                "Boolean effects": {"fg": "#33ff33", "crt": true, "monochrome": true},
                "No colors": {"crt": true}
            }
        }"##,
        );
        assert_eq!(settings.colors().effects, ThemeEffects::default());
        assert_eq!(settings.custom_theme().effects, ThemeEffects::default());
        assert_eq!(
            settings.theme_named("Boolean effects").effects,
            ThemeEffects { monochrome: true, crt: true, ..ThemeEffects::default() }
        );
        assert!(!settings.saved_themes.contains_key("No colors"));
        assert_eq!(Theme::default().to_scheme().len(), 4);
    }

    #[test]
    fn a_saved_theme_matching_a_new_preset_is_preserved_and_listed_once() {
        let settings = load(r##"{"theme": "CRT", "saved_themes": {"CRT": {"fg": "#abcdef"}}}"##);
        assert_eq!(settings.colors().fg, parse_hex("#abcdef").unwrap());
        assert_eq!(settings.colors().effects, ThemeEffects::default());
        assert_eq!(settings.theme_names().iter().filter(|n| *n == "CRT").count(), 1);
    }

    #[test]
    fn highlighting_intensity_defaults_normalizes_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        assert_eq!(load("{}").highlighting_intensity, 3);
        assert_eq!(load(r#"{"highlighting_intensity":"bad"}"#).highlighting_intensity, 3);
        assert_eq!(load(r#"{"highlighting_intensity":99}"#).highlighting_intensity, 5);
        let settings = AppSettings { highlighting_intensity: 1, ..Default::default() };
        store.save(&settings).unwrap();
        assert_eq!(store.load().highlighting_intensity, 1);
    }

    #[test]
    fn animations_are_off_until_turned_on() {
        let settings = load(r#"{"theme": "Monokai"}"#);
        assert!(!settings.animations.enabled);
        assert_eq!(settings.animations, Animations::default());
        assert_eq!(settings.animations.speed, 1.0);
    }

    #[test]
    fn network_farm_defaults_off_and_round_trips() {
        for json in ["{}", r#"{"network_farm": "yes"}"#, r#"{"network_farm": null}"#] {
            assert!(!load(json).network_farm);
            assert!(!load(json).invade, "Invade is hidden too");
        }
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        store.save(&AppSettings { network_farm: true, ..AppSettings::default() }).unwrap();
        assert!(store.load().network_farm);
    }

    #[test]
    fn sync_gist_id_defaults_to_discovery_and_round_trips() {
        assert_eq!(load("{}").sync_gist_id, None);
        let malformed = load(r#"{"sync_gist_id":42,"font_size":16}"#);
        assert_eq!(malformed.sync_gist_id, None);
        assert_eq!(malformed.font_size, 16);
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        let settings = AppSettings { sync_gist_id: Some("0123abcd".into()), ..AppSettings::default() };
        store.save(&settings).unwrap();
        assert_eq!(store.load().sync_gist_id, settings.sync_gist_id);
    }

    #[test]
    fn sync_discovery_time_defaults_and_round_trips() {
        assert_eq!(load("{}").sync_discovered_at, 0);
        assert_eq!(load(r#"{"sync_discovered_at":"bad"}"#).sync_discovered_at, 0);
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        let settings = AppSettings { sync_discovered_at: 1234, ..AppSettings::default() };
        store.save(&settings).unwrap();
        assert_eq!(store.load().sync_discovered_at, settings.sync_discovered_at);
    }

    #[test]
    fn automatic_paging_defaults_off_and_round_trips() {
        for json in ["{}", r#"{"auto_paging": "yes"}"#, r#"{"auto_paging": null}"#] {
            assert!(!load(json).auto_paging);
        }
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        let mut settings = AppSettings { auto_paging: true, ..AppSettings::default() };
        store.save(&settings).unwrap();
        assert!(store.load().auto_paging);
        settings.auto_paging = false;
        store.save(&settings).unwrap();
        assert!(!store.load().auto_paging);
    }

    #[test]
    fn right_click_paste_preserves_the_default_for_old_or_malformed_settings_and_round_trips() {
        for json in
            ["{}", r#"{"right_click_paste":null}"#, r#"{"right_click_paste":"menu"}"#, r#"{"right_click_paste":0}"#]
        {
            assert!(load(json).right_click_paste);
        }
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        for enabled in [false, true] {
            store.save(&AppSettings { right_click_paste: enabled, ..Default::default() }).unwrap();
            assert_eq!(store.load().right_click_paste, enabled);
        }
    }

    #[test]
    fn animation_choices_round_trip_and_bad_ones_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        let settings = AppSettings {
            animations: Animations {
                enabled: true,
                speed: 1.5,
                cursor_motion: CursorMotion::Smear,
                reveal: Reveal::Typewriter,
                new_lines: NewLines::Off,
                ..Animations::default()
            },
            ..AppSettings::default()
        };
        store.save(&settings).unwrap();
        let text = fs::read_to_string(&store.path).unwrap();
        assert!(text.contains(r#""cursor_motion": "smear""#), "{text}");
        assert_eq!(store.load(), settings);

        let settings = load(
            r#"{"animations": {"enabled": true, "speed": "fast", "cursor_motion": "warp",
                "keystroke_burst": "confetti", "scrolling": 7}}"#,
        );
        let animations = settings.animations;
        assert!(animations.enabled);
        assert_eq!(animations.speed, 1.0);
        assert_eq!(animations.cursor_motion, CursorMotion::default());
        assert_eq!(animations.keystroke_burst, KeystrokeBurst::Confetti);
        assert_eq!(animations.scrolling, Scrolling::default());

        let animations = load(r#"{"animations": "yes please"}"#).animations;
        assert_eq!(animations, Animations::default());
    }

    #[test]
    fn animation_speed_stays_in_range() {
        for (stored, expected) in [(0.0, 1.0), (-3.0, 1.0), (0.1, 0.5), (9.0, 2.0), (1.25, 1.25)] {
            let animations = Animations { speed: stored, ..Animations::default() };
            assert_eq!(animations.pace(), expected, "stored {stored}");
        }
        assert_eq!(Animations { speed: f32::NAN, ..Animations::default() }.pace(), 1.0);
        assert_eq!(load(r#"{"animations": {"speed": 40}}"#).animations.speed, 2.0);
    }

    #[test]
    fn every_animation_kind_lists_its_default() {
        assert!(CursorMotion::ALL.contains(&CursorMotion::default()));
        assert!(CursorBlink::ALL.contains(&CursorBlink::default()));
        assert!(TypedText::ALL.contains(&TypedText::default()));
        assert!(KeystrokeBurst::ALL.contains(&KeystrokeBurst::default()));
        assert!(Shake::ALL.contains(&Shake::default()));
        assert!(NewText::ALL.contains(&NewText::default()));
        assert!(Reveal::ALL.contains(&Reveal::default()));
        assert!(Scrolling::ALL.contains(&Scrolling::default()));
        assert!(NewLines::ALL.contains(&NewLines::default()));
        assert_eq!(Reveal::default(), Reveal::Instant);
        assert_eq!(Shake::default(), Shake::Off);
    }

    #[test]
    fn every_preset_has_readable_base_text_selection_and_cursor() {
        fn luminance(color: Color32) -> f64 {
            let linear = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
        }
        let contrast = |a, b| {
            let (a, b) = (luminance(a), luminance(b));
            (a.max(b) + 0.05) / (a.min(b) + 0.05)
        };
        for (name, _) in THEMES {
            let theme = preset(name).unwrap();
            for (label, bg) in [("text", theme.bg), ("selected text", theme.selection)] {
                let ratio = contrast(theme.fg, bg);
                assert!(ratio >= 4.5, "{name} {label}: {ratio:.2}:1");
            }
            assert!(contrast(theme.cursor, theme.bg) >= 3.0, "{name} cursor");
        }
    }

    #[test]
    fn new_presets_and_motion_choices_survive_saving_and_named_theme_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        for name in ["Frost Light", "Copper Night", "Forest Night"] {
            for new_lines in [NewLines::Bookends, NewLines::Outline] {
                let settings = AppSettings {
                    theme: name.into(),
                    animations: Animations { new_text: NewText::Focus, new_lines, ..Animations::reduced_motion() },
                    ..Default::default()
                };
                store.save(&settings).unwrap();
                assert_eq!(store.load(), settings);
                assert_eq!(store.load().colors(), preset(name).unwrap());
            }
            let mut settings = store.load();
            settings.saved_themes.insert(name.into(), Theme::default().to_scheme());
            store.save(&settings).unwrap();
            let loaded = store.load();
            assert_eq!(loaded.colors(), Theme::default(), "a new preset overwrote a saved theme");
            assert_eq!(loaded.theme_names().iter().filter(|n| *n == name).count(), 1);
        }
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex("#ff8000"), Some(Color32::from_rgb(255, 128, 0)));
        assert_eq!(parse_hex("ff8000"), Some(Color32::from_rgb(255, 128, 0)));
        assert_eq!(parse_hex("#fff"), None);
        assert_eq!(parse_hex("#gggggg"), None);
        assert_eq!(to_hex(Color32::from_rgb(1, 171, 255)), "#01abff");
    }
}
