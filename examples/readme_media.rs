//! Render the README's screenshots and animation frames through the real app UI,
//! talking to fictional lab devices on 127.0.0.1.
//! Run `cargo run --release --locked --example readme_media`; frames go to
//! target/readme-media/, and `scripts/readme-gifs.py` turns them into docs/media/.
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use egui::{Event, Key, Modifiers};
use egui_kittest::{Harness, kittest::Queryable};
use snekkie::{
    profiles::{Profile, ProfileStore},
    settings::{Animations, AppSettings, SettingsStore},
    snippets::{Snippet, SnippetStore},
    ui::{Paths, SnekkieApp},
};

const OUT: &str = "target/readme-media";
const SIZE: [f32; 2] = [1280.0, 800.0];
type App = Harness<'static, SnekkieApp>;

const BRIEF: &str = "Interface              IP-Address      OK? Method Status                Protocol\r\n\
Vlan1                  192.0.2.1       YES NVRAM  up                    up\r\n\
Vlan20                 10.20.0.1       YES NVRAM  up                    up\r\n\
GigabitEthernet1/0/1   198.51.100.1    YES manual up                    up\r\n\
GigabitEthernet1/0/2   unassigned      YES unset  administratively down down\r\n\
GigabitEthernet1/0/3   203.0.113.9     YES manual up                    up\r\n\
GigabitEthernet1/0/4   unassigned      YES unset  down                  down\r\n\
TenGigabitEthernet1/1/1 unassigned     YES unset  down                  down\r\n";

const VTY: &str = "line vty 0 4\r\n access-class 10 in\r\n exec-timeout 10 0\r\n login local\r\n transport input ssh\r\n\
line vty 5 15\r\n transport input none\r\n";

const INT: &str = "interface GigabitEthernet1/0/3\r\n description uplink to dist-sw2\r\n switchport mode trunk\r\n \
switchport trunk allowed vlan 10,20,30\r\n spanning-tree portfast trunk\r\n ip dhcp snooping trust\r\nend\r\n";

/// A fake switch: echoes keystrokes and answers a few show commands.
fn device(stream: TcpStream, name: &'static str) {
    std::thread::spawn(move || {
        let mut s = stream;
        let mut line = Vec::new();
        let mut buf = [0u8; 256];
        let _ = s.write_all(format!("\r\n{name}#").as_bytes());
        while let Ok(n) = s.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b == b'\r' || b == b'\n' {
                    if b == b'\n' && line.is_empty() {
                        continue;
                    }
                    let cmd = String::from_utf8_lossy(&line).trim().to_string();
                    line.clear();
                    let reply = match cmd.as_str() {
                        c if c.starts_with("show ip int") => BRIEF,
                        c if c.contains("vty") => VTY,
                        c if c.starts_with("show run") => INT,
                        _ => "",
                    };
                    let _ = s.write_all(b"\r\n");
                    for row in reply.split_inclusive("\n") {
                        let _ = s.write_all(row.as_bytes());
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    let _ = s.write_all(format!("{name}#").as_bytes());
                } else if b == 0x7f || b == 8 {
                    line.pop();
                    let _ = s.write_all(b"\x08 \x08");
                } else {
                    line.push(b);
                    let _ = s.write_all(&[b]);
                }
            }
        }
    });
}

fn lab(name: &'static str, folder: &str) -> (Profile, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = Profile {
        name: name.into(),
        kind: "raw".into(),
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        device_syntax: "cisco_ios".into(),
        folder: folder.into(),
        ..Default::default()
    };
    (profile, listener)
}

fn saved(name: &str, host: &str, folder: &str, favorite: bool) -> Profile {
    Profile {
        name: name.into(),
        kind: "ssh".into(),
        host: host.into(),
        port: 22,
        username: "netops".into(),
        device_syntax: "cisco_ios".into(),
        folder: folder.into(),
        favorite,
        ..Default::default()
    }
}

fn app(dir: &tempfile::TempDir, settings: AppSettings, profiles: &[Profile]) -> App {
    app_sized(dir, settings, profiles, SIZE)
}

