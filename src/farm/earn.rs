//! How Snekkie use turns into Bits.
//!
//! The app reports events, never content: a connection that stayed up, a
//! minute with the user's own keyboard or mouse input in a focused window, a
//! finished file transfer, a snippet sent, a tunnel listening. Idle or
//! unfocused time, pastes, agent (MCP) input, connections under ten seconds
//! and reconnect loops earn nothing.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

/// The most Bits one local day can earn.
pub const DAILY_CAP: u64 = 600;
/// A connection must stay up this long to count.
pub const MIN_CONNECTION_SECS: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Connection,
    ActiveMinute,
    Transfer,
    Snippet,
    Tunnel,
}

impl Source {
    pub fn id(self) -> &'static str {
        match self {
            Source::Connection => "connection",
            Source::ActiveMinute => "active",
            Source::Transfer => "transfer",
            Source::Snippet => "snippet",
            Source::Tunnel => "tunnel",
        }
    }

    pub fn bits(self) -> u64 {
        match self {
            Source::Connection => 10,
            Source::ActiveMinute => 2,
            Source::Transfer => 15,
            Source::Snippet => 5,
            Source::Tunnel => 10,
        }
    }

    /// Seconds before the same source and key earns again. Ten minutes per
    /// host stops reconnect loops; a minute stops snippet or transfer spam.
    pub fn interval(self) -> i64 {
        match self {
            Source::Connection | Source::Tunnel => 600,
            Source::ActiveMinute | Source::Transfer | Source::Snippet => 60,
        }
    }
}

/// Today's earnings and when each source last paid; saved with the farm so
/// restarting Snekkie neither resets the cap nor the cooldowns.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    /// Local date, YYYY-MM-DD.
    #[serde(default)]
    pub day: String,
    #[serde(default)]
    pub today: u64,
    /// "source:key" → unix seconds of the last award.
    #[serde(default)]
    pub last: BTreeMap<String, i64>,
}

impl Ledger {
    /// Bits for one event, or 0 when cooling down or capped.
    pub fn award(&mut self, source: Source, key: &str, now: i64, today: &str) -> u64 {
        if self.day != today {
            self.day = today.into();
            self.today = 0;
            self.last.retain(|_, at| now - *at < 86_400);
        }
        let slot = format!("{}:{key}", source.id());
        // Also holds when the clock went backwards.
        if self.last.get(&slot).is_some_and(|at| now - at < source.interval()) {
            return 0;
        }
        let bits = source.bits().min(DAILY_CAP.saturating_sub(self.today));
        if bits > 0 {
            self.today += bits;
            self.last.insert(slot, now);
        }
        bits
    }

    pub fn remaining(&self, today: &str) -> u64 {
        if self.day == today { DAILY_CAP.saturating_sub(self.today) } else { DAILY_CAP }
    }
}

#[derive(Debug, Clone, Copy)]
struct Track {
    generation: u64,
    since: f64,
    awarded: bool,
}

/// Pays once per connection that stays up [`MIN_CONNECTION_SECS`]. A new
/// connection generation starts the wait again.
#[derive(Debug, Default)]
pub struct ConnectionWatch {
    tracks: HashMap<u64, Track>,
}

impl ConnectionWatch {
    /// `up` is the condition being watched (connected, or tunnels listening).
    /// Returns true once, when it has held long enough.
    pub fn observe(&mut self, id: u64, generation: u64, up: bool, now: f64) -> bool {
        if !up {
            self.tracks.remove(&id);
            return false;
        }
        let track = self.tracks.entry(id).or_insert(Track { generation, since: now, awarded: false });
        if track.generation != generation {
            *track = Track { generation, since: now, awarded: false };
        }
        if !track.awarded && now - track.since >= MIN_CONNECTION_SECS {
            track.awarded = true;
            return true;
        }
        false
    }

    /// Drop tabs that closed.
    pub fn retain(&mut self, open: &[u64]) {
        self.tracks.retain(|id, _| open.contains(id));
    }

    /// Seconds until the next pending connection qualifies, for a repaint.
    pub fn next_due(&self, now: f64) -> Option<f64> {
        self.tracks
            .values()
            .filter(|t| !t.awarded)
            .map(|t| (t.since + MIN_CONNECTION_SECS - now).max(0.0))
            .min_by(f64::total_cmp)
    }
}

