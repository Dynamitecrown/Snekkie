//! Sync through one secret gist in the user's own GitHub account. The gist
//! holds a single encrypted file (see [`crypto`]); this module decides what
//! goes in it and how two copies are merged.
//!
//! Never synced: passwords and passphrases (Snekkie stores none), private
//! key files (only their paths are part of a session), password logging
//! (always off on arrival) and anything mid-run.

pub mod crypto;
pub mod github;
pub mod secrets;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::farm::Farm;
use crate::invade::progress::Best;
use crate::profiles::Profile;
use crate::snippets::Snippet;

pub const PAYLOAD_VERSION: u32 = 1;
/// How long a deletion is remembered, so a computer that was away that long
/// may bring a deleted item back.
const TOMBSTONE_SECS: i64 = 180 * 24 * 60 * 60;
const MAX_TOMBSTONES: usize = 1000;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// An item deleted at `at`, by its sync id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tombstone {
    pub id: String,
    pub at: i64,
}

/// Forget old deletions, newest kept.
pub fn prune(deleted: &mut Vec<Tombstone>, now: i64) {
    deleted.retain(|t| now - t.at < TOMBSTONE_SECS);
    deleted.sort_by_key(|t| std::cmp::Reverse(t.at));
    deleted.truncate(MAX_TOMBSTONES);
}

/// The hidden game's lasting results: never a run in progress.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InvadeData {
    pub unlocked: BTreeSet<String>,
    pub best: BTreeMap<String, Best>,
    pub devices_compromised: u64,
}

/// Everything that syncs, before encryption.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Payload {
    pub version: u32,
    pub sessions: Vec<Profile>,
    pub sessions_deleted: Vec<Tombstone>,
    pub snippets: Vec<Snippet>,
    pub snippets_deleted: Vec<Tombstone>,
    pub farm: Option<Farm>,
    pub invade: Option<InvadeData>,
    /// Kept as they are, so a newer Snekkie's data survives this one.
    #[serde(flatten)]
    pub other: BTreeMap<String, serde_json::Value>,
}

impl Payload {
    /// What leaves this computer: password logging is never switched on elsewhere.
    pub fn for_upload(&self) -> Payload {
        let mut out = self.clone();
        out.version = PAYLOAD_VERSION;
        for profile in &mut out.sessions {
            profile.log_passwords = false;
        }
        out
    }
}

/// Merge items by id: the newer change wins, and a deletion wins over any
/// change made before it.
fn merge_items<T: Clone>(
    local: &[T],
    local_deleted: &[Tombstone],
    remote: &[T],
    remote_deleted: &[Tombstone],
    key: impl Fn(&T) -> (&str, i64),
) -> (Vec<T>, Vec<Tombstone>) {
    let mut deleted: HashMap<&str, i64> = HashMap::new();
    for t in local_deleted.iter().chain(remote_deleted) {
        let at = deleted.entry(&t.id).or_insert(t.at);
        *at = (*at).max(t.at);
    }
    let mut order: Vec<&str> = Vec::new();
    let mut chosen: HashMap<&str, &T> = HashMap::new();
    for item in local.iter().chain(remote) {
        let (id, changed) = key(item);
        match chosen.get(id) {
            None => {
                order.push(id);
                chosen.insert(id, item);
            }
            Some(current) if changed > key(current).1 => {
                chosen.insert(id, item);
            }
            Some(_) => {}
        }
    }
    let mut items = Vec::new();
    for id in order {
        let item = chosen[id];
        match deleted.get(id) {
            Some(&at) if at >= key(item).1 => {}
            // Changed after it was deleted elsewhere: the change wins.
            Some(_) => {
                deleted.remove(id);
                items.push(item.clone());
            }
            None => items.push(item.clone()),
        }
    }
    let mut tombstones: Vec<Tombstone> = deleted.into_iter().map(|(id, at)| Tombstone { id: id.into(), at }).collect();
    tombstones.sort_by(|a, b| a.id.cmp(&b.id));
    (items, tombstones)
}