fn app_sized(dir: &tempfile::TempDir, settings: AppSettings, profiles: &[Profile], size: [f32; 2]) -> App {
    let paths = Paths { sessions: dir.path().join("sessions.json"), settings: dir.path().join("settings.json") };
    SettingsStore::new(paths.settings.clone()).save(&AppSettings { check_for_updates: false, ..settings }).unwrap();
    let mut store = ProfileStore::open(paths.sessions.clone());
    for p in profiles {
        store.put(p.clone()).unwrap();
    }
    let mut snippets = SnippetStore::open(paths.sessions.with_file_name("snippets.json"));
    for (name, template) in [
        ("Interfaces", "show ip interface brief"),
        ("Running config", "show running-config interface {{interface}}"),
        ("Save config", "copy running-config startup-config"),
    ] {
        snippets
            .put(Snippet {
                id: 0,
                name: name.into(),
                group: "Cisco".into(),
                template: template.into(),
                pinned: true,
                ..Default::default()
            })
            .unwrap();
    }
    let mut app = Harness::builder()
        .with_size(size)
        .with_step_dt(1.0 / 30.0)
        .build_eframe(move |_| SnekkieApp::with_port_lister(paths, Vec::new));
    app.run_ok();
    app
}

fn open(app: &mut App, (profile, listener): (Profile, TcpListener)) {
    let ctx = app.ctx.clone();
    let name: &'static str = Box::leak(profile.name.clone().into_boxed_str());
    app.state_mut().open_session(&ctx, profile);
    device(listener.accept().unwrap().0, name);
    wait(app, |a| screen(a).trim_end().ends_with('#'));
}

fn screen(app: &App) -> String {
    app.state().active_screen_text().unwrap_or_default()
}

fn wait(app: &mut App, mut done: impl FnMut(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(app) {
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(10));
        app.step();
    }
    app.run_ok();
}

fn shot(app: &mut App, name: &str) {
    app.render().unwrap().save(format!("{OUT}/{name}.png")).unwrap();
}

/// Records frames at 30 fps into target/readme-media/<clip>/NNNN.png.
struct Clip {
    dir: String,
    n: usize,
}

impl Clip {
    fn new(name: &str) -> Clip {
        let dir = format!("{OUT}/{name}");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Clip { dir, n: 0 }
    }
    fn frame(&mut self, app: &mut App) {
        app.step();
        app.render().unwrap().save(format!("{}/{:04}.png", self.dir, self.n)).unwrap();
        self.n += 1;
    }
    fn hold(&mut self, app: &mut App, frames: usize) {
        for _ in 0..frames {
            std::thread::sleep(Duration::from_millis(8));
            self.frame(app);
        }
    }
    /// Type like a person: one character every three frames.
    fn type_text(&mut self, app: &mut App, text: &str) {
        for c in text.chars() {
            app.event(Event::Text(c.to_string()));
            self.hold(app, 3);
        }
    }
    fn enter(&mut self, app: &mut App) {
        app.key_press(Key::Enter);
        self.hold(app, 1);
    }
}

