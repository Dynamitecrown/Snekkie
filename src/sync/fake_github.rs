use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};

use super::{Job, Payload, Tombstone, github, now, open_payload, run};
use crate::profiles::Profile;

const FILE: &str = github::FILE;
const PASSPHRASE: &str = "two computers";
const LIST: &str = "/gists?per_page=100&page=1";
const TRUNCATE_AT: usize = 1024 * 1024;
type Header = (&'static str, &'static str);

struct Server {
    port: u16,
    state: Arc<Mutex<State>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind fake GitHub on 127.0.0.1");
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let worker_state = Arc::clone(&state);
        let thread = thread::spawn(move || serve(listener, port, &worker_state));
        Self { port, state, thread: Some(thread) }
    }

    fn requests(&self) -> Vec<String> {
        std::mem::take(&mut self.state.lock().unwrap().requests)
    }

    fn history(&self, id: &str) -> Vec<Revision> {
        self.state.lock().unwrap().gists[id].revisions.clone()
    }

    fn stored(&self, id: &str) -> Payload {
        self.history(id).last().unwrap().payload()
    }

    fn fail(&self, method: &str, path: &str, status: u16, headers: &[Header]) {
        let response = Response::json(status, json!({ "message": "injected failure" }));
        self.state
            .lock()
            .unwrap()
            .faults
            .insert(format!("{method} {path}"), Response { headers: headers.to_vec(), ..response });
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // An empty connection wakes the listener for shutdown.
        drop(TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)));
        let result = self.thread.take().unwrap().join();
        if !thread::panicking() {
            result.unwrap();
        }
    }
}

struct Request {
    method: String,
    target: String,
    body: Vec<u8>,
}

