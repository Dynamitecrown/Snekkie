//! Settings → GitHub sync: device sign-in, the sync passphrase and Sync now.
//! Network work runs on its own thread; the app polls for what it brings.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::{Id, RichText};

use crate::sync::github::{self, DeviceCode, Poll, Tokens};
use crate::sync::{self, Job, Outcome, Payload, secrets};

const MIN_PASSPHRASE: usize = 8;

enum Msg {
    Code(Result<DeviceCode, String>),
    SignedIn(Result<Tokens, String>),
    Synced(Box<Outcome>),
}

/// What the app should do after drawing the window.
pub enum Request {
    None,
    /// Gather this computer's data and hand it to [`SyncWindow::start_sync`].
    Sync,
}

#[derive(Default)]
pub struct SyncWindow {
    pub open: bool,
    tokens: Option<Tokens>,
    pending_token_save: bool,
    gist_id: Option<String>,
    sync_discovered_at: i64,
    has_passphrase: bool,
    code: Option<DeviceCode>,
    passphrase: String,
    repeat: String,
    status: String,
    error: bool,
    working: Option<Receiver<Msg>>,
    cancel: Arc<AtomicBool>,
}

impl SyncWindow {
    pub fn with_gist_id(gist_id: Option<String>, sync_discovered_at: i64) -> Self {
        Self { gist_id, sync_discovered_at, ..Self::default() }
    }

    pub fn gist_id(&self) -> Option<&str> {
        self.gist_id.as_deref()
    }

    pub fn sync_discovered_at(&self) -> i64 {
        self.sync_discovered_at
    }

    pub fn show(&mut self) {
        self.open = true;
        if !self.pending_token_save {
            self.tokens =
                secrets::load(secrets::GITHUB).ok().flatten().and_then(|text| serde_json::from_str(&text).ok());
        }
        self.has_passphrase = secrets::load(secrets::PASSPHRASE).ok().flatten().is_some();
        if !secrets::supported() {
            self.say("Sync sign-in is only available on Windows for now.", true);
        }
    }

    pub fn busy(&self) -> bool {
        self.working.is_some()
    }

    pub(super) fn say(&mut self, text: impl Into<String>, error: bool) {
        self.status = text.into();
        self.error = error;
    }

