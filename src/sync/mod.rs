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

#[cfg(test)]
mod fake_github;

use std::borrow::Cow;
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

pub(crate) fn edit_time(now: i64, previous: i64) -> Result<i64, &'static str> {
    Ok(now.max(previous.checked_add(1).ok_or("The sync timestamp cannot advance.")?))
}

/// An item deleted at `at`, by its sync id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tombstone {
    pub id: String,
    pub at: i64,
}

/// Forget old deletions, newest kept.
pub fn prune(deleted: &mut Vec<Tombstone>, now: i64) {
    deleted.retain(|t| now.saturating_sub(t.at) < TOMBSTONE_SECS);
    deleted.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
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
    fn check_ids(&self) -> Result<(), String> {
        fn unique<'a>(mut ids: impl Iterator<Item = &'a str>) -> bool {
            let mut seen = HashSet::new();
            ids.all(|id| !id.is_empty() && seen.insert(id))
        }
        if !unique(self.sessions.iter().map(|p| p.sync_id.as_str()))
            || !unique(self.snippets.iter().map(|s| s.sync_id.as_str()))
        {
            return Err("A session or snippet has a missing or duplicate sync ID.".into());
        }
        Ok(())
    }

    /// What leaves this computer: password logging is never switched on elsewhere.
    pub fn for_upload(&self) -> Payload {
        let mut out = self.clone();
        out.version = PAYLOAD_VERSION;
        for profile in &mut out.sessions {
            profile.log_passwords = false;
        }
        for snippet in &mut out.snippets {
            snippet.id = 0;
        }
        out
    }

    fn same_upload(&self, other: &Self) -> bool {
        let (mut local, mut remote) = (self.for_upload(), other.for_upload());
        // Computers can learn the same records in different orders.
        for payload in [&mut local, &mut remote] {
            payload.sessions.sort_unstable_by(|a, b| a.sync_id.cmp(&b.sync_id));
            payload.snippets.sort_unstable_by(|a, b| a.sync_id.cmp(&b.sync_id));
        }
        local == remote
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
    keep_unknown: impl Fn(&mut T, &T),
) -> (Vec<T>, Vec<Tombstone>) {
    let mut deleted: HashMap<&str, i64> = HashMap::new();
    for t in local_deleted.iter().chain(remote_deleted) {
        let at = deleted.entry(&t.id).or_insert(t.at);
        *at = (*at).max(t.at);
    }
    let mut order: Vec<&str> = Vec::new();
    let mut chosen: HashMap<&str, T> = HashMap::new();
    for item in local.iter().chain(remote) {
        let (id, changed) = key(item);
        match chosen.get_mut(id) {
            None => {
                order.push(id);
                chosen.insert(id, item.clone());
            }
            // A tie goes to the gist's copy, so computers settle on one version.
            Some(current) if changed >= key(current).1 => {
                *current = item.clone();
            }
            // A local edit may predate this client's first sight of a newer field.
            Some(current) => keep_unknown(current, item),
        }
    }
    let mut items = Vec::new();
    for id in order {
        let item = chosen.remove(id).expect("ordered ids are unique");
        match deleted.get(id) {
            Some(&at) if at >= key(&item).1 => {}
            // Changed after it was deleted elsewhere: the change wins.
            Some(_) => {
                deleted.remove(id);
                items.push(item);
            }
            None => items.push(item),
        }
    }
    let mut tombstones: Vec<Tombstone> = deleted.into_iter().map(|(id, at)| Tombstone { id: id.into(), at }).collect();
    prune(&mut tombstones, now());
    (items, tombstones)
}

fn keep_unknown(local: &mut BTreeMap<String, serde_json::Value>, gist: &BTreeMap<String, serde_json::Value>) {
    for (key, value) in gist {
        local.entry(key.clone()).or_insert_with(|| value.clone());
    }
}

/// The farm with more progress wins whole, then the one saved later: two
/// farms played apart can't be combined plot by plot.
fn merge_farm(local: Option<&Farm>, remote: Option<&Farm>) -> Option<Farm> {
    match (local, remote) {
        (Some(a), Some(b)) => Some(if (b.xp, b.saved_at) >= (a.xp, a.saved_at) { b } else { a }.clone()),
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
        mine.wave = mine.wave.max(theirs.wave);
        mine.score = mine.score.max(theirs.score);
    }
    Some(out)
}