/// The farm with more progress wins whole, then the one saved later: two
/// farms played apart can't be combined plot by plot.
fn merge_farm(local: Option<&Farm>, remote: Option<&Farm>) -> Option<Farm> {
    match (local, remote) {
        (Some(a), Some(b)) => Some(if (b.xp, b.saved_at) > (a.xp, a.saved_at) { b } else { a }.clone()),
        (a, b) => a.or(b).cloned(),
    }
}

fn merge_invade(local: Option<&InvadeData>, remote: Option<&InvadeData>) -> Option<InvadeData> {
    let (a, b) = match (local, remote) {
        (Some(a), Some(b)) => (a, b),
        (a, b) => return a.or(b).cloned(),
    };
    let mut out = a.clone();
    out.unlocked.extend(b.unlocked.iter().cloned());
    out.devices_compromised = a.devices_compromised.max(b.devices_compromised);
    for (rig, theirs) in &b.best {
        let mine = out.best.entry(rig.clone()).or_default();
        if (theirs.wave, theirs.score) > (mine.wave, mine.score) {
            *mine = theirs.clone();
        }
    }
    Some(out)
}

/// Combine this computer's data with the gist's.
pub fn merge(local: &Payload, remote: &Payload) -> Payload {
    let (mut sessions, sessions_deleted) =
        merge_items(&local.sessions, &local.sessions_deleted, &remote.sessions, &remote.sessions_deleted, |p| {
            (p.sync_id.as_str(), p.changed)
        });
    // Password logging stays as this computer had it: off for anything new.
    let mut names = HashSet::new();
    for profile in &mut sessions {
        profile.log_passwords = local.sessions.iter().any(|mine| mine.sync_id == profile.sync_id && mine.log_passwords);
        // Sessions are found by name, so two made apart with one name both stay.
        let original = profile.name.clone();
        let mut n = 2;
        while !names.insert(profile.name.to_lowercase()) {
            profile.name = format!("{original} ({n})");
            n += 1;
        }
    }
    let (snippets, snippets_deleted) =
        merge_items(&local.snippets, &local.snippets_deleted, &remote.snippets, &remote.snippets_deleted, |s| {
            (s.sync_id.as_str(), s.changed)
        });
    let mut other = remote.other.clone();
    other.extend(local.other.clone());
    Payload {
        version: PAYLOAD_VERSION,
        sessions,
        sessions_deleted,
        snippets,
        snippets_deleted,
        farm: merge_farm(local.farm.as_ref(), remote.farm.as_ref()),
        invade: merge_invade(local.invade.as_ref(), remote.invade.as_ref()),
        other,
    }
}

/// Read a decrypted payload, refusing one from a newer format.
pub fn parse_payload(bytes: &[u8]) -> Result<Payload, String> {
    let payload: Payload =
        serde_json::from_slice(bytes).map_err(|e| format!("the sync data could not be read ({e})"))?;
    if payload.version > PAYLOAD_VERSION {
        return Err("the sync data was written by a newer Snekkie; update this one first".into());
    }
    Ok(payload)
}

/// What one sync needs, gathered on the UI thread.
pub struct Job {
    pub tokens: github::Tokens,
    pub passphrase: String,
    pub local: Payload,
}

pub struct Outcome {
    /// What both sides now hold.
    pub merged: Payload,
    /// Set when the sign-in was renewed and must be stored again.
    pub tokens: Option<github::Tokens>,
}