    fn spawn(&mut self, ctx: &egui::Context, work: impl FnOnce(&dyn Fn(Msg)) + Send + 'static) {
        let (tx, rx) = channel();
        self.working = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            work(&|msg| {
                let _ = tx.send(msg);
                ctx.request_repaint();
            });
        });
    }

    fn sign_in(&mut self, ctx: &egui::Context) {
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        self.say("Asking GitHub for a code…", false);
        self.spawn(ctx, move |send| {
            let code = match github::start_device_flow() {
                Ok(code) => code,
                Err(error) => return send(Msg::Code(Err(error))),
            };
            send(Msg::Code(Ok(code.clone())));
            let deadline = Instant::now() + Duration::from_secs(code.expires_in);
            let mut interval = code.interval;
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_secs(interval));
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                match github::poll_device_flow(&code.device_code) {
                    Poll::Pending => {}
                    Poll::SlowDown(seconds) => interval = seconds.max(interval + 5),
                    Poll::Done(tokens) => return send(Msg::SignedIn(Ok(tokens))),
                    Poll::Failed(error) => return send(Msg::SignedIn(Err(error))),
                }
            }
            send(Msg::SignedIn(Err("The code expired. Start sign-in again.".into())));
        });
    }

    /// Start a sync with this computer's data, if signed in with a passphrase.
    pub fn start_sync(&mut self, ctx: &egui::Context, local: Payload) {
        let Some(tokens) = self.tokens.clone() else { return };
        let passphrase = match secrets::load(secrets::PASSPHRASE) {
            Ok(Some(passphrase)) => passphrase,
            Ok(None) => return self.say("Set the sync passphrase first.", true),
            Err(error) => return self.say(error, true),
        };
        self.say("Syncing…", false);
        let gist_id = self.gist_id.clone();
        let sync_discovered_at = self.sync_discovered_at;
        self.spawn(ctx, move |send| {
            send(Msg::Synced(Box::new(sync::run(Job { tokens, passphrase, local, gist_id, sync_discovered_at }))))
        });
    }

    /// Take what a finished sync brought, to be written to this computer.
    pub fn poll(&mut self) -> Option<(Payload, Payload)> {
        let msg = self.working.as_ref()?.try_recv().ok()?;
        match msg {
            Msg::Code(Ok(code)) => {
                self.say("", false);
                self.code = Some(code);
                return None; // The same thread now waits for the sign-in.
            }
            Msg::Code(Err(error)) => self.say(error, true),
            Msg::SignedIn(Ok(tokens)) => {
                self.code = None;
                match serde_json::to_string(&tokens)
                    .map_err(|e| e.to_string())
                    .and_then(|text| secrets::store(secrets::GITHUB, &text))
                {
                    Ok(()) => {
                        self.tokens = Some(tokens);
                        self.say("Signed in to GitHub.", false);
                    }
                    Err(error) => self.say(error, true),
                }
            }
            Msg::SignedIn(Err(error)) => {
                self.code = None;
                self.say(error, true);
            }
            Msg::Synced(result) => {
                self.working = None;
                return self.finish(*result, |text| secrets::store(secrets::GITHUB, text));
            }
        }
        self.working = None;
        None
    }

    fn finish(
        &mut self,
        outcome: Outcome,
        store: impl FnOnce(&str) -> Result<(), String>,
    ) -> Option<(Payload, Payload)> {
        if let Some(tokens) = outcome.tokens {
            self.tokens = Some(tokens);
            self.pending_token_save = true;
        }
        if self.pending_token_save {
            let saved = serde_json::to_string(&self.tokens).map_err(|e| e.to_string()).and_then(|text| store(&text));
            if let Err(error) = saved {
                let mut message = format!("Could not save the renewed GitHub sign-in: {error}");
                if let Err(problem) = outcome.result {
                    message.push_str(&format!("\nSync failed: {problem}"));
                }
                self.say(message, true);
                return None;
            }
            self.pending_token_save = false;
        }
        match outcome.result {
            Ok((started, merged, gist_id, discovered_at)) => {
                self.gist_id = Some(gist_id);
                if let Some(discovered_at) = discovered_at {
                    self.sync_discovered_at = discovered_at;
                }
                Some((started, merged))
            }
            Err(error) => {
                self.say(format!("Sync failed: {error}"), true);
                None
            }
        }
    }

    fn sign_out(&mut self) {
        let result = secrets::delete(secrets::GITHUB).and_then(|()| secrets::delete(secrets::PASSPHRASE));
        self.tokens = None;
        self.pending_token_save = false;
        self.gist_id = None;
        self.has_passphrase = false;
        match result {
            Ok(()) => self.say("Signed out. Your gist stays on GitHub until you delete it there.", false),
            Err(error) => self.say(error, true),
        }
    }

    fn save_passphrase(&mut self) {
        if self.passphrase.chars().count() < MIN_PASSPHRASE {
            return self.say(format!("Use at least {MIN_PASSPHRASE} characters."), true);
        }
        if self.passphrase != self.repeat {
            return self.say("The two passphrases differ.", true);
        }
        match secrets::store(secrets::PASSPHRASE, &self.passphrase) {
            Ok(()) => {
                self.has_passphrase = true;
                self.passphrase.clear();
                self.repeat.clear();
                self.say("Passphrase saved on this computer.", false);
            }
            Err(error) => self.say(error, true),
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context, offline: bool) -> Request {
        if !self.open {
            return Request::None;
        }
        let mut request = Request::None;
        let mut open = true;
        egui::Window::new("GitHub sync")
            .id(Id::new("sync_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.label(
                    "Keep saved sessions, snippets and app data the same on every computer, \
                     in one secret gist in your own GitHub account. It is encrypted with a \
                     passphrase only you know, so GitHub can't read it.",
                );
                ui.add_space(6.0);
                if offline {
                    ui.label(RichText::new("Offline mode is on, so sync is paused.").strong());
                }
                let can_act = !offline && !self.busy() && secrets::supported();
                if let Some(code) = &self.code {
                    ui.label("Enter this code on GitHub:");
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&code.user_code).monospace().size(22.0).strong());
                        if ui.button("Copy").clicked() {
                            ctx.copy_text(code.user_code.clone());
                        }
                    });
                    if ui.button("Open GitHub").clicked() {
                        ctx.open_url(egui::OpenUrl::new_tab(&code.verification_uri));
                    }
                    ui.label("Waiting for you to approve Snekkie there…");
                } else if self.tokens.is_none() {
                    ui.label("Snekkie asks only for access to your gists.");
                    if ui.add_enabled(can_act, egui::Button::new("Sign in with GitHub")).clicked() {
                        self.sign_in(ctx);
                    }
                } else {
                    ui.label("Signed in to GitHub.");
                    if !self.has_passphrase {
                        ui.add_space(4.0);
                        ui.label(
                            "Choose a sync passphrase. Use the same one on every computer; \
                             it can't be recovered if you forget it.",
                        );
                        egui::Grid::new("sync_passphrase").num_columns(2).show(ui, |ui| {
                            ui.label("Passphrase");
                            ui.add(egui::TextEdit::singleline(&mut self.passphrase).password(true));
                            ui.end_row();
                            ui.label("Repeat");
                            ui.add(egui::TextEdit::singleline(&mut self.repeat).password(true));
                            ui.end_row();
                        });
                        if ui.button("Save passphrase").clicked() {
                            self.save_passphrase();
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(can_act && self.has_passphrase, egui::Button::new("Sync now")).clicked() {
                            request = Request::Sync;
                        }
                        if ui.add_enabled(!self.busy(), egui::Button::new("Sign out")).clicked() {
                            self.sign_out();
                        }
                    });
                }
                if !self.status.is_empty() {
                    ui.add_space(4.0);
                    let text = RichText::new(&self.status);
                    ui.label(if self.error { text.color(ui.visuals().error_fg_color) } else { text });
                }
            });
        if !open {
            self.open = false;
            if self.code.take().is_some() {
                self.cancel.store(true, Ordering::Relaxed);
                self.working = None;
            }
        }
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_window_replaces_its_cached_id_only_on_success() {
        let mut window = SyncWindow::with_gist_id(Some("previous".into()), 0);
        let failed = Outcome { tokens: None, result: Err("gist read failed".into()) };
        assert!(window.finish(failed, |_| panic!("no token changed")).is_none());
        assert_eq!(window.gist_id(), Some("previous"));
        let synced =
            Outcome { tokens: None, result: Ok((Payload::default(), Payload::default(), "chosen".into(), Some(42))) };
        assert!(window.finish(synced, |_| panic!("no token changed")).is_some());
        assert_eq!(window.gist_id(), Some("chosen"));
        assert_eq!(window.sync_discovered_at, 42);
    }

    #[test]
    fn failed_token_storage_is_reported_and_retried() {
        let tokens = Tokens { access: "renewed".into(), refresh: "renewed refresh".into(), expires_at: 42 };
        let mut window = SyncWindow::default();
        let failed = Outcome { tokens: Some(tokens.clone()), result: Err("gist read failed".into()) };
        assert!(window.finish(failed, |_| Err("storage failed".into())).is_none());
        assert!(window.error && window.status.contains("storage failed") && window.status.contains("gist read failed"));
        assert_eq!(window.tokens, Some(tokens.clone()));
        let next = Outcome { tokens: None, result: Ok((Payload::default(), Payload::default(), "gist".into(), None)) };
        let mut stored = None;
        assert!(
            window
                .finish(next, |text| {
                    stored = Some(serde_json::from_str::<Tokens>(text).unwrap());
                    Ok(())
                })
                .is_some()
        );
        assert_eq!(stored, Some(tokens));
        assert!(!window.pending_token_save);
    }
}