/// Combine this computer's data with the gist's.
pub fn merge(local: &Payload, remote: &Payload) -> Payload {
    let (mut sessions, sessions_deleted) = merge_items(
        &local.sessions,
        &local.sessions_deleted,
        &remote.sessions,
        &remote.sessions_deleted,
        |p| (p.sync_id.as_str(), p.changed),
        |mine, gist| keep_unknown(&mut mine.extra, &gist.extra),
    );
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
    // Resolve each reference on the side that supplied the winning session.
    fn hosts(side: &Payload) -> HashMap<&str, &str> {
        let mut hosts = HashMap::new();
        for p in side.sessions.iter().filter(|p| p.kind().is_ssh()) {
            hosts.entry(p.name.as_str()).or_insert(p.sync_id.as_str());
        }
        hosts
    }
    let local_hosts = hosts(local);
    let remote_hosts = hosts(remote);
    let remote_versions: HashMap<_, _> = remote.sessions.iter().map(|p| (&p.sync_id, p.changed)).collect();
    let final_names: HashMap<_, _> = sessions.iter().map(|p| (p.sync_id.clone(), p.name.clone())).collect();
    for profile in sessions.iter_mut().filter(|p| !p.jump_host.is_empty()) {
        let hosts =
            if remote_versions.get(&profile.sync_id) == Some(&profile.changed) { &remote_hosts } else { &local_hosts };
        if let Some(name) = hosts.get(profile.jump_host.trim()).and_then(|id| final_names.get(*id))
            && name != profile.jump_host.trim()
        {
            profile.jump_host.clone_from(name);
        }
    }
    let (snippets, snippets_deleted) = merge_items(
        &local.snippets,
        &local.snippets_deleted,
        &remote.snippets,
        &remote.snippets_deleted,
        |s| (s.sync_id.as_str(), s.changed),
        |mine, gist| keep_unknown(&mut mine.extra, &gist.extra),
    );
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
    payload.check_ids()?;
    Ok(payload)
}

/// What one sync needs, gathered on the UI thread.
pub struct Job {
    pub tokens: github::Tokens,
    pub passphrase: String,
    pub local: Payload,
    pub gist_id: Option<String>,
    pub sync_discovered_at: i64,
}

pub struct Outcome {
    /// Starting snapshot, merged data and gist id, or the error that stopped the job.
    pub result: Result<(Payload, Payload, String, Option<i64>), String>,
    /// Set when the sign-in was renewed and must be stored again.
    pub tokens: Option<github::Tokens>,
}

/// Download, merge and upload. Runs off the UI thread.
pub fn run(job: Job) -> Outcome {
    run_with(job, github::refresh, |token, passphrase, local, gist_id, discovered_at| {
        sync_gist(
            local,
            passphrase,
            gist_id,
            |id| github::find_gist(token, id, discovered_at),
            |id, text| match id {
                Some(id) => github::update_gist(token, id, text),
                None => github::create_gist(token, text),
            },
            |id, sha| github::read_revision(token, id, sha),
        )
    })
}

fn run_with(
    job: Job,
    refresh: impl FnOnce(&github::Tokens) -> Result<github::Tokens, String>,
    sync: impl FnOnce(&str, &str, &Payload, Option<&str>, i64) -> Result<(Payload, String, Option<i64>), String>,
) -> Outcome {
    let Job { mut tokens, passphrase, local, gist_id, sync_discovered_at } = job;
    let mut renewed = None;
    let result = (|| {
        local.check_ids()?;
        if tokens.needs_refresh(now()) {
            tokens = refresh(&tokens)?;
            renewed = Some(tokens.clone());
        }
        let (merged, gist_id, discovered_at) =
            sync(&tokens.access, &passphrase, &local, gist_id.as_deref(), sync_discovered_at)?;
        Ok((local, merged, gist_id, discovered_at))
    })();
    Outcome { result, tokens: renewed }
}

fn decrypt_payload(
    text: &str,
    passphrase: &str,
    cached: Option<&crypto::Key>,
) -> Result<(Vec<u8>, crypto::Key), String> {
    let envelope = crypto::parse(text)?;
    let key = crypto::key_for(&envelope, passphrase, cached)?;
    Ok((key.open(&envelope)?, key))
}