/// Credits one active minute per wall-clock minute in which the focused
/// window got the user's own key or mouse input with a connection open.
#[derive(Debug, Default)]
pub struct ActivityClock {
    last_minute: Option<i64>,
}

impl ActivityClock {
    pub fn observe(&mut self, now: i64, focused: bool, user_input: bool, connected: bool) -> bool {
        if !(focused && user_input && connected) {
            return false;
        }
        let minute = now.div_euclid(60);
        if self.last_minute == Some(minute) {
            return false;
        }
        self.last_minute = Some(minute);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_cap_holds_and_resets_next_day() {
        let mut ledger = Ledger::default();
        let mut total = 0;
        // Distinct keys dodge cooldowns: only the cap can stop this.
        for i in 0..200 {
            total += ledger.award(Source::Transfer, &i.to_string(), 1000, "2026-12-11");
        }
        assert_eq!(total, DAILY_CAP);
        assert_eq!(ledger.remaining("2026-12-11"), 0);
        assert_eq!(ledger.award(Source::ActiveMinute, "x", 5000, "2026-12-11"), 0);
        // The last award is trimmed to fit exactly.
        let mut partial = Ledger { day: "d".into(), today: DAILY_CAP - 3, ..Ledger::default() };
        assert_eq!(partial.award(Source::Snippet, "s", 0, "d"), 3);
        assert_eq!(ledger.award(Source::Transfer, "new", 90_000, "2026-12-12"), 15);
        assert_eq!(ledger.remaining("2026-12-12"), DAILY_CAP - 15);
        assert_eq!(ledger.remaining("2026-12-13"), DAILY_CAP);
    }

    #[test]
    fn cooldowns_stop_spam_and_reconnect_loops() {
        let mut ledger = Ledger::default();
        let day = "2026-12-11";
        assert_eq!(ledger.award(Source::Snippet, "", 0, day), 5);
        assert_eq!(ledger.award(Source::Snippet, "", 59, day), 0);
        assert_eq!(ledger.award(Source::Snippet, "", 60, day), 5);
        assert_eq!(ledger.award(Source::Connection, "router", 0, day), 10);
        assert_eq!(ledger.award(Source::Connection, "router", 599, day), 0, "reconnect loop");
        assert_eq!(ledger.award(Source::Connection, "switch", 1, day), 10, "another host counts");
        assert_eq!(ledger.award(Source::Connection, "router", 600, day), 10);
        assert_eq!(ledger.award(Source::Connection, "router", 100, day), 0, "clock went backwards");
        assert_eq!(ledger.award(Source::Tunnel, "router", 100, day), 10, "sources cool down separately");
    }

    #[test]
    fn short_connections_earn_nothing() {
        let mut watch = ConnectionWatch::default();
        assert!(!watch.observe(1, 1, true, 0.0));
        assert!(!watch.observe(1, 1, true, 9.9));
        assert_eq!(watch.next_due(9.9).map(|d| (d * 10.0).round()), Some(1.0));
        // Dropped at 9.9 s and back: the wait starts over.
        assert!(!watch.observe(1, 1, false, 9.95));
        assert!(!watch.observe(1, 2, true, 10.0));
        assert!(!watch.observe(1, 2, true, 19.0));
        assert!(watch.observe(1, 2, true, 20.0));
        assert!(!watch.observe(1, 2, true, 500.0), "once per connection");
        assert_eq!(watch.next_due(500.0), None);
        // A reconnect without a visible drop still counts as a new connection.
        assert!(!watch.observe(1, 3, true, 501.0));
        assert!(watch.observe(1, 3, true, 511.0));
        watch.observe(2, 1, true, 0.0);
        watch.retain(&[1]);
        assert_eq!(watch.next_due(0.0), None, "closed tabs are forgotten");
    }

    #[test]
    fn only_focused_minutes_with_input_and_a_connection_count() {
        let mut clock = ActivityClock::default();
        assert!(!clock.observe(0, false, true, true), "unfocused");
        assert!(!clock.observe(0, true, false, true), "idle");
        assert!(!clock.observe(0, true, true, false), "nothing connected");
        assert!(clock.observe(5, true, true, true));
        assert!(!clock.observe(59, true, true, true), "same minute");
        assert!(clock.observe(60, true, true, true));
        // Ninety idle minutes later, still one per minute of real input.
        assert!(!clock.observe(5460, true, false, true));
        assert!(clock.observe(5461, true, true, true));
    }
}