impl Request {
    fn read(stream: &mut TcpStream) -> io::Result<Option<Self>> {
        let timeout = Some(Duration::from_secs(5));
        stream.set_read_timeout(timeout)?;
        stream.set_write_timeout(timeout)?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let mut words = line.split_whitespace();
        let method = words.next().unwrap().to_owned();
        let target = words.next().unwrap().to_owned();
        assert_eq!(words.next(), Some("HTTP/1.1"));
        let mut headers = BTreeMap::new();
        loop {
            line.clear();
            assert_ne!(reader.read_line(&mut line)?, 0, "incomplete request headers");
            if line == "\r\n" {
                break;
            }
            let (name, value) = line.split_once(':').unwrap();
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        if target.starts_with("/raw/") {
            assert!(!headers.contains_key("authorization"));
        } else {
            assert_eq!(headers["authorization"], "Bearer fake-token");
            assert_eq!(headers["accept"], "application/vnd.github+json");
            assert_eq!(headers["x-github-api-version"], "2022-11-28");
        }
        let mut body = vec![0; headers.get("content-length").map_or(0, |len| len.parse().unwrap())];
        reader.read_exact(&mut body)?;
        Ok(Some(Self { method, target, body }))
    }
}

struct Response {
    status: u16,
    content_type: &'static str,
    headers: Vec<Header>,
    body: Vec<u8>,
}

impl Response {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            content_type: "application/json",
            headers: Vec::new(),
            body: serde_json::to_vec(&value).unwrap(),
        }
    }

    fn missing() -> Self {
        Self::json(404, json!({ "message": "Not Found" }))
    }

    fn send(self, mut stream: TcpStream) -> io::Result<()> {
        let reason = match self.status {
            200 => "OK",
            201 => "Created",
            403 => "Forbidden",
            404 => "Not Found",
            422 => "Unprocessable Entity",
            500 => "Internal Server Error",
            _ => "Injected Status",
        };
        let date = chrono::Utc::now().format("%a, %d %b %Y %H:%M:%S GMT");
        write!(
            stream,
            "HTTP/1.1 {} {reason}\r\nDate: {date}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
            self.status,
            self.content_type,
            self.body.len()
        )?;
        for (header, value) in self.headers {
            write!(stream, "{header}: {value}\r\n")?;
        }
        stream.write_all(b"\r\n")?;
        stream.write_all(&self.body)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Revision {
    sha: String,
    committed_at: String,
    content: String,
}

impl Revision {
    fn payload(&self) -> Payload {
        open_payload(&self.content, PASSPHRASE, None).unwrap().0
    }
}

struct Gist {
    id: String,
    public: bool,
    description: String,
    revisions: Vec<Revision>,
}

impl Gist {
    fn write(&mut self, content: String) {
        self.revisions.push(Revision {
            sha: format!("{:040x}", self.revisions.len() + 1),
            committed_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            content,
        });
    }

    fn summary(&self, revision: &Revision) -> Value {
        json!({
            "id": self.id, "public": self.public, "description": self.description,
            "files": { FILE: { "filename": FILE, "size": revision.content.len() } }
        })
    }

    fn full(&self, port: u16, index: usize) -> Value {
        let revision = &self.revisions[index];
        let mut result = self.summary(revision);
        let file = &mut result["files"][FILE];
        let truncated = revision.content.len() > TRUNCATE_AT;
        file["truncated"] = json!(truncated);
        file["content"] = json!(if truncated { "" } else { &revision.content });
        file["raw_url"] = json!(format!("http://127.0.0.1:{port}/raw/{}/{}/{FILE}", self.id, revision.sha));
        result["history"] = Value::Array(
            self.revisions[..=index]
                .iter()
                .rev()
                .map(|revision| json!({ "version": revision.sha, "committed_at": revision.committed_at }))
                .collect(),
        );
        result
    }

    fn head(&self, port: u16) -> Value {
        self.full(port, self.revisions.len() - 1)
    }
}

#[derive(Default)]
struct State {
    next_id: u32,
    gists: BTreeMap<String, Gist>,
    requests: Vec<String>,
    faults: BTreeMap<String, Response>,
    before_patch: Option<(String, String)>,
    pair_creates: bool,
}

impl State {
    fn create(&mut self, description: String, public: bool, content: String) -> &Gist {
        self.next_id += 1;
        let id = format!("{:032x}", self.next_id);
        let mut gist = Gist { id: id.clone(), public, description, revisions: Vec::new() };
        gist.write(content);
        self.gists.entry(id).or_insert(gist)
    }

    fn respond(&mut self, port: u16, request: Request) -> Response {
        let key = format!("{} {}", request.method, request.target);
        self.requests.push(key.clone());
        if let Some(fault) = self.faults.remove(&key) {
            return fault;
        }
        let (path, query) = request.target.split_once('?').unwrap_or((&request.target, ""));
        let segments: Vec<_> = path.trim_start_matches('/').split('/').collect();
        let content = |body: &Value| body["files"][FILE]["content"].as_str().unwrap().to_owned();
        match (request.method.as_str(), segments.as_slice()) {
            ("GET", ["gists"]) => {
                let parameter =
                    |name| query.split('&').filter_map(|pair| pair.split_once('=')).find(|&(key, _)| key == name);
                let number = |name, default| parameter(name).map_or(default, |(_, value)| value.parse().unwrap());
                let count = number("per_page", 30);
                let page = number("page", 1);
                let list = self.gists.values().rev().skip((page - 1) * count).take(count);
                Response::json(
                    200,
                    Value::Array(list.map(|gist| gist.summary(gist.revisions.last().unwrap())).collect()),
                )
            }
            ("GET", ["gists", id]) => {
                self.gists.get(*id).map_or_else(Response::missing, |gist| Response::json(200, gist.head(port)))
            }
            ("GET", ["gists", id, sha]) => {
                let Some(gist) = self.gists.get(*id) else { return Response::missing() };
                let Some(index) = gist.revisions.iter().position(|revision| revision.sha == *sha) else {
                    return Response::missing();
                };
                Response::json(200, gist.full(port, index))
            }
            ("POST", ["gists"]) => {
                let body: Value = serde_json::from_slice(&request.body).unwrap();
                let description = body["description"].as_str().unwrap().to_owned();
                let public = body["public"].as_bool().unwrap();
                Response::json(201, self.create(description, public, content(&body)).head(port))
            }
            ("PATCH", ["gists", id]) => {
                let Some(gist) = self.gists.get_mut(*id) else { return Response::missing() };
                if self.before_patch.as_ref().is_some_and(|(hook_id, _)| hook_id == *id) {
                    gist.write(self.before_patch.take().unwrap().1);
                }
                gist.write(content(&serde_json::from_slice(&request.body).unwrap()));
                Response::json(200, gist.head(port))
            }
            ("GET", ["raw", id, sha, FILE]) => {
                let revision = self.gists.get(*id).and_then(|gist| gist.revisions.iter().find(|rev| rev.sha == *sha));
                revision.map_or_else(Response::missing, |revision| Response {
                    status: 200,
                    content_type: "text/plain",
                    headers: Vec::new(),
                    body: revision.content.as_bytes().to_vec(),
                })
            }
            _ => panic!("unexpected request {key}"),
        }
    }
}

fn serve(listener: TcpListener, port: u16, state: &Mutex<State>) {
    let mut pending_create = None;
    for stream in listener.incoming() {
        let mut stream = stream.unwrap();
        let Some(request) = Request::read(&mut stream).unwrap() else { break };
        let mut state = state.lock().unwrap();
        if state.pair_creates && request.method == "POST" && request.target == "/gists" {
            let Some((first_stream, first_request)) = pending_create.take() else {
                // Keep the first write invisible to the second client's final list.
                pending_create = Some((stream, request));
                continue;
            };
            state.pair_creates = false;
            let first = state.respond(port, first_request);
            let second = state.respond(port, request);
            drop(state);
            first.send(first_stream).unwrap();
            second.send(stream).unwrap();
        } else {
            let response = state.respond(port, request);
            drop(state);
            response.send(stream).unwrap();
        }
    }
}

#[derive(Default)]
struct Computer {
    local: Payload,
    gist_id: Option<String>,
    discovered_at: i64,
}

impl Computer {
    fn add(&mut self, id: &str, name: &str, changed: i64) {
        self.local.sessions.push(Profile { name: name.into(), sync_id: id.into(), changed, ..Profile::default() });
    }

    fn sync(&mut self, server: &Server) -> Result<(), String> {
        self.sync_with_passphrase(server, PASSPHRASE)
    }

    fn sync_with_passphrase(&mut self, server: &Server, passphrase: &str) -> Result<(), String> {
        let job = Job {
            tokens: github::Tokens { access: "fake-token".into(), refresh: String::new(), expires_at: 0 },
            passphrase: passphrase.into(),
            local: self.local.clone(),
            gist_id: self.gist_id.clone(),
            sync_discovered_at: self.discovered_at,
        };
        let outcome = github::with_test_api(server.port, || run(job));
        assert!(outcome.tokens.is_none());
        let (started, merged, id, discovered_at) = outcome.result?;
        assert_eq!(started, self.local);
        self.local = merged;
        self.gist_id = Some(id);
        if let Some(at) = discovered_at {
            self.discovered_at = at;
        }
        Ok(())
    }

    fn id(&self) -> &str {
        self.gist_id.as_deref().unwrap()
    }
}

fn names(payload: &Payload) -> BTreeMap<&str, &str> {
    payload.sessions.iter().map(|profile| (profile.sync_id.as_str(), profile.name.as_str())).collect()
}

#[test]
fn two_computers_share_and_update_sessions() {
    let server = Server::start();
    let (mut a, mut b) = (Computer::default(), Computer::default());
    let changed = now();
    a.add("office", "Office", changed);
    a.add("home", "Home", changed);
    a.sync(&server).unwrap();
    let id = a.id().to_owned();
    {
        let state = server.state.lock().unwrap();
        assert_eq!(state.gists.len(), 1);
        let gist = &state.gists[&id];
        assert!(!gist.public);
        assert_eq!(gist.description, "Snekkie sync");
        assert_eq!(gist.revisions.len(), 1);
        assert!(!gist.revisions[0].content.contains("Office"));
    }
    assert_eq!(server.stored(&id), a.local);
    b.sync(&server).unwrap();
    assert_eq!(b.id(), id);
    assert_eq!(b.local, a.local);
    assert_eq!(server.history(&id).len(), 1);

    a.local.sessions[0].name = "Office router".into();
    a.local.sessions[0].changed = changed + 1;
    b.local.sessions[1].name = "Home switch".into();
    b.local.sessions[1].changed = changed + 1;
    a.sync(&server).unwrap();
    b.sync(&server).unwrap();
    a.sync(&server).unwrap();
    assert_eq!(a.local, b.local);
    assert_eq!(names(&b.local), BTreeMap::from([("office", "Office router"), ("home", "Home switch")]));
    assert_eq!(server.stored(&id), b.local);
    assert_eq!(server.history(&id).len(), 3);
}

#[test]
fn deletion_spreads_and_a_later_edit_survives() {
    let server = Server::start();
    let (mut a, mut b) = (Computer::default(), Computer::default());
    let changed = now() - 10;
    a.add("obsolete", "Obsolete", changed);
    a.add("shared", "Original", changed);
    a.sync(&server).unwrap();
    b.sync(&server).unwrap();

    let removed = Tombstone { id: "obsolete".into(), at: changed + 2 };
    let edited = Tombstone { id: "shared".into(), at: changed + 2 };
    a.local.sessions.clear();
    a.local.sessions_deleted = vec![removed.clone(), edited];
    a.sync(&server).unwrap();
    let deleted = server.stored(a.id());
    assert!(deleted.sessions.is_empty());
    assert_eq!(deleted.sessions_deleted, a.local.sessions_deleted);
    assert_eq!(deleted.sessions_deleted.len(), 2);
    b.local.sessions[0].changed = changed + 1;
    b.local.sessions[1].name = "Edited after deletion".into();
    b.local.sessions[1].changed = changed + 3;
    b.sync(&server).unwrap();
    a.sync(&server).unwrap();
    assert_eq!(a.local, b.local);
    assert_eq!(names(&b.local), BTreeMap::from([("shared", "Edited after deletion")]));
    assert_eq!(b.local.sessions_deleted, vec![removed]);
    assert_eq!(server.stored(a.id()), b.local);
    assert_eq!(server.history(a.id()).len(), 3);
}

#[test]
fn competing_patch_is_recovered_from_revision_history() {
    let server = Server::start();
    let (mut a, mut b) = (Computer::default(), Computer::default());
    let changed = now();
    a.add("base", "Base", changed);
    a.sync(&server).unwrap();
    b.sync(&server).unwrap();
    let id = a.id().to_owned();
    let base = server.history(&id).pop().unwrap();
    let (_, key) = open_payload(&base.content, PASSPHRASE, None).unwrap();
    a.add("rival", "A's edit", changed + 1);
    let rival = key.seal(&serde_json::to_vec(&a.local.for_upload()).unwrap()).unwrap();
    server.state.lock().unwrap().before_patch = Some((id.clone(), serde_json::to_string(&rival).unwrap()));
    b.add("local", "B's edit", changed + 1);
    server.requests();
    b.sync(&server).unwrap();

    let history = server.history(&id);
    assert_eq!(history.len(), 4);
    assert_eq!(history[0], base);
    assert_eq!(history[1].payload(), a.local);
    assert_eq!(names(&history[2].payload()), BTreeMap::from([("base", "Base"), ("local", "B's edit")]));
    let expected = BTreeMap::from([("base", "Base"), ("rival", "A's edit"), ("local", "B's edit")]);
    assert_eq!(names(&b.local), expected);
    assert_eq!(history[3].payload(), b.local);
    let get = format!("GET /gists/{id}");
    let patch = format!("PATCH /gists/{id}");
    let read_revision = format!("{get}/{}", history[1].sha);
    assert!(server.requests().ends_with(&[get.clone(), get.clone(), patch.clone(), read_revision, get, patch]));
    a.sync(&server).unwrap();
    assert_eq!(names(&a.local), expected);
    assert_eq!(names(&server.stored(&id)), expected);
}

#[test]
fn simultaneous_creations_converge_on_the_lowest_id() {
    let server = Server::start();
    server.state.lock().unwrap().pair_creates = true;
    let (mut a, mut b) = (Computer::default(), Computer::default());
    let changed = now();
    a.add("a", "A's session", changed);
    b.add("b", "B's session", changed);
    thread::scope(|scope| {
        let first = scope.spawn(|| a.sync(&server));
        b.sync(&server).unwrap();
        first.join().unwrap().unwrap();
    });
    let ids: Vec<_> = server.state.lock().unwrap().gists.keys().cloned().collect();
    let [lowest, duplicate] = ids.as_slice() else { panic!("expected two gists, got {ids:?}") };
    let first = server.history(lowest)[0].payload();
    let second = server.history(duplicate)[0].payload();
    assert_eq!(first.sessions.len(), 1);
    assert_eq!(second.sessions.len(), 1);
    assert_ne!(first.sessions[0].sync_id, second.sessions[0].sync_id);
    assert_eq!(server.requests().iter().filter(|request| *request == "POST /gists").count(), 2);

    let canonical_history = server.history(lowest);
    a.sync(&server).unwrap();
    b.sync(&server).unwrap();
    assert_eq!([a.id(), b.id()], [lowest, lowest]);
    let expected = BTreeMap::from([("a", "A's session"), ("b", "B's session")]);
    assert_eq!(names(&a.local), expected);
    assert_eq!(names(&b.local), expected);
    assert_eq!(names(&server.stored(lowest)), expected);
    assert!(server.history(lowest) == canonical_history, "a sync with identical records added a revision");
    assert_eq!(server.history(duplicate).len(), 1);
    assert_eq!(server.state.lock().unwrap().gists.len(), 2);
}

#[test]
fn missing_cached_gist_falls_back_to_paginated_discovery() {
    let server = Server::start();
    let (mut a, mut b) = (Computer::default(), Computer::default());
    a.add("a", "A's session", now());
    a.sync(&server).unwrap();
    b.sync(&server).unwrap();
    let removed = a.id().to_owned();
    server.state.lock().unwrap().gists.remove(&removed).unwrap();
    a.add("replacement", "Replacement gist data", now());
    a.sync(&server).unwrap();
    assert_ne!(removed, a.id());
    {
        let mut state = server.state.lock().unwrap();
        for _ in 0..100 {
            state.create("Unrelated gist".into(), false, "unrelated".into());
        }
    }
    server.requests();
    b.sync(&server).unwrap();
    assert_eq!(b.id(), a.id());
    assert_eq!(b.local, a.local);
    assert_eq!(server.stored(a.id()), a.local);
    assert_eq!(server.history(a.id()).len(), 1);
    assert_eq!(server.state.lock().unwrap().gists.len(), 101);
    assert_eq!(
        server.requests(),
        [
            format!("GET /gists/{removed}"),
            format!("GET {LIST}"),
            "GET /gists?per_page=100&page=2".into(),
            format!("GET /gists/{}", a.id())
        ]
    );
}

#[test]
fn http_errors_stop_sync_with_the_correct_messages() {
    let server = Server::start();
    let mut pc = Computer::default();
    let faults: &[(u16, &[Header], &str)] = &[
        (403, &[("x-ratelimit-remaining", "0")], "GitHub is limiting requests. Try again in a few minutes."),
        (403, &[], "GitHub refused access to gists. Sign in again and allow gist access."),
        (500, &[], "GitHub could not complete the request. Try again later."),
    ];
    for &(status, headers, message) in faults {
        server.fail("GET", LIST, status, headers);
        assert_eq!(pc.sync(&server).unwrap_err(), message);
        assert!(server.state.lock().unwrap().gists.is_empty());
        assert!(pc.gist_id.is_none());
        assert_eq!(server.requests(), [format!("GET {LIST}")]);
    }

    pc.sync(&server).unwrap();
    let id = pc.id().to_owned();
    let path = format!("/gists/{id}");
    let history = server.history(&id);
    server.requests();
    for &(status, headers, message) in faults {
        server.fail("GET", &path, status, headers);
        assert_eq!(pc.sync(&server).unwrap_err(), message);
        assert_eq!(pc.id(), id);
        assert_eq!(server.history(&id), history);
        assert_eq!(server.state.lock().unwrap().gists.len(), 1);
        assert_eq!(server.requests(), [format!("GET {path}")]);
    }
}

#[test]
fn rejected_create_and_patch_do_not_store_a_revision() {
    let server = Server::start();
    let mut pc = Computer::default();
    let message = "GitHub could not complete the request. Try again later.";
    pc.add("original", "Original", now());
    server.fail("POST", "/gists", 422, &[]);
    assert_eq!(pc.sync(&server).unwrap_err(), message);
    assert_eq!(server.requests().last().unwrap(), "POST /gists");
    assert!(server.state.lock().unwrap().gists.is_empty());
    assert!(pc.gist_id.is_none());

    pc.sync(&server).unwrap();
    let id = pc.id().to_owned();
    let initial = server.history(&id);
    let path = format!("/gists/{id}");
    pc.add("pending", "Pending", now());
    server.requests();
    server.fail("PATCH", &path, 422, &[]);
    assert_eq!(pc.sync(&server).unwrap_err(), message);
    assert_eq!(server.requests().last().unwrap(), &format!("PATCH {path}"));
    assert_eq!(server.history(&id), initial);
    assert_eq!(pc.local.sessions.len(), 2);
}

#[test]
fn truncated_files_are_fetched_from_the_raw_url() {
    let server = Server::start();
    let (mut a, mut b) = (Computer::default(), Computer::default());
    a.add("large", "Large payload", now());
    a.local.other.insert("extension".into(), json!("x".repeat(TRUNCATE_AT / 2)));
    a.sync(&server).unwrap();
    let history = server.history(a.id());
    assert_eq!(history.len(), 1);
    assert!(history[0].content.len() > TRUNCATE_AT);
    server.requests();

    b.sync(&server).unwrap();
    let id = a.id();
    assert_eq!(b.id(), id);
    let sha = &history[0].sha;
    assert_eq!(
        server.requests(),
        [format!("GET {LIST}"), format!("GET /gists/{id}"), format!("GET /raw/{id}/{sha}/{FILE}")]
    );
    assert_eq!(b.local, a.local);
    assert_eq!(server.stored(id), b.local);
    assert_eq!(server.history(id), history);
}

#[test]
fn wrong_passphrase_does_not_write() {
    let server = Server::start();
    let (mut a, mut b) = (Computer::default(), Computer::default());
    a.add("a", "A's session", now());
    a.sync(&server).unwrap();
    let id = a.id();
    let history = server.history(id);
    server.requests();
    b.add("b", "B's session", now());
    assert_eq!(
        b.sync_with_passphrase(&server, "wrong phrase").unwrap_err(),
        "the sync passphrase does not match the one used before, or the sync file was changed"
    );
    assert_eq!(server.requests(), [format!("GET {LIST}"), format!("GET /gists/{id}")]);
    assert_eq!(server.state.lock().unwrap().gists.len(), 1);
    assert_eq!(server.history(id), history);
    assert!(b.gist_id.is_none());
    assert_eq!(names(&b.local), BTreeMap::from([("b", "B's session")]));
}