fn open_payload(text: &str, passphrase: &str, cached: Option<&crypto::Key>) -> Result<(Payload, crypto::Key), String> {
    let (plain, key) = decrypt_payload(text, passphrase, cached)?;
    Ok((parse_payload(&plain)?, key))
}

fn sync_gist(
    local: &Payload,
    passphrase: &str,
    gist_id: Option<&str>,
    mut read: impl FnMut(Option<&str>) -> Result<github::Search, String>,
    mut write: impl FnMut(Option<&str>, &str) -> Result<github::Write, String>,
    mut read_revision: impl FnMut(&str, &str) -> Result<Option<String>, String>,
) -> Result<(Payload, String, Option<i64>), String> {
    let mut found = read(gist_id)?;
    let discovered_at = found.discovered_at;
    let mut local = Cow::Borrowed(local);
    let mut cached = None;
    let mut repaired_key = None;
    let mut merged_duplicate = false;
    for _ in 0..3 {
        // Merge lower-priority gists first so the chosen gist still wins ties.
        for duplicate in found.duplicates.drain(..).rev() {
            if let Ok((plain, _)) = decrypt_payload(&duplicate.content, passphrase, cached.as_ref()) {
                local = Cow::Owned(merge(&local, &parse_payload(&plain)?));
                merged_duplicate = true;
            }
        }
        let (merged, key) = if let Some(key) = repaired_key.take() {
            (local.as_ref().clone(), key)
        } else if let Some(gist) = &found.gist {
            let (remote, key) = open_payload(&gist.content, passphrase, cached.as_ref())?;
            let merged = merge(&local, &remote);
            if !merged_duplicate && merged.same_upload(&remote) {
                return Ok((merged, gist.id.clone(), discovered_at));
            }
            (merged, key)
        } else {
            let key = match cached.take() {
                Some(key) => key,
                None => crypto::Key::new(passphrase, crypto::ITERATIONS)?,
            };
            (merge(&local, &Payload::default()), key)
        };
        let plain = serde_json::to_vec(&merged.for_upload()).map_err(|e| e.to_string())?;
        let text = serde_json::to_string(&key.seal(&plain)?).map_err(|e| e.to_string())?;
        github::check_upload_size(text.len())?;
        // Check after encryption to keep the race before the write short.
        let id = found.gist.as_ref().map(|gist| gist.id.as_str());
        let latest = read(id)?;
        if latest.gist != found.gist {
            found = latest;
            cached = Some(key);
            continue;
        }
        let written = write(id, &text)?;
        let Some(base) = found.gist else {
            // A competing creation can land after the last search.
            found = read(None)?;
            if found.gist.as_ref().is_none_or(|gist| gist.id == written.id) && found.duplicates.is_empty() {
                return Ok((merged, written.id, discovered_at));
            }
            local = Cow::Owned(merged);
            cached = Some(key);
            continue;
        };
        let intervening = written.intervening(base.revision.as_deref());
        if intervening.is_empty() {
            return Ok((merged, written.id, discovered_at));
        }

        let mut repaired = merged.clone();
        for sha in intervening.iter().rev() {
            let Some(text) = read_revision(&written.id, sha)? else {
                return Ok((merged, written.id, discovered_at));
            };
            let (remote, _) = open_payload(&text, passphrase, Some(&key))?;
            repaired = merge(&repaired, &remote);
        }
        local = Cow::Owned(repaired);
        found = github::Search {
            gist: Some(github::Gist { id: written.id, content: text, revision: written.history.into_iter().next() }),
            duplicates: Vec::new(),
            discovered_at: None,
        };
        // The provisional upload predates the recovered data, so skip merging it back in.
        repaired_key = Some(key);
    }
    Err("The sync gist kept changing on another computer. Try syncing again.".into())
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn session(name: &str, id: &str, changed: i64) -> Profile {
        Profile { name: name.into(), sync_id: id.into(), changed, ..Profile::default() }
    }

    fn snippet(name: &str, id: &str, changed: i64) -> Snippet {
        Snippet { name: name.into(), template: "show ver".into(), sync_id: id.into(), changed, ..Snippet::default() }
    }

    fn sealed_sessions(key: &crypto::Key, sessions: Vec<Profile>) -> String {
        let payload = Payload { sessions, ..Default::default() };
        serde_json::to_string(&key.seal(&serde_json::to_vec(&payload).unwrap()).unwrap()).unwrap()
    }

    fn gist(id: &str, revision: &str, content: &str) -> github::Gist {
        github::Gist { id: id.into(), revision: Some(revision.into()), content: content.into() }
    }

    fn search(gist: Option<github::Gist>) -> github::Search {
        github::Search { gist, duplicates: Vec::new(), discovered_at: None }
    }

    fn written(id: &str, history: &[&str]) -> github::Write {
        github::Write { id: id.into(), history: history.iter().map(|&sha| sha.into()).collect() }
    }

    fn session_names(payload: &Payload) -> BTreeSet<&str> {
        payload.sessions.iter().map(|session| session.name.as_str()).collect()
    }

    #[test]
    fn upload_remerges_when_the_gist_changes_or_appears() {
        let key = crypto::Key::new("phrase", 1).unwrap();
        let snapshot = |revision, names: &[&str]| {
            let text = sealed_sessions(&key, names.iter().map(|n| session(n, n, 1)).collect());
            search(Some(gist("gist", revision, &text)))
        };
        let local = Payload { sessions: vec![session("mine", "mine", 1)], ..Default::default() };
        let latest_text = sealed_sessions(&key, vec![session("first", "first", 1), session("second", "second", 1)]);
        let latest = || search(Some(gist("gist", "latest", &latest_text)));
        for initial in [search(None), snapshot("base", &["first"])] {
            let first_recheck = initial.gist.as_ref().map(|_| "gist");
            let mut reads = [(None, initial), (first_recheck, latest()), (Some("gist"), latest())].into_iter();
            let mut writes = 0;
            let (merged, id, _) = sync_gist(
                &local,
                "phrase",
                None,
                |id| {
                    let (expected, found) = reads.next().unwrap();
                    assert_eq!(id, expected);
                    Ok(found)
                },
                |id, encrypted| {
                    assert_eq!(id, Some("gist"));
                    let (payload, _) = open_payload(encrypted, "phrase", Some(&key))?;
                    assert_eq!(payload.sessions.len(), 3);
                    writes += 1;
                    Ok(written("gist", &["ours", "latest"]))
                },
                |_, _| panic!("an immediate parent needs no recovery"),
            )
            .unwrap();
            assert_eq!(id, "gist");
            assert_eq!(merged.sessions.len(), 3);
            assert_eq!(writes, 1);
            assert_eq!(reads.len(), 0);
        }
        let mut reads = (0..4).map(|i| search(Some(gist("gist", &i.to_string(), &latest_text))));
        let error = sync_gist(
            &local,
            "phrase",
            Some("gist"),
            |_| Ok(reads.next().unwrap()),
            |_, _| panic!("stale write"),
            |_, _| panic!("no write took place"),
        )
        .unwrap_err();
        assert!(error.contains("kept changing"));
        assert_eq!(reads.len(), 0);
    }

    #[test]
    fn skewed_first_response_stops_sync_before_a_write() {
        let server = "Tue, 14 Nov 2023 22:13:20 GMT";
        let error = sync_gist(
            &Payload::default(),
            "phrase",
            None,
            |_| Err(github::clock_error(server, 1_700_000_600).unwrap()),
            |_, _| panic!("a skewed clock must not write"),
            |_, _| panic!("a skewed clock must not read revisions"),
        )
        .unwrap_err();
        assert!(error.contains("10 minutes ahead"));
    }

    #[test]
    fn upload_recovers_intervening_revisions_oldest_first() {
        let key = crypto::Key::new("phrase", 1).unwrap();
        let local = Payload {
            sessions: vec![session("local", "local", 1), session("local tie", "shared", 2)],
            ..Default::default()
        };
        let base = sealed_sessions(&key, vec![session("base", "base", 1)]);
        let older = sealed_sessions(&key, vec![session("older", "older", 1), session("older tie", "shared", 2)]);
        let newer = sealed_sessions(&key, vec![session("newer", "newer", 1), session("newer tie", "shared", 2)]);
        let head = RefCell::new(gist("gist", "base", &base));
        let mut revisions = [("older", older), ("newer", newer)].into_iter();
        let mut writes = 0;
        let (merged, _, _) = sync_gist(
            &local,
            "phrase",
            Some("gist"),
            |id| {
                assert_eq!(id, Some("gist"));
                let current = head.borrow();
                Ok(search(Some(gist("gist", current.revision.as_deref().unwrap(), &current.content))))
            },
            |id, encrypted| {
                assert_eq!(id, Some("gist"));
                writes += 1;
                if writes == 1 {
                    *head.borrow_mut() = gist("gist", "firstwrite", encrypted);
                    Ok(written("gist", &["firstwrite", "newer", "older", "base"]))
                } else {
                    let (payload, _) = open_payload(encrypted, "phrase", Some(&key))?;
                    assert_eq!(
                        session_names(&payload),
                        BTreeSet::from(["base", "local", "newer", "newer tie", "older"])
                    );
                    Ok(written("gist", &["repaired", "firstwrite"]))
                }
            },
            |id, sha| {
                assert_eq!(id, "gist");
                let (expected, text) = revisions.next().unwrap();
                assert_eq!(sha, expected);
                Ok(Some(text))
            },
        )
        .unwrap();
        assert_eq!(merged.sessions.len(), 5);
        assert_eq!(writes, 2);
        assert_eq!(revisions.len(), 0);
    }

    #[test]
    fn upload_recovery_is_bounded_and_preserves_earlier_recovered_changes() {
        let key = crypto::Key::new("phrase", 1).unwrap();
        let local = Payload { sessions: vec![session("local", "local", 1)], ..Default::default() };
        let base = sealed_sessions(&key, Vec::new());
        let head = RefCell::new(("base".to_owned(), base));
        let mut attempts = 0;
        let error = sync_gist(
            &local,
            "phrase",
            Some("gist"),
            |_| {
                let (sha, content) = &*head.borrow();
                Ok(search(Some(gist("gist", sha, content))))
            },
            |_, content| {
                let (payload, _) = open_payload(content, "phrase", Some(&key))?;
                assert_eq!(payload.sessions.len(), attempts + 1);
                attempts += 1;
                let ours = format!("ours{attempts}");
                let rival = format!("rival{attempts}");
                let (base, _) = head.replace((ours.clone(), content.into()));
                Ok(written("gist", &[&ours, &rival, &base]))
            },
            |_, sha| Ok(Some(sealed_sessions(&key, vec![session(sha, sha, 1)]))),
        )
        .unwrap_err();
        assert!(error.contains("kept changing"));
        assert_eq!(attempts, 3);
    }

    #[test]
    fn upload_succeeds_when_revision_history_is_missing_or_truncated() {
        let key = crypto::Key::new("phrase", 1).unwrap();
        let local = Payload { sessions: vec![session("local", "local", 1)], ..Default::default() };
        let base = sealed_sessions(&key, Vec::new());
        for history in [&[][..], &["ours", "rival"][..]] {
            let (_, id, _) = sync_gist(
                &local,
                "phrase",
                None,
                |_| Ok(search(Some(gist("gist", "base", &base)))),
                |_, _| Ok(written("gist", history)),
                |_, _| panic!("history does not reach the base"),
            )
            .unwrap();
            assert_eq!(id, "gist");
        }
    }

    #[test]
    fn discovery_merges_decryptable_duplicates_into_the_chosen_gist_only() {
        let key = crypto::Key::new("phrase", 1).unwrap();
        let other_key = crypto::Key::new("phrase", 1).unwrap();
        let wrong_key = crypto::Key::new("other phrase", 1).unwrap();
        let base = sealed_sessions(&key, vec![session("canonical", "shared", 1)]);
        let local = Payload { sessions: vec![session("local", "local", 1)], ..Default::default() };
        let duplicate = |id, key, sessions| gist(id, "base", &sealed_sessions(key, sessions));
        let mut reads = [
            (
                None,
                github::Search {
                    gist: Some(gist("a", "base", &base)),
                    duplicates: vec![
                        duplicate("b", &other_key, vec![session("second", "second", 1), session("tie", "shared", 1)]),
                        duplicate("c", &key, vec![session("third", "third", 1)]),
                        duplicate("d", &wrong_key, vec![session("wrong", "wrong", 1)]),
                    ],
                    discovered_at: None,
                },
            ),
            (Some("a"), search(Some(gist("a", "base", &base)))),
        ]
        .into_iter();
        let expected = BTreeSet::from(["canonical", "local", "second", "third"]);
        let (merged, id, _) = sync_gist(
            &local,
            "phrase",
            None,
            |id| {
                let (expected, found) = reads.next().unwrap();
                assert_eq!(id, expected);
                Ok(found)
            },
            |id, encrypted| {
                assert_eq!(id, Some("a"));
                let payload = parse_payload(&key.open(&crypto::parse(encrypted)?)?)?;
                assert_eq!(session_names(&payload), expected);
                Ok(written("a", &["ours", "base"]))
            },
            |_, _| panic!("independent gists do not share history"),
        )
        .unwrap();
        assert_eq!(id, "a");
        assert_eq!(session_names(&merged), expected);
        assert_eq!(reads.len(), 0);
    }

    #[test]
    fn discovery_reports_a_newer_payload_in_a_decryptable_duplicate() {
        let key = crypto::Key::new("phrase", 1).unwrap();
        let base = sealed_sessions(&key, Vec::new());
        let future = format!(r#"{{"version":{}}}"#, PAYLOAD_VERSION + 1);
        let future = serde_json::to_string(&key.seal(future.as_bytes()).unwrap()).unwrap();
        let error = sync_gist(
            &Payload::default(),
            "phrase",
            None,
            |_| {
                Ok(github::Search {
                    gist: Some(gist("a", "base", &base)),
                    duplicates: vec![gist("b", "base", &future)],
                    discovered_at: None,
                })
            },
            |_, _| panic!("cannot finish merging a newer payload"),
            |_, _| panic!("no write took place"),
        )
        .unwrap_err();
        assert!(error.contains("newer Snekkie"));
    }

    #[test]
    fn unchanged_sync_returns_the_gist_id_without_writing() {
        let key = crypto::Key::new("phrase", 1).unwrap();
        let base = sealed_sessions(&key, Vec::new());
        let (.., id, _) = sync_gist(
            &Payload::default(),
            "phrase",
            None,
            |_| Ok(search(Some(gist("gist", "base", &base)))),
            |_, _| panic!("payload is unchanged"),
            |_, _| panic!("no write took place"),
        )
        .unwrap();
        assert_eq!(id, "gist");
    }

    #[test]
    fn competing_creation_is_merged_before_caching_the_chosen_gist() {
        let key = crypto::Key::new("phrase", 1).unwrap();
        let competing = sealed_sessions(&key, vec![session("theirs", "theirs", 1)]);
        let local = Payload { sessions: vec![session("mine", "mine", 1)], ..Default::default() };
        let created = RefCell::new(String::new());
        let mut reads = 0;
        let (merged, id, _) = sync_gist(
            &local,
            "phrase",
            None,
            |id| {
                reads += 1;
                let canonical = || gist("a", "base", &competing);
                match (reads, id) {
                    (1 | 2, None) => Ok(search(None)),
                    (3, None) => Ok(github::Search {
                        gist: Some(canonical()),
                        duplicates: vec![gist("z", "new", &created.borrow())],
                        discovered_at: None,
                    }),
                    (4, Some("a")) => Ok(search(Some(canonical()))),
                    _ => panic!("unexpected lookup {reads} for {id:?}"),
                }
            },
            |id, encrypted| match id {
                None => {
                    created.replace(encrypted.into());
                    Ok(written("z", &["new"]))
                }
                Some("a") => {
                    let (payload, _) = open_payload(encrypted, "phrase", Some(&key))?;
                    assert_eq!(session_names(&payload), BTreeSet::from(["mine", "theirs"]));
                    Ok(written("a", &["ours", "base"]))
                }
                _ => panic!("uploaded to a duplicate"),
            },
            |_, _| panic!("creation has no intervening revisions"),
        )
        .unwrap();
        assert_eq!(id, "a");
        assert_eq!(merged.sessions.len(), 2);
        assert_eq!(reads, 4);
    }

    #[test]
    fn refresh_survives_a_failed_gist_read() {
        let expired = github::Tokens { access: "old".into(), refresh: "old refresh".into(), expires_at: 1 };
        let fresh = github::Tokens { access: "new".into(), refresh: "new refresh".into(), expires_at: now() + 9999 };
        let job = Job {
            tokens: expired,
            passphrase: String::new(),
            local: Payload::default(),
            gist_id: Some("cached".into()),
            sync_discovered_at: 0,
        };
        let outcome = run_with(
            job,
            |_| Ok(fresh.clone()),
            |token, _, _, id, _| {
                assert_eq!(token, fresh.access);
                assert_eq!(id, Some("cached"));
                Err("read failed".into())
            },
        );
        assert_eq!(outcome.result.unwrap_err(), "read failed");
        assert_eq!(outcome.tokens, Some(fresh));
    }

    #[test]
    fn outcome_reports_discovery_time_only_when_sync_discovered() {
        let tokens = github::Tokens { access: "token".into(), refresh: String::new(), expires_at: now() + 9999 };
        for discovered_at in [None, Some(1234)] {
            let outcome = run_with(
                Job {
                    tokens: tokens.clone(),
                    passphrase: String::new(),
                    local: Payload::default(),
                    gist_id: Some("cached".into()),
                    sync_discovered_at: 0,
                },
                |_| panic!("the token is fresh"),
                move |_, _, _, _, _| Ok((Payload::default(), "gist".into(), discovered_at)),
            );
            assert_eq!(outcome.result.unwrap().3, discovered_at);
        }
    }

    #[test]
    fn jump_hosts_follow_the_winning_sessions_side_through_renames() {
        let side = |id: &str, child: &str, changed| Payload {
            sessions: vec![
                session("gateway", id, 1),
                Profile { jump_host: "gateway".into(), ..session(child, child, 1) },
                Profile { jump_host: "gateway".into(), ..session("shared", "shared", changed) },
            ],
            ..Default::default()
        };
        let remote = side("remote", "theirs", 2);
        for (changed, winner) in [(2, "remote"), (3, "local")] {
            let local = side("local", "mine", changed);
            let merged = merge(&local, &remote);
            for (name, host_id) in [("mine", "local"), ("theirs", "remote"), ("shared", winner)] {
                let child = merged.sessions.iter().find(|p| p.name == name).unwrap();
                assert_eq!(crate::profiles::jump_chain(child, &merged.sessions).unwrap()[0].sync_id, host_id);
            }
        }
    }

    #[test]
    fn farm_tie_uses_the_gist_balance() {
        let local = Farm { xp: 50, saved_at: 10, bits: 20, ..Default::default() };
        let remote = Farm { bits: 30, ..local.clone() };
        assert_eq!(merge_farm(Some(&local), Some(&remote)), Some(remote));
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
        let start = now() - 60;
        let local = Payload {
            sessions: vec![session("old", "a", start + 10), session("kept", "b", start + 50)],
            ..Payload::default()
        };
        let remote = Payload {
            sessions_deleted: vec![
                Tombstone { id: "a".into(), at: start + 20 },
                Tombstone { id: "b".into(), at: start + 40 },
            ],
            ..Payload::default()
        };
        let merged = merge(&local, &remote);
        assert_eq!(merged.sessions.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["kept"]);
        assert_eq!(merged.sessions_deleted, [Tombstone { id: "a".into(), at: start + 20 }]);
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
    fn same_name_sessions_made_apart_settle_on_one_set_of_names() {
        let a = Payload { sessions: vec![session("core", "a", 1)], ..Payload::default() };
        let b = Payload { sessions: vec![session("Core", "z", 1)], ..Payload::default() };
        let gist = merge(&a, &Payload::default());
        let b = merge(&b, &gist);
        let a = merge(&a, &b);
        let names = |p: &Payload| {
            let mut n: Vec<_> = p.sessions.iter().map(|s| (s.sync_id.clone(), s.name.clone())).collect();
            n.sort();
            n
        };
        assert_eq!(names(&a), names(&b), "both computers show the same names");
        assert_eq!(names(&merge(&b, &a)), names(&a), "and stop renaming each other's sessions");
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
    fn sync_keeps_the_best_score_even_if_it_came_from_a_shorter_run() {
        let data =
            |wave, score| InvadeData { best: [("rig".to_string(), Best { wave, score })].into(), ..Default::default() };
        let (a, b) = (data(3, 900), data(5, 100));
        for (one, other) in [(&a, &b), (&b, &a)] {
            assert_eq!(merge_invade(Some(one), Some(other)).unwrap().best["rig"], Best { wave: 5, score: 900 });
        }
    }

    #[test]
    fn sync_retires_expired_gist_tombstones() {
        let expired = Tombstone { id: "old".into(), at: i64::MIN };
        let remote =
            Payload { sessions_deleted: vec![expired.clone()], snippets_deleted: vec![expired], ..Default::default() };
        let merged = merge(&Payload::default(), &remote);
        assert!(merged.sessions_deleted.is_empty());
        assert!(merged.snippets_deleted.is_empty());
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
    fn sync_rejects_items_that_would_merge_under_one_id() {
        for (first, second) in [("", ""), ("shared", "shared")] {
            let sessions =
                Payload { sessions: vec![session("a", first, 1), session("b", second, 2)], ..Default::default() };
            let snippets =
                Payload { snippets: vec![snippet("a", first, 1), snippet("b", second, 2)], ..Default::default() };
            for payload in [sessions, snippets] {
                assert!(parse_payload(&serde_json::to_vec(&payload).unwrap()).is_err());
            }
        }
    }

    #[test]
    fn edits_advance_past_the_base_time_and_deletions_keep_up() {
        use crate::{profiles::ProfileStore, snippets::SnippetStore};
        let dir = tempfile::tempdir().unwrap();
        let previous = now() + 60;
        assert_eq!(edit_time(previous, previous), Ok(previous + 1));
        assert!(edit_time(previous, i64::MAX).is_err());
        let mut profiles = ProfileStore::open(dir.path().join("sessions.json"));
        profiles.profiles.push(session("core", "a", previous));
        profiles.write(vec![]).unwrap();
        profiles.put(Profile { host: "new".into(), ..session("core", "a", previous) }).unwrap();
        assert_eq!(profiles.profiles[0].changed, previous + 1);
        profiles.remove("core").unwrap();
        assert!(profiles.deleted[0].at > previous);

        let mut snippets = SnippetStore::open(dir.path().join("snippets.json"));
        snippets.apply_sync(vec![snippet("ver", "b", previous)], vec![]).unwrap();
        let id = snippets.snippets[0].id;
        snippets.put(Snippet { id, template: "new".into(), ..snippet("ver", "b", previous) }).unwrap();
        assert_eq!(snippets.snippets[0].changed, previous + 1);
        snippets.delete(id).unwrap();
        assert!(snippets.deleted[0].at > previous);
    }

    #[test]
    fn future_item_fields_survive_sync_disk_and_edits_but_stay_out_of_transfers() {
        use crate::{profiles, snippets};
        let data = br#"{"version":1,"sessions":[{"sync_id":"p","name":"core","kind":"ssh","host":"core","future":{"x":1}}],"snippets":[{"sync_id":"s","name":"ver","template":"show","future":[42]}]}"#;
        let remote = parse_payload(data).unwrap();
        let prior = Payload {
            sessions: vec![session("core", "p", 1)],
            snippets: vec![snippet("ver", "s", 1)],
            ..Default::default()
        };
        let merged = merge(&prior, &remote);
        let dir = tempfile::tempdir().unwrap();
        let mut profiles = profiles::ProfileStore::open(dir.path().join("sessions.json"));
        profiles.profiles = merged.sessions;
        profiles.write(vec![]).unwrap();
        profiles.load();
        profiles.put(Profile { name: "core".into(), host: "edited".into(), ..Default::default() }).unwrap();
        profiles.load();
        let mut snippets = snippets::SnippetStore::open(dir.path().join("snippets.json"));
        snippets.apply_sync(merged.snippets, vec![]).unwrap();
        snippets = snippets::SnippetStore::open(snippets.path);
        let id = snippets.snippets[0].id;
        snippets.put(Snippet { id, name: "ver".into(), template: "edited".into(), ..Default::default() }).unwrap();
        snippets = snippets::SnippetStore::open(snippets.path);
        let local = Payload { sessions: profiles.profiles, snippets: snippets.snippets, ..Default::default() };
        let upload = serde_json::json!(local.for_upload());
        assert_eq!(upload["sessions"][0]["future"], serde_json::json!({"x":1}));
        assert_eq!(upload["snippets"][0]["future"], serde_json::json!([42]));
        assert!(!profiles::export_profiles(&local.sessions).unwrap().contains("future"));
        assert!(!snippets::export_snippets(&local.snippets).unwrap().contains("future"));
        assert!(profiles::parse_import(data).unwrap().profiles[0].extra.is_empty());
        assert!(snippets::parse_import(data).unwrap().snippets[0].extra.is_empty());
    }

    #[test]
    fn newer_formats_are_refused_and_unknown_data_kept() {
        assert!(parse_payload(br#"{"version": 99}"#).unwrap_err().contains("newer"));
        let payload = parse_payload(br#"{"version": 1, "themes": [1]}"#).unwrap();
        let merged = merge(&Payload::default(), &payload);
        assert!(merged.other.contains_key("themes"));
    }
}