/// Download, merge and upload. Runs off the UI thread.
pub fn run(job: Job) -> Result<Outcome, String> {
    let Job { mut tokens, passphrase, local } = job;
    let mut renewed = None;
    if tokens.needs_refresh(now()) {
        tokens = github::refresh(&tokens)?;
        renewed = Some(tokens.clone());
    }
    let found = github::find_gist(&tokens.access)?;
    let (merged, key, gist) = match found {
        Some((id, text)) => {
            let envelope = crypto::parse(&text)?;
            let key = crypto::key_for(&envelope, &passphrase, None)?;
            let remote = parse_payload(&key.open(&envelope)?)?;
            let merged = merge(&local, &remote);
            if merged.for_upload() == remote.for_upload() {
                return Ok(Outcome { merged, tokens: renewed });
            }
            (merged, key, Some(id))
        }
        None => (merge(&local, &Payload::default()), crypto::Key::new(&passphrase, crypto::ITERATIONS)?, None),
    };
    let plain = serde_json::to_vec(&merged.for_upload()).map_err(|e| e.to_string())?;
    let text = serde_json::to_string(&key.seal(&plain)?).map_err(|e| e.to_string())?;
    match gist {
        Some(id) => github::update_gist(&tokens.access, &id, &text)?,
        None => github::create_gist(&tokens.access, &text)?,
    }
    Ok(Outcome { merged, tokens: renewed })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(name: &str, id: &str, changed: i64) -> Profile {
        Profile { name: name.into(), sync_id: id.into(), changed, ..Profile::default() }
    }

    fn snippet(name: &str, id: &str, changed: i64) -> Snippet {
        Snippet { name: name.into(), template: "show ver".into(), sync_id: id.into(), changed, ..Snippet::default() }
    }

    #[test]
    fn newer_changes_win_and_new_items_arrive_from_both_sides() {
        let local = Payload {
            sessions: vec![session("core", "a", 10), session("lab", "b", 30)],
            snippets: vec![snippet("ver", "s1", 5)],
            ..Payload::default()
        };
        let remote = Payload {
            sessions: vec![
                Profile { host: "10.0.0.9".into(), ..session("core", "a", 20) },
                session("lab", "b", 25),
                session("edge", "c", 1),
            ],
            snippets: vec![snippet("int", "s2", 7)],
            ..Payload::default()
        };
        let merged = merge(&local, &remote);
        let names: Vec<_> = merged.sessions.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["core", "lab", "edge"]);
        assert_eq!(merged.sessions[0].host, "10.0.0.9", "the newer edit wins");
        assert_eq!(merged.sessions[1].changed, 30);
        assert_eq!(merged.snippets.len(), 2);
        assert_eq!(merge(&remote, &local).sessions.len(), 3, "merge works from either side");
    }

    #[test]
    fn deletions_spread_unless_the_item_changed_afterwards() {
        let local = Payload { sessions: vec![session("old", "a", 10), session("kept", "b", 50)], ..Payload::default() };
        let remote = Payload {
            sessions_deleted: vec![Tombstone { id: "a".into(), at: 20 }, Tombstone { id: "b".into(), at: 40 }],
            ..Payload::default()
        };
        let merged = merge(&local, &remote);
        assert_eq!(merged.sessions.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["kept"]);
        assert_eq!(merged.sessions_deleted, [Tombstone { id: "a".into(), at: 20 }]);
        let mut old = vec![Tombstone { id: "x".into(), at: 0 }, Tombstone { id: "y".into(), at: now() }];
        prune(&mut old, now());
        assert_eq!(old.len(), 1, "old deletions are forgotten");
    }

    #[test]
    fn same_names_stay_apart_and_password_logging_never_arrives_on() {
        let local = Payload {
            sessions: vec![Profile { log_passwords: true, ..session("core", "a", 1) }],
            ..Payload::default()
        };
        let remote = Payload {
            sessions: vec![Profile { log_passwords: true, ..session("Core", "z", 1) }],
            ..Payload::default()
        };
        let merged = merge(&local, &remote);
        assert_eq!(merged.sessions[1].name, "Core (2)");
        assert!(merged.sessions[0].log_passwords, "kept where it was already on");
        assert!(!merged.sessions[1].log_passwords);
        assert!(merged.for_upload().sessions.iter().all(|p| !p.log_passwords), "never uploaded on");
    }

    #[test]
    fn game_progress_keeps_the_best_of_both() {
        let farm = |xp, saved_at| Farm { xp, saved_at, ..Farm::default() };
        let local = Payload {
            farm: Some(farm(100, 5)),
            invade: Some(InvadeData {
                unlocked: ["a".to_string()].into(),
                best: [("probe".to_string(), Best { wave: 3, score: 900 })].into(),
                devices_compromised: 12,
            }),
            ..Payload::default()
        };
        let remote = Payload {
            farm: Some(farm(250, 1)),
            invade: Some(InvadeData {
                unlocked: ["b".to_string()].into(),
                best: [("probe".to_string(), Best { wave: 5, score: 100 }), ("tonk".to_string(), Best::default())]
                    .into(),
                devices_compromised: 4,
            }),
            ..Payload::default()
        };
        let merged = merge(&local, &remote);
        assert_eq!(merged.farm.as_ref().unwrap().xp, 250, "more progress wins");
        let invade = merged.invade.unwrap();
        assert_eq!(invade.unlocked.len(), 2);
        assert_eq!(invade.best["probe"].wave, 5);
        assert_eq!(invade.best.len(), 2);
        assert_eq!(invade.devices_compromised, 12);
        assert_eq!(merge(&Payload::default(), &local).farm.unwrap().xp, 100, "a first sync keeps what arrives");
    }

    #[test]
    fn stores_keep_ids_stamp_edits_and_remember_deletions() {
        use crate::profiles::ProfileStore;
        use crate::snippets::SnippetStore;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        std::fs::write(&path, r#"{"version":1,"sessions":[{"name":"core"},{"name":"edge"}]}"#).unwrap();
        let mut store = ProfileStore::open(path.clone());
        let ids: Vec<_> = store.profiles.iter().map(|p| p.sync_id.clone()).collect();
        assert!(ids.iter().all(|id| id.len() == 32) && ids[0] != ids[1], "older sessions get ids on load");
        assert_eq!(ProfileStore::open(path.clone()).profiles[0].sync_id, ids[0], "and keep them");
        let stamped = store.profiles[0].changed;
        store.profiles[0].changed = 1;
        store.save().unwrap();
        assert_eq!(store.profiles[0].changed, 1, "an unchanged session keeps its time");
        let edited = Profile { name: "core".into(), host: "10.0.0.1".into(), ..Profile::default() };
        store.put(edited).unwrap();
        assert!(store.profiles[0].changed >= stamped, "an edit is stamped");
        assert_eq!(store.profiles[0].sync_id, ids[0], "an edit from a fresh form keeps the id");
        store.remove("edge").unwrap();
        let reopened = ProfileStore::open(path);
        assert_eq!(reopened.deleted.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [ids[1].as_str()]);

        let mut snippets = SnippetStore::open(dir.path().join("snippets.json"));
        let id =
            snippets.put(Snippet { name: "ver".into(), template: "show ver".into(), ..Snippet::default() }).unwrap();
        let sync_id = snippets.get(id).unwrap().sync_id.clone();
        assert_eq!(sync_id.len(), 32);
        snippets.delete(id).unwrap();
        assert_eq!(snippets.deleted[0].id, sync_id);
        let synced = snippet("int", "s9", 5);
        snippets.apply_sync(vec![synced.clone(), Snippet { sync_id: "s8".into(), ..synced }], Vec::new()).unwrap();
        let names: Vec<_> = snippets.snippets.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["int", "int (2)"], "a clashing synced name gets a number");
        assert!(snippets.snippets.iter().all(|s| s.changed == 5), "synced times are kept");
        assert!(
            crate::snippets::export_snippets(&snippets.snippets).unwrap().find("s9").is_none(),
            "exports carry no ids"
        );
    }

    #[test]
    fn newer_formats_are_refused_and_unknown_data_kept() {
        assert!(parse_payload(br#"{"version": 99}"#).unwrap_err().contains("newer"));
        let payload = parse_payload(br#"{"version": 1, "themes": [1]}"#).unwrap();
        let merged = merge(&Payload::default(), &payload);
        assert!(merged.other.contains_key("themes"));
    }
}