fn main() {
    std::fs::create_dir_all(OUT).unwrap();
    let dir = tempfile::tempdir().unwrap();
    snekkie::transport::ssh::use_known_hosts_for_tests(dir.path().join("known_hosts"));
    let library = vec![
        saved("core-sw1", "10.0.0.1", "HQ/Core", true),
        saved("core-sw2", "10.0.0.2", "HQ/Core", false),
        saved("dist-sw1", "10.0.10.1", "HQ/Distribution", false),
        saved("edge-fw1", "203.0.113.1", "HQ", true),
        saved("branch-rtr1", "10.50.0.1", "Branches", false),
        saved("branch-sw1", "10.50.0.2", "Branches", false),
    ];
    // Optional scene name: main, split, themes or animations.
    let only = std::env::args().nth(1);
    let want = |scene: &str| only.as_deref().is_none_or(|o| o == scene);

    // 1. Hero and typing clip: highlighted output, folders, button bar.
    let bar = AppSettings { button_bar: true, ..Default::default() };
    if want("main") {
        let mut a = app(&dir, bar.clone(), &library);
        open(&mut a, lab("core-sw1", "HQ/Core"));
        let mut clip = Clip::new("typing");
        clip.hold(&mut a, 10);
        clip.type_text(&mut a, "show ip interface brief");
        clip.enter(&mut a);
        clip.hold(&mut a, 20);
        clip.type_text(&mut a, "show running-config interface gi1/0/3");
        clip.enter(&mut a);
        clip.hold(&mut a, 60);
        shot(&mut a, "hero");

        // 2. Find in output.
        let mut clip = Clip::new("find");
        clip.hold(&mut a, 6);
        a.key_press_modifiers(Modifiers { ctrl: true, command: true, ..Modifiers::NONE }, Key::F);
        clip.hold(&mut a, 6);
        clip.type_text(&mut a, "trunk");
        clip.hold(&mut a, 60);
        a.key_press(Key::Escape);
        a.run_ok();

        // 3. Paste review.
        let ctx = a.ctx.clone();
        a.state_mut().paste_clipboard_text(
            &ctx,
            "interface GigabitEthernet1/0/4\ndescription printer-floor2\nswitchport access vlan 20\nno shutdown\nend",
        );
        a.run_ok();
        shot(&mut a, "paste-review");
    }

    // 4. Split view: four devices, two across and two down.
    if want("split") {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app_sized(&dir, AppSettings::default(), &[], [1600.0, 900.0]);
        a.key_press_modifiers(Modifiers { ctrl: true, command: true, ..Modifiers::NONE }, Key::B);
        a.run_ok();
        for (name, folder) in [("core-sw1", "HQ/Core"), ("core-sw2", "HQ/Core"), ("dist-sw1", "HQ"), ("edge-fw1", "HQ")]
        {
            open(&mut a, lab(name, folder));
            a.event(Event::Text(
                if name.starts_with("dist") { "show run | section line vty" } else { "show ip int brief" }.into(),
            ));
            a.key_press(Key::Enter);
            wait(&mut a, |a| screen(a).matches('#').count() >= 2 && screen(a).trim_end().ends_with('#'));
        }
        a.get_by_label("core-sw1").click();
        a.run_ok();
        let to = edge(&a, 0, 0.95, 0.5);
        drag_tab(&mut a, "core-sw2", to);
        let to = edge(&a, 0, 0.5, 0.95);
        drag_tab(&mut a, "dist-sw1", to);
        let to = edge(&a, 2, 0.5, 0.95);
        drag_tab(&mut a, "edge-fw1", to);
        println!("split: {:?}", a.state().split_titles());
        shot(&mut a, "split-view");
    }

    // 5. Appearances: the same session in each super theme.
    let themes =
        ["CRT Super", "Amber Super", "E-Ink Super", "Blueprint Super", "Space Super", "Neon Super", "Sonar Super"];
    for theme in themes.into_iter().filter(|_| want("themes")) {
        let dir = tempfile::tempdir().unwrap();
        let mut a = app(&dir, AppSettings { theme: theme.into(), ..bar.clone() }, &library);
        open(&mut a, lab("core-sw1", "HQ/Core"));
        a.event(Event::Text("show ip interface brief".into()));
        a.key_press(Key::Enter);
        wait(&mut a, |a| screen(a).matches('#').count() >= 2);
        for _ in 0..30 {
            a.step();
        }
        shot(&mut a, &format!("theme-{}", theme.to_lowercase().replace(' ', "-")));
    }

    // 6. Animations: typing sparks and fading output in Neon Super, and Space Super's sky.
    for (theme, name) in
        [("Neon Super", "animations"), ("Space Super", "space")].into_iter().filter(|_| want("animations"))
    {
        let dir = tempfile::tempdir().unwrap();
        let settings = AppSettings {
            theme: theme.into(),
            animations: Animations { enabled: true, ..Default::default() },
            ..bar.clone()
        };
        let mut a = app(&dir, settings, &library);
        open(&mut a, lab("core-sw1", "HQ/Core"));
        a.event(Event::PointerMoved(egui::pos2(700.0, 420.0)));
        let mut clip = Clip::new(name);
        clip.hold(&mut a, 10);
        clip.type_text(&mut a, "show ip interface brief");
        clip.enter(&mut a);
        clip.hold(&mut a, 45);
        clip.type_text(&mut a, "show run | section line vty");
        clip.enter(&mut a);
        clip.hold(&mut a, 60);
    }
    println!("done: {OUT}");
}

fn edge(app: &App, index: usize, x: f32, y: f32) -> egui::Pos2 {
    let panes: Vec<_> = app.get_all_by_label("Terminal output").map(|node| node.rect()).collect();
    let pane = panes[index];
    pane.min + egui::vec2(pane.width() * x, pane.height() * y)
}

fn drag_tab(app: &mut App, name: &str, to: egui::Pos2) {
    let from = app.get_by_label(name).rect().center();
    app.hover_at(from);
    app.drag_at(from);
    app.run_ok();
    app.hover_at(from + egui::vec2(0.0, 30.0));
    app.run_ok();
    app.hover_at(to);
    app.run_ok();
    app.drop_at(to);
    app.run_ok();
}
