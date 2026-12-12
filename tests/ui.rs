//! Drives the real app headlessly (no window, no GPU) with fake serial
//! ports, and checks what the user would see.

use egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use snekkie::profiles::Kind;
use snekkie::transport::serial::PortInfo;
use snekkie::ui::{Paths, SnekkieApp};

fn two_cables() -> Vec<PortInfo> {
    ["COM3:A10K3X", "COM10:B77Q2Z"]
        .iter()
        .map(|spec| {
            let (device, serial) = spec.split_once(':').unwrap();
            PortInfo {
                device: device.into(),
                description: format!("USB Serial Port ({device})"),
                serial_number: serial.into(),
                ..PortInfo::default()
            }
        })
        .collect()
}

fn harness(dir: &tempfile::TempDir) -> Harness<'static, SnekkieApp> {
    harness_sized(dir, [1000.0, 640.0])
}

fn app_modifiers(shift: bool) -> egui::Modifiers {
    egui::Modifiers {
        ctrl: !cfg!(target_os = "macos"),
        mac_cmd: cfg!(target_os = "macos"),
        command: true,
        shift,
        ..egui::Modifiers::NONE
    }
}

fn harness_sized(dir: &tempfile::TempDir, size: [f32; 2]) -> Harness<'static, SnekkieApp> {
    let paths = Paths { sessions: dir.path().join("sessions.json"), settings: dir.path().join("settings.json") };
    let mut harness = Harness::builder().with_size(size).build_eframe(move |_cc| {
        let mut app = SnekkieApp::with_port_lister(paths, two_cables);
        // General UI tests use the network form; startup detection has its
        // own coverage with zero, one and several detected ports.
        app.set_form_kind(Kind::Ssh);
        app
    });
    harness.run_ok();
    harness
}

fn sidebar_width(harness: &Harness<'_, SnekkieApp>) -> f32 {
    egui::containers::panel::PanelState::load(&harness.ctx, egui::Id::new("sidebar")).unwrap().size().x
}

#[test]
fn starts_empty() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness(&dir);
    harness.get_by_label("Connect");
    harness.get_by_label_contains("No session open.");
    assert!(harness.state().tab_titles().is_empty());
}

fn assert_hover_background_precedes_text(app: &Harness<'_, SnekkieApp>, label: &str, rect: egui::Rect) {
    fn flatten<'a>(shape: &'a egui::Shape, out: &mut Vec<&'a egui::Shape>) {
        if let egui::Shape::Vec(shapes) = shape {
            for shape in shapes {
                flatten(shape, out);
            }
        } else {
            out.push(shape);
        }
    }
    let mut shapes = Vec::new();
    for shape in &app.output().shapes {
        flatten(&shape.shape, &mut shapes);
    }
    let fill = app.ctx.global_style().visuals.widgets.hovered.weak_bg_fill;
    let background = shapes.iter().rposition(|shape| matches!(shape,
        egui::Shape::Rect(background) if background.fill == fill && background.rect.contains_rect(rect.shrink(1.0))
    )).expect("hover background was not drawn");
    let text = shapes
        .iter()
        .rposition(|shape| {
            matches!(shape,
                egui::Shape::Text(text) if text.galley.text() == label
                    && text.galley.rect.translate(text.pos.to_vec2()).intersects(rect)
            )
        })
        .expect("hovered tab label was not drawn");
    assert!(background < text, "{label}: opaque hover fill covers its label");
}

#[test]
fn every_preferences_tab_keeps_its_text_above_the_hover_fill() {
    use snekkie::settings::{AppSettings, SettingsStore, THEMES};
    for (theme, _) in THEMES {
        for size in [[1000.0, 640.0], [520.0, 320.0]] {
            let dir = tempfile::tempdir().unwrap();
            SettingsStore::new(dir.path().join("settings.json"))
                .save(&AppSettings { theme: theme.into(), check_for_updates: false, ..Default::default() })
                .unwrap();
            let mut app = harness_sized(&dir, size);
            open_preferences(&mut app);
            for label in ["Terminal", "Input & paste", "Network", "Highlighting", "Animations", "Appearance"] {
                if label == "Appearance" {
                    show_page(&mut app, "Terminal");
                }
                app.get_all_by_role_and_label(Role::Button, label).next_back().unwrap().hover();
                app.run_ok();
                let rect = app.get_all_by_role_and_label(Role::Button, label).next_back().unwrap().rect();
                assert_hover_background_precedes_text(&app, label, rect);
            }
        }
    }
}

#[test]
fn inactive_connection_tab_keeps_its_text_above_the_hover_fill() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let _first = open_raw_tab(&mut app, "First connection");
    let _second = open_raw_tab(&mut app, "Second connection");
    app.get_by_label("First connection").hover();
    app.run_ok();
    assert_hover_background_precedes_text(&app, "First connection", app.get_by_label("First connection").rect());
    assert_eq!(app.state().active_title().as_deref(), Some("Second connection"));
}

#[test]
fn empty_workspace_action_opens_the_connection_form_with_the_sidebar_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness_sized(&dir, [520.0, 320.0]);
    for label in ["Workspace", "SSH, SFTP, serial, Telnet or TCP.", "New connection"] {
        assert!(app.ctx.content_rect().contains_rect(app.get_by_label(label).rect()), "{label}");
    }
    app.get_by_label("Hide sessions").click();
    app.run_ok();
    app.get_by_label("Snekkie");
    let action = app.get_by_label("New connection");
    assert!(app.ctx.content_rect().contains_rect(action.rect()));
    assert!(app.ctx.content_rect().contains_rect(app.get_by_label("SSH, SFTP, serial, Telnet or TCP.").rect()));
    action.click();
    app.run_ok();
    app.get_by_label("Hide sessions");
    app.get_by_label("Host");
    assert!(app.state().tab_titles().is_empty());
}

#[test]
fn startup_uses_serial_when_ports_are_detected_and_ssh_otherwise() {
    fn one_cable() -> Vec<PortInfo> {
        two_cables().into_iter().take(1).collect()
    }
    type PortLister = fn() -> Vec<PortInfo>;
    let cases: [(PortLister, Kind, &str); 3] =
        [(Vec::new, Kind::Ssh, ""), (one_cable, Kind::Serial, "COM3"), (two_cables, Kind::Serial, "")];
    for (list_ports, expected, device) in cases {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths { sessions: dir.path().join("sessions.json"), settings: dir.path().join("settings.json") };
        let mut app = Harness::builder()
            .with_size([1000.0, 640.0])
            .build_eframe(move |_| SnekkieApp::with_port_lister(paths, list_ports));
        app.run_ok();
        assert_eq!(app.state_mut().sidebar_draft().kind(), expected);
        assert_eq!(app.state_mut().sidebar_draft().device, device);
        app.get_by_value(expected.label());
        if expected == Kind::Serial {
            app.get_by_label("Speed");
            // Detecting hardware must not override a user's later choice.
            app.state_mut().set_form_kind(Kind::Ssh);
            app.run_ok();
            app.get_by_value("SSH");
        } else {
            app.get_by_label("Username");
        }
        assert!(app.state().tab_titles().is_empty());
        app.key_press_modifiers(app_modifiers(true), egui::Key::N);
        app.run_ok();
        assert_eq!(app.state_mut().sidebar_draft().kind(), Kind::Ssh, "detection applies only at startup");
    }
}

fn seed_snippet(dir: &tempfile::TempDir, name: &str, template: &str) -> u64 {
    let mut store = snekkie::snippets::SnippetStore::open(dir.path().join("snippets.json"));
    store
        .put(snekkie::snippets::Snippet {
            name: name.into(),
            group: "Cisco IOS".into(),
            template: template.into(),
            ..Default::default()
        })
        .unwrap()
}

fn open_snippets(app: &mut Harness<'static, SnekkieApp>) {
    app.key_press_modifiers(app_modifiers(true), egui::Key::S);
    app.run_ok();
    app.get_by_label("Command snippets");
}

fn set_snippet_text(app: &mut Harness<'static, SnekkieApp>, label: &str, value: &str) {
    let role =
        if matches!(label, "Draft commands" | "Command template") { Role::MultilineTextInput } else { Role::TextInput };
    app.get_by_role_and_label(role, label).scroll_to_me();
    app.run_ok();
    app.get_by_role_and_label(role, label).focus();
    app.run_ok();
    app.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    app.event(egui::Event::Text(value.into()));
    app.run_ok();
}

#[test]
fn snippets_review_insert_edit_and_cancel_send_nothing_and_values_never_persist() {
    let dir = tempfile::tempdir().unwrap();
    seed_snippet(&dir, "Interface status", "show interface {{interface}}\nshow vlan {{vlan}}");
    let original = std::fs::read(dir.path().join("snippets.json")).unwrap();
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "core");
    app.get_by_label("Terminal output").click();
    app.run_ok();
    open_snippets(&mut app);
    app.get_by_label("Interface status").click();
    app.run_ok();
    app.get_by_label("Use snippet").click();
    app.run_ok();
    app.get_by_label_contains("Destination: core");
    app.get_by_label("Enter a value for: interface, vlan.");
    assert!(app.get_by_label("Send commands").accesskit_node().is_disabled());
    set_snippet_text(&mut app, "Variable: interface", "Gi0/1");
    set_snippet_text(&mut app, "Variable: vlan", "20");
    app.key_press(egui::Key::Enter);
    app.run_ok();
    assert_device_received_nothing(&mut device);
    app.get_by_label("Insert into draft").click();
    app.run_ok();
    assert_eq!(
        app.get_by_role_and_label(Role::MultilineTextInput, "Draft commands").value().as_deref(),
        Some("show interface Gi0/1\nshow vlan 20")
    );
    set_snippet_text(&mut app, "Draft commands", "show version\nshow inventory");
    app.key_press(egui::Key::Enter);
    app.run_ok();
    assert_device_received_nothing(&mut device);
    app.get_by_label("Cancel").click();
    app.run_ok();
    assert_device_received_nothing(&mut device);
    assert_eq!(std::fs::read(dir.path().join("snippets.json")).unwrap(), original);
}

#[test]
fn snippets_send_reviewed_commands_once_with_paste_line_endings() {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    seed_snippet(&dir, "Version", "show version\r\nshow inventory\n");
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "core");
    open_snippets(&mut app);
    app.get_by_label("Version").click();
    app.run_ok();
    app.get_by_label("Use snippet").click();
    app.run_ok();
    app.get_by_label("Send commands").click();
    app.run_ok();
    wait_for_paste(&mut app);
    device.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let expected = b"show version\rshow inventory\r";
    let mut bytes = vec![0; expected.len()];
    device.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, expected);
    assert_device_received_nothing(&mut device);
    assert!(app.query_by_label("Review commands").is_none());
    open_snippets(&mut app);
    app.get_by_label("Version").click();
    app.run_ok();
    app.get_by_label("Use snippet").click();
    app.run_ok();
    app.get_by_label("Insert into draft").click();
    app.run_ok();
    set_snippet_text(&mut app, "Draft commands", "show clock");
    app.get_by_label("Send commands").click();
    app.run_ok();
    let mut bytes = [0; 11];
    device.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"show clock\r");
    assert_device_received_nothing(&mut device);
}

#[test]
fn snippets_library_edits_preserve_identity_and_unrelated_templates_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first = seed_snippet(&dir, "Version", "show version");
    let second = seed_snippet(&dir, "Clock", "show clock");
    let mut app = harness(&dir);
    open_snippets(&mut app);
    app.get_by_label("Version").click();
    app.run_ok();
    app.get_by_label("Edit snippet").click();
    app.run_ok();
    set_snippet_text(&mut app, "Snippet name", "Platform");
    set_snippet_text(&mut app, "Group (optional)", "Juniper");
    set_snippet_text(&mut app, "Command template", "show chassis hardware");
    app.get_by_label("Save snippet").click();
    app.run_ok();
    app.get_by_label("New").click();
    app.run_ok();
    set_snippet_text(&mut app, "Snippet name", "Canceled");
    set_snippet_text(&mut app, "Command template", "show clock");
    app.get_by_label("Cancel").click();
    app.run_ok();
    app.get_by_label("Delete snippet").click();
    app.run_ok();
    app.key_press(egui::Key::Escape);
    app.run_ok();
    app.get_by_label("Platform");
    app.get_by_label("Close").click();
    app.run_ok();
    drop(app);
    let store = snekkie::snippets::SnippetStore::open(dir.path().join("snippets.json"));
    assert!(store.error.is_none());
    assert_eq!(store.snippets.len(), 2);
    assert_eq!(store.get(first).unwrap().name, "Platform");
    assert_eq!(store.get(first).unwrap().group, "Juniper");
    assert_eq!(store.get(second).unwrap().template, "show clock");
    let mut app = harness(&dir);
    open_snippets(&mut app);
    app.get_by_label("Platform").click();
    app.run_ok();
    app.get_by_label("Delete snippet").click();
    app.run_ok();
    app.get_by_label("Yes").click();
    app.run_ok();
    let store = snekkie::snippets::SnippetStore::open(dir.path().join("snippets.json"));
    assert!(store.get(first).is_none());
    assert_eq!(store.get(second).unwrap().template, "show clock");
}

#[test]
fn snippets_import_previews_selection_and_preserves_existing_templates_without_sending() {
    let dir = tempfile::tempdir().unwrap();
    let id = seed_snippet(&dir, "Version", "show version");
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "core");
    open_snippets(&mut app);
    app.state_mut().preview_snippet_import(br#"{"version":1,"snippets":[{"name":"Version","group":"Cisco IOS","template":"show {{command}}"},{"name":"Clock","template":"show clock"},{"name":"Invalid"}]}"#).unwrap();
    app.run_ok();
    app.get_by_label_contains("Skipped entry 3");
    app.get_by_label("General / Clock").click();
    app.run_ok();
    app.get_by_label("Import selected").click();
    app.run_ok();
    assert_device_received_nothing(&mut device);
    let store = snekkie::snippets::SnippetStore::open(dir.path().join("snippets.json"));
    assert_eq!(store.snippets.len(), 2);
    assert_eq!(store.get(id).unwrap().template, "show version");
    assert_eq!(store.snippets[1].name, "Version (Imported 1)");
    app.get_by_label("Export…").click();
    app.run_ok();
    app.get_by_label("Select none").click();
    app.run_ok();
    assert!(app.get_by_label("Export selected…").accesskit_node().is_disabled());
    app.get_by_label("Cancel").click();
    app.run_ok();
    app.key_press(egui::Key::Escape);
    app.run_ok();
    assert_device_received_nothing(&mut device);
}

#[test]
fn snippets_controls_fit_minimum_window_and_closed_destinations_disable_send() {
    let dir = tempfile::tempdir().unwrap();
    seed_snippet(&dir, "Version", "show version");
    let mut app = harness_sized(&dir, [520.0, 320.0]);
    let device = open_raw_tab(&mut app, "core");
    open_snippets(&mut app);
    for label in ["New", "Edit snippet", "Delete snippet", "Use snippet", "Import…", "Export…", "Close"] {
        let rect = app.get_by_label(label).rect();
        assert!(
            rect.min.x >= 0.0 && rect.min.y >= 0.0 && rect.max.x <= 520.0 && rect.max.y <= 320.0,
            "{label}: {rect:?}"
        );
    }
    app.get_by_label("Version").click();
    app.run_ok();
    app.get_by_label("Use snippet").click();
    app.run_ok();
    for label in ["Insert into draft", "Send commands", "Back", "Cancel"] {
        let rect = app.get_by_label(label).rect();
        assert!(
            rect.min.x >= 0.0 && rect.min.y >= 0.0 && rect.max.x <= 520.0 && rect.max.y <= 320.0,
            "{label}: {rect:?}"
        );
    }
    drop(device);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !app.get_by_label("Send commands").accesskit_node().is_disabled() {
        assert!(std::time::Instant::now() < deadline);
        app.run_ok();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.get_by_label_contains("Connection changed or closed");
    app.key_press(egui::Key::Enter);
    app.run_ok();
    assert!(app.get_by_label("Send commands").accesskit_node().is_disabled());
    app.get_by_label("Cancel").click();
    app.run_ok();
}

#[test]
fn super_themes_change_the_whole_app_and_standard_restores_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let _peer = open_raw_tab(&mut harness, "Monitor");
    let original = harness.get_by_label("Terminal output").rect();
    let mut current = "Snekkie Dark";
    for (name, light) in [
        ("E-Ink Super", true),
        ("Blueprint Super", false),
        ("Amber Super", false),
        ("Space Super", false),
        ("Neon Super", false),
        ("Sonar Super", false),
    ] {
        open_preferences(&mut harness);
        choose_theme(&mut harness, current, name);
        harness.get_by_label("Save changes").click();
        harness.run_ok();
        assert_eq!(harness.ctx.global_style().visuals.dark_mode, !light);
        assert!(harness.ctx.global_style().visuals.override_text_color.is_some());
        assert!(harness.get_by_label("Terminal output").rect().width() < original.width());
        current = name;
    }
    open_preferences(&mut harness);
    choose_theme(&mut harness, current, "Snekkie Dark");
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    assert!(harness.ctx.global_style().visuals.override_text_color.is_none());
    assert_eq!(harness.get_by_label("Terminal output").rect(), original);
    assert_eq!(harness.ctx.global_style().visuals.panel_fill.a(), 255, "the Space sky no longer shows through");
}

#[test]
fn space_sky_reacts_to_output_only_with_animations_on_and_leaves_the_text_alone() {
    use snekkie::settings::{Animations, AppSettings, SettingsStore};
    use std::io::Write;
    let output = b"Interface  IP-Address  Status\r\nGi1/0/1    192.0.2.1   up\r\nSwitch#";
    let wave_after_output = |enabled: bool| {
        let dir = tempfile::tempdir().unwrap();
        SettingsStore::new(dir.path().join("settings.json"))
            .save(&AppSettings {
                theme: "Space Super".into(),
                check_for_updates: false,
                animations: Animations { enabled, ..Animations::reduced_motion() },
                ..Default::default()
            })
            .unwrap();
        let mut app = harness(&dir);
        let mut device = open_raw_tab(&mut app, "Sky");
        // The whole app sits on translucent panels, over the sky.
        assert!(app.ctx.global_style().visuals.panel_fill.a() < 255);
        device.write_all(output).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !app.state().active_screen_text().is_some_and(|text| text.contains("192.0.2.1")) {
            assert!(std::time::Instant::now() < deadline, "output never arrived");
            app.step();
        }
        // The screen holds the bytes as sent, whatever the sky is doing.
        let text = app.state().active_screen_text().unwrap();
        assert!(text.contains("Gi1/0/1    192.0.2.1   up"), "{text}");
        for _ in 0..3 {
            app.step();
        }
        // A wave's ring is the only 1.5-point stroked circle in the app.
        let is_ring = |shape: &egui::Shape| matches!(shape, egui::Shape::Circle(c) if c.stroke.width == 1.5);
        app.output().shapes.iter().any(|clipped| is_ring(&clipped.shape))
    };
    assert!(wave_after_output(true), "new text set no wave off");
    assert!(!wave_after_output(false), "the sky moved with animations off");
}

fn wait_for_dialog(harness: &mut Harness<'static, SnekkieApp>, needle: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !harness.state().dialog_texts().iter().any(|s| s.contains(needle)) {
        assert!(std::time::Instant::now() < deadline, "missing dialog {needle}");
        harness.run_ok();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn offline_mode_keeps_local_connections_and_requires_explicit_public_and_dns_approval() {
    use snekkie::settings::{AppSettings, SettingsStore};
    let dir = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(dir.path().join("settings.json"));
    store.save(&AppSettings { offline_mode: true, check_for_updates: false, ..Default::default() }).unwrap();
    let mut harness = harness(&dir);
    let _local = open_raw_tab(&mut harness, "Local");
    assert!(harness.state().dialog_texts().is_empty());
    for kind in ["raw", "telnet", "ssh"] {
        let ctx = harness.ctx.clone();
        harness.state_mut().open_session(
            &ctx,
            snekkie::profiles::Profile {
                name: kind.into(),
                kind: kind.into(),
                host: "192.0.2.1".into(),
                auth: "agent".into(),
                ..Default::default()
            },
        );
        wait_for_dialog(&mut harness, "outside private/local IP ranges");
        harness.key_press(egui::Key::Enter);
        harness.run_ok();
        assert!(
            harness.state().dialog_texts().iter().any(|s| s.contains("outside private/local")),
            "Enter must not approve external traffic"
        );
        harness.get_by_label("Cancel").click();
        harness.run_ok();
    }
    let ctx = harness.ctx.clone();
    harness.state_mut().open_session(
        &ctx,
        snekkie::profiles::Profile { kind: "raw".into(), host: "never-resolve.invalid".into(), ..Default::default() },
    );
    wait_for_dialog(&mut harness, "DNS servers");
    harness.key_press(egui::Key::Escape);
    harness.run_ok();
    harness.get_by_label("Help").click();
    harness.run_ok();
    harness.get_by_label("Check for updates…").click();
    harness.run_ok();
    assert!(harness.state().dialog_texts().iter().any(|s| s.contains("Online updates are disabled")));
    harness.get_by_label("OK").click();
    harness.run_ok();
    open_preferences(&mut harness);
    show_page(&mut harness, "Network");
    harness.get_by_role_and_label(Role::CheckBox, "Offline mode").scroll_to_me();
    harness.run_ok();
    harness.get_by_role_and_label(Role::CheckBox, "Offline mode").click();
    harness.run_ok();
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    assert!(store.load().offline_mode);
    open_preferences(&mut harness);
    show_page(&mut harness, "Network");
    harness.get_by_role_and_label(Role::CheckBox, "Offline mode").scroll_to_me();
    harness.run_ok();
    harness.get_by_role_and_label(Role::CheckBox, "Offline mode").click();
    harness.run_ok();
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    assert!(!store.load().offline_mode);
    assert!(!store.load().check_for_updates);
}

#[test]
fn enabling_offline_mode_closes_existing_network_sessions_and_new_local_sessions_still_work() {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let mut old = open_raw_tab(&mut harness, "Before privacy change");
    old.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    open_preferences(&mut harness);
    show_page(&mut harness, "Network");
    harness.get_by_role_and_label(Role::CheckBox, "Offline mode").scroll_to_me();
    harness.run_ok();
    harness.get_by_role_and_label(Role::CheckBox, "Offline mode").click();
    harness.run_ok();
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    let saved = snekkie::settings::SettingsStore::new(dir.path().join("settings.json")).load();
    assert!(saved.offline_mode);
    assert!(!saved.check_for_updates);
    let mut discarded = Vec::new();
    old.read_to_end(&mut discarded).unwrap();
    let _local = open_raw_tab(&mut harness, "After privacy change");
    assert!(harness.state().dialog_texts().is_empty());
}

#[test]
fn creative_animation_choices_are_selectable_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    show_page(&mut harness, "Animations");
    harness.get_by_role_and_label(Role::CheckBox, "Animations").click();
    harness.run_ok();
    for (old, new) in [
        ("Sparks", "Explosion"),
        ("Explosion", "Lasers"),
        ("Lasers", "Lightning"),
        ("Lightning", "Portal"),
        ("Pop", "Stamp"),
    ] {
        harness.get_by_value(old).click();
        harness.run_ok();
        harness.get_by_label(new).scroll_to_me();
        harness.run_ok();
        harness.get_by_label(new).click();
        harness.run_ok();
    }
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    let saved = snekkie::settings::SettingsStore::new(dir.path().join("settings.json")).load();
    assert!(saved.animations.enabled);
    assert_eq!(saved.animations.keystroke_burst, snekkie::settings::KeystrokeBurst::Portal);
    assert_eq!(saved.animations.typed_text, snekkie::settings::TypedText::Stamp);
}

#[test]
fn newer_animation_choices_are_selectable_and_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    show_page(&mut harness, "Animations");
    harness.get_by_role_and_label(Role::CheckBox, "Animations").click();
    harness.run_ok();
    for (old, new) in [("Sparks", "Comet"), ("Pop", "Jelly")] {
        harness.get_by_value(old).click();
        harness.run_ok();
        harness.get_by_label(new).scroll_to_me();
        harness.run_ok();
        harness.get_by_label(new).click();
        harness.run_ok();
    }
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    let saved = snekkie::settings::SettingsStore::new(dir.path().join("settings.json")).load();
    assert_eq!(saved.animations.keystroke_burst, snekkie::settings::KeystrokeBurst::Comet);
    assert_eq!(saved.animations.typed_text, snekkie::settings::TypedText::Jelly);
}

#[test]
fn gentle_motion_choices_and_preset_can_be_previewed_cancelled_and_saved() {
    use snekkie::settings::{Animations, NewLines, NewText, SettingsStore};
    let dir = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(dir.path().join("settings.json"));
    let original = store.load();
    let mut app = harness(&dir);
    open_preferences(&mut app);
    show_page(&mut app, "Animations");
    app.get_by_label("Reduce motion").click();
    app.run_ok();
    assert!(animations_ticked(&app));
    app.get_by_value("Steady");
    for (control, choice) in [("New text", "Focus"), ("New lines", "Bookends"), ("New lines", "Outline")] {
        app.get_by_label(control).scroll_to_me();
        app.run_ok();
        app.get_by_label(control).click();
        app.run_ok();
        app.get_by_label(choice).scroll_to_me();
        app.run_ok();
        app.get_by_label(choice).click();
        app.run_ok();
    }
    assert_eq!(store.load(), original);
    app.get_by_label("Cancel").click();
    app.run_ok();
    assert_eq!(store.load(), original);

    open_preferences(&mut app);
    show_page(&mut app, "Animations");
    assert!(!animations_ticked(&app));
    app.get_by_label("Reduce motion").click();
    app.run_ok();
    app.get_by_label("Save changes").click();
    app.run_ok();
    assert_eq!(store.load().animations, Animations::reduced_motion());

    open_preferences(&mut app);
    show_page(&mut app, "Animations");
    for (control, choice) in [("New text", "Focus"), ("New lines", "Bookends")] {
        app.get_by_label(control).click();
        app.run_ok();
        app.get_by_label(choice).click();
        app.run_ok();
    }
    app.get_by_label("Save changes").click();
    app.run_ok();
    let animations = store.load().animations;
    assert_eq!(animations.new_text, NewText::Focus);
    assert_eq!(animations.new_lines, NewLines::Bookends);
}

#[test]
fn new_theme_presets_are_reachable_on_first_open_and_persist_after_restart() {
    use snekkie::settings::{AppSettings, SettingsStore};
    for size in [[1000.0, 640.0], [520.0, 320.0]] {
        for name in ["Frost Light", "Copper Night", "Forest Night"] {
            let dir = tempfile::tempdir().unwrap();
            let store = SettingsStore::new(dir.path().join("settings.json"));
            store.save(&AppSettings { check_for_updates: false, ..Default::default() }).unwrap();
            let mut app = harness_sized(&dir, size);
            open_preferences(&mut app);
            app.get_by_value("Snekkie Dark").click();
            app.run_ok();
            app.get_by_label(name).scroll_to_me();
            app.run_ok();
            app.get_by_label(name).click();
            app.run_ok();
            app.get_by_value(name);
            app.get_by_label("Save changes").click();
            app.run_ok();
            assert_eq!(store.load().theme, name);
            assert_eq!(app.ctx.global_style().visuals.dark_mode, name != "Frost Light");
            let colors = store.load().colors();
            assert_eq!(app.ctx.global_style().visuals.faint_bg_color, colors.bg);
            drop(app);
            let mut restarted = harness_sized(&dir, size);
            open_preferences(&mut restarted);
            restarted.get_by_value(name);
            assert_eq!(restarted.ctx.global_style().visuals.dark_mode, name != "Frost Light");
        }
    }
}

#[test]
fn putty_import_is_selectable_cancelable_and_preserves_existing_profiles() {
    use snekkie::profiles::{Profile, ProfileStore};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.json");
    ProfileStore::open(path.clone())
        .put(Profile { name: "Switch".into(), host: "original".into(), ..Default::default() })
        .unwrap();
    let export = br#"Windows Registry Editor Version 5.00
[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Switch]
"HostName"="192.0.2.1"
"Protocol"="ssh"
"TryAgent"=dword:00000001
[HKEY_CURRENT_USER\Software\SimonTatham\PuTTY\Sessions\Console]
"Protocol"="serial"
"SerialLine"="COM7"
"#;
    let mut harness = harness(&dir);
    harness.get_by_label("Settings").click();
    harness.run_ok();
    harness.get_by_label("Import ⏵").hover();
    harness.run_ok();
    harness.get_by_label("PuTTY sessions…").click();
    harness.run_ok();
    harness.get_by_label("Read Windows PuTTY sessions");
    harness.get_by_label("Open PuTTY .reg export…");
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    harness.state_mut().preview_putty_export(export).unwrap();
    harness.run_ok();
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    assert_eq!(ProfileStore::open(path.clone()).profiles.len(), 1);
    harness.state_mut().preview_putty_export(export).unwrap();
    harness.run_ok();
    harness.get_by_role_and_label(Role::CheckBox, "Console").click();
    harness.run_ok();
    harness.get_by_label("Import selected").click();
    harness.run_ok();
    let imported = ProfileStore::open(path);
    assert_eq!(imported.profiles.len(), 2);
    assert_eq!(imported.get("Switch").unwrap().host, "original");
    assert_eq!(imported.get("Switch (PuTTY 1)").unwrap().host, "192.0.2.1");
    assert_eq!(imported.get("Switch (PuTTY 1)").unwrap().auth, "password");
    assert!(harness.state().tab_titles().is_empty(), "import must not connect");
    drop(harness);
    let restarted = harness_sized(&dir, [1000.0, 640.0]);
    restarted.get_by_label("Switch (PuTTY 1)");
}

#[test]
fn putty_import_keeps_its_actions_visible_in_a_short_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness_sized(&dir, [520.0, 320.0]);
    let mut export = "Windows Registry Editor Version 5.00\n".to_string();
    for i in 0..20 {
        export.push_str(&format!("[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Switch{i}]\n\"HostName\"=\"10.0.0.1\"\n\"Protocol\"=\"ssh\"\n\"ProxyMethod\"=dword:00000001\n"));
    }
    harness.state_mut().preview_putty_export(export.as_bytes()).unwrap();
    harness.run_ok();
    for label in ["Import selected", "Cancel"] {
        let rect = harness.get_by_label(label).rect();
        assert!(rect.top() >= 0.0 && rect.bottom() <= 320.0, "{label}: {rect:?}");
    }
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    assert!(harness.state().dialog_texts().is_empty());
}

fn pick_tab_color(harness: &mut Harness<'static, SnekkieApp>, name: &str, color: &str) {
    harness.get_by_label(name).click_secondary();
    harness.run_ok();
    harness.get_by_label_contains("Tab color").hover();
    harness.run_ok();
    harness.get_by_label(color).click();
    harness.run_ok();
}

fn choose_theme(harness: &mut Harness<'static, SnekkieApp>, current: &str, next: &str) {
    // System font discovery can relayout the centered dialog between the
    // accessibility snapshot and a synthetic click. Re-read its position.
    for _ in 0..3 {
        if harness.query_by_label(next).is_some() {
            break;
        }
        harness.get_by_value(current).click();
        harness.run_ok();
    }
    harness.get_by_label(next).scroll_to_me();
    harness.run_ok();
    harness.get_by_label(next).click();
    harness.run_ok();
}

#[test]
fn tab_colors_follow_their_sessions_when_reordered_reconnected_and_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let first_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let _first = open_raw_tab_on_listener(&mut harness, "first", &first_listener);
    let _second = open_raw_tab(&mut harness, "second");
    pick_tab_color(&mut harness, "first", "Blue");
    pick_tab_color(&mut harness, "second", "Red");
    let colors = harness.state().tab_colors();
    assert!(colors.iter().all(|(_, color)| color.is_some()));
    assert_ne!(colors[0].1, colors[1].1);
    let from = harness.get_by_label("first").rect().center();
    let to = harness.get_by_label("second").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run_ok();
    harness.hover_at(to);
    harness.run_ok();
    harness.drop_at(to);
    harness.run_ok();
    assert_eq!(harness.state().tab_colors(), [colors[1].clone(), colors[0].clone()]);
    harness.get_by_label("first").click_secondary();
    harness.run_ok();
    harness.get_by_label("Reconnect").click();
    harness.run_ok();
    let (mut reconnected, _) = first_listener.accept().unwrap();
    device_prints(&mut harness, &mut reconnected, "first>");
    assert_eq!(harness.state().tab_colors()[1], colors[0]);
    pick_tab_color(&mut harness, "first", "Custom color…");
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    assert_eq!(harness.state().tab_colors()[1], colors[0]);
    pick_tab_color(&mut harness, "first", "Clear tab color");
    assert_eq!(harness.state().tab_colors()[1].1, None);
    assert_eq!(harness.state().tab_colors()[0], colors[1]);
}

#[test]
fn favorites_save_without_connecting_and_survive_restart() {
    use snekkie::profiles::{Profile, ProfileStore};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.json");
    let mut store = ProfileStore::open(path.clone());
    for name in ["Alpha", "Beta"] {
        store.put(Profile { name: name.into(), host: "192.0.2.1".into(), ..Default::default() }).unwrap();
    }
    let mut app = harness(&dir);
    app.get_by_label("Alpha").click();
    app.run_ok();
    app.get_by_label("Edit connection").click();
    app.run_ok();
    app.get_by_label("Favorite Beta").click();
    app.run_ok();
    assert!(ProfileStore::open(path.clone()).get("Beta").unwrap().favorite);
    assert_eq!(app.state_mut().sidebar_draft().name, "Alpha");
    assert!(app.state().tab_titles().is_empty());
    drop(app);
    let mut restarted = harness(&dir);
    restarted.get_by_label("Favorites only").click();
    restarted.run_ok();
    assert!(restarted.query_by_label("Alpha").is_none());
    restarted.get_by_label("Unfavorite Beta").click();
    restarted.run_ok();
    restarted.get_by_label("No matching sessions");
    assert!(!ProfileStore::open(path).get("Beta").unwrap().favorite);
}

/// The filter and favorites controls must not crowd the list or push its
/// buttons out of the default window.
#[test]
fn saved_sessions_and_their_actions_fit_the_default_window() {
    use snekkie::profiles::{Profile, ProfileStore};
    let dir = tempfile::tempdir().unwrap();
    let mut store = ProfileStore::open(dir.path().join("sessions.json"));
    for name in ["Alpha", "Beta", "Gamma", "Delta", "Epsilon", "Zeta"] {
        store.put(Profile { name: name.into(), host: "192.0.2.1".into(), ..Default::default() }).unwrap();
    }
    let mut app = harness(&dir);
    let connect = app.get_by_label("Connect").rect();
    app.get_by_label("Delete").scroll_to_me();
    app.run_ok();
    assert_eq!(app.get_by_label("Connect").rect(), connect, "reaching Delete needed the sidebar to scroll");
    let first = app.get_by_label("Alpha").rect();
    let delete = app.get_by_label("Delete").rect();
    assert!(delete.top() - first.top() >= 3.0 * first.height(), "list too short: {first:?} to {delete:?}");
}

#[test]
fn connect_selected_opens_the_saved_destination_and_leaves_the_form_draft_alone() {
    use snekkie::profiles::{Profile, ProfileStore};
    let dir = tempfile::tempdir().unwrap();
    let saved_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    saved_listener.set_nonblocking(true).unwrap();
    let draft_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    draft_listener.set_nonblocking(true).unwrap();
    ProfileStore::open(dir.path().join("sessions.json"))
        .put(Profile {
            name: "Saved switch".into(),
            kind: "raw".into(),
            host: "127.0.0.1".into(),
            port: saved_listener.local_addr().unwrap().port(),
            ..Default::default()
        })
        .unwrap();
    let mut app = harness(&dir);
    *app.state_mut().sidebar_draft() = Profile {
        name: "Unsaved draft".into(),
        kind: "raw".into(),
        host: "127.0.0.1".into(),
        port: draft_listener.local_addr().unwrap().port(),
        ..Default::default()
    };
    let draft = app.state_mut().sidebar_draft().clone();
    app.run_ok();
    app.get_by_label("Saved switch").click();
    app.run_ok();
    assert!(app.state().tab_titles().is_empty());
    app.get_by_label("Connect selected").click();
    app.run_ok();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let _peer = loop {
        match saved_listener.accept() {
            Ok((peer, _)) => break peer,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(std::time::Instant::now() < deadline, "saved destination never connected");
                app.run_ok();
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => panic!("{error}"),
        }
    };
    assert_eq!(app.state().tab_titles(), ["Saved switch"]);
    assert_eq!(*app.state_mut().sidebar_draft(), draft);
    assert_eq!(draft_listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
}

#[test]
fn compact_sidebar_toggle_expands_output_and_persists_without_losing_the_draft() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness_sized(&dir, [520.0, 320.0]);
    let _peer = open_raw_tab(&mut app, "Lab");
    app.state_mut().sidebar_draft().host = "unfinished.example".into();
    app.run_ok();
    let narrow = app.get_by_label("Terminal output").rect();
    app.get_by_label("Hide sessions").click();
    app.run_ok();
    let wide = app.get_by_label("Terminal output").rect();
    assert!(wide.width() > narrow.width() + 250.0);
    assert_eq!(saved_settings(&dir).unwrap()["show_sidebar"], false);
    app.get_by_label("Show sessions").click();
    app.run_ok();
    assert_eq!(app.state_mut().sidebar_draft().host, "unfinished.example");
    assert_eq!(saved_settings(&dir).unwrap()["show_sidebar"], true);
    app.get_by_label("New session").click();
    app.run_ok();
    assert!(app.query_by_label("Host").is_none());
    for label in ["Filter saved sessions", "Connect selected", "Edit connection", "Delete"] {
        let rect = app.get_by_label(label).rect();
        assert!(rect.bottom() <= 288.0 && rect.top() >= 0.0, "{label}: {rect:?}");
    }
    app.key_press_modifiers(app_modifiers(true), egui::Key::N);
    app.run_ok();
    app.get_by_label("Host");
    assert!(app.state_mut().sidebar_draft().host.is_empty());
}

#[test]
fn tab_status_is_named_and_tooltip_identifies_an_inactive_destination() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut peer = open_raw_tab(&mut app, "Core");
    device_prints(&mut app, &mut peer, "Core#");
    let _other = open_raw_tab(&mut app, "Other");
    app.get_by_label("Core").hover();
    app.run_ok();
    app.get_by_label_contains("— Connected");
    assert!(app.get_all_by_label("Connected").count() >= 1);
    drop(peer);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.state().tab_titles()[0] != "Core (closed)" {
        assert!(std::time::Instant::now() < deadline);
        app.run_ok();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.run_ok();
    app.get_by_label("Disconnected");
    app.get_by_label("Core (closed)").hover();
    app.run_ok();
    app.get_by_label_contains("— Disconnected");
    assert_eq!(app.state().tab_titles()[1], "Other");
}

#[test]
fn collapsed_saved_session_actions_fit_short_windows_in_every_app_appearance() {
    use snekkie::profiles::{Profile, ProfileStore};
    use snekkie::settings::{AppSettings, SettingsStore};
    for theme in ["Snekkie Dark", "Paper Light", "CRT Super", "E-Ink Super"] {
        let dir = tempfile::tempdir().unwrap();
        SettingsStore::new(dir.path().join("settings.json"))
            .save(&AppSettings { theme: theme.into(), check_for_updates: false, ..Default::default() })
            .unwrap();
        ProfileStore::open(dir.path().join("sessions.json"))
            .put(Profile { name: "Saved".into(), host: "192.0.2.10".into(), ..Default::default() })
            .unwrap();
        let mut app = harness_sized(&dir, [520.0, 320.0]);
        let _peer = open_raw_tab(&mut app, "Live");
        app.get_by_label("New session").click();
        app.run_ok();
        let footer_top = app.get_by_label("Private input").rect().top();
        for label in [
            "Saved",
            "Filter saved sessions",
            "Connect selected",
            "Edit connection",
            "Save…",
            "Delete",
            "More profile actions",
        ] {
            let rect = app.get_by_label(label).rect();
            assert!(
                rect.top() >= 30.0 && rect.bottom() < footer_top && rect.left() >= 0.0 && rect.right() < 320.0,
                "{theme}, {label}: {rect:?}, footer at {footer_top}"
            );
        }
    }
}

#[test]
fn sidebar_filter_keys_stay_local_and_hiding_sidebar_restores_terminal_input() {
    use std::{io::Read, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut peer = open_raw_tab(&mut app, "Live");
    peer.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    app.get_by_label("Filter saved sessions").click();
    app.run_ok();
    app.event(egui::Event::Text("192.0.2".into()));
    app.key_press(egui::Key::Enter);
    app.key_press(egui::Key::ArrowDown);
    app.run_ok();
    let error = peer.read(&mut [0; 64]).unwrap_err();
    assert!(matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut));
    app.key_press_modifiers(app_modifiers(false), egui::Key::B);
    app.run_ok();
    app.get_by_label("Terminal output").click();
    app.run_ok();
    app.event(egui::Event::Text("show clock".into()));
    app.run_ok();
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut bytes = [0; 10];
    peer.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"show clock");
}

#[test]
fn profile_colors_persist_and_tab_overrides_target_the_inactive_session() {
    use snekkie::profiles::{Profile, ProfileStore};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.json");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = Profile {
        name: "Saved".into(),
        kind: "raw".into(),
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        tab_color: "#509ce7".into(),
        ..Default::default()
    };
    ProfileStore::open(path.clone()).put(profile.clone()).unwrap();
    let mut app = harness(&dir);
    let ctx = app.ctx.clone();
    app.state_mut().open_session(&ctx, profile);
    let (_saved_peer, _) = listener.accept().unwrap();
    app.run_ok();
    assert_eq!(app.state().tab_colors()[0].1, snekkie::settings::parse_hex("#509ce7"));
    let _other_peer = open_raw_tab(&mut app, "Other");
    app.key_press_modifiers(app_modifiers(false), egui::Key::B);
    app.run_ok();
    pick_tab_color(&mut app, "Saved", "Red");
    let red = app.state().tab_colors()[0].1.unwrap();
    assert_eq!(app.state().tab_colors()[1].1, None);
    assert_eq!(ProfileStore::open(path.clone()).get("Saved").unwrap().tab_color, "#509ce7");
    pick_tab_color(&mut app, "Saved", "Save tab color as profile default");
    assert_eq!(ProfileStore::open(path.clone()).get("Saved").unwrap().tab_color, snekkie::settings::to_hex(red));
    assert_eq!(app.state().tab_colors()[1].1, None);
    pick_tab_color(&mut app, "Saved", "Clear tab color");
    assert_eq!(app.state().tab_colors()[0].1, None);
    pick_tab_color(&mut app, "Saved", "Use profile color");
    assert_eq!(app.state().tab_colors()[0].1, Some(red));
    pick_tab_color(&mut app, "Saved", "Clear tab color");
    pick_tab_color(&mut app, "Saved", "Save tab color as profile default");
    assert_eq!(ProfileStore::open(path).get("Saved").unwrap().tab_color, "");
}

#[test]
fn json_import_previews_selected_final_names_and_cancel_saves_nothing() {
    use snekkie::profiles::{Profile, ProfileStore};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sessions.json");
    ProfileStore::open(path.clone())
        .put(Profile { name: "Alpha".into(), host: "192.0.2.1".into(), ..Default::default() })
        .unwrap();
    let json = br##"{"version":1,"sessions":[
        {"name":"Alpha","kind":"ssh","host":"192.0.2.2","favorite":true,"tab_color":"#abcdef","log_path":"C:/example/startup.sh","log_format":"raw"},
        {"name":"Beta","kind":"telnet","host":"192.0.2.3"},
        {"name":"Bad","kind":"unsupported","host":"192.0.2.4"}
    ]}"##;
    let mut app = harness_sized(&dir, [520.0, 320.0]);
    app.state_mut().preview_profile_import(json).unwrap();
    app.run_ok();
    for label in ["Import selected", "Cancel"] {
        let rect = app.get_by_label(label).rect();
        assert!(rect.top() >= 0.0 && rect.bottom() <= 320.0, "{label}: {rect:?}");
    }
    app.get_by_label("Cancel").click();
    app.run_ok();
    assert_eq!(ProfileStore::open(path.clone()).profiles.len(), 1);
    app.state_mut().preview_profile_import(json).unwrap();
    app.run_ok();
    app.get_by_role_and_label(Role::CheckBox, "Beta").scroll_to_me();
    app.run_ok();
    app.get_by_role_and_label(Role::CheckBox, "Beta").click();
    app.run_ok();
    app.get_by_label("Import selected").click();
    app.run_ok();
    let saved = ProfileStore::open(path);
    assert_eq!(saved.profiles.len(), 2);
    assert_eq!(saved.get("Alpha").unwrap().host, "192.0.2.1");
    let imported = saved.get("Alpha (Imported 1)").unwrap();
    assert_eq!(imported.host, "192.0.2.2");
    assert!(imported.log_path.is_empty());
    assert!(imported.favorite);
    assert_eq!(imported.tab_color, "#abcdef");
    assert!(app.state().tab_titles().is_empty());
}

#[test]
fn logging_status_tracks_open_failure_active_writer_and_remote_close() {
    use snekkie::profiles::Profile;
    use std::{
        io::Write,
        time::{Duration, Instant},
    };
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = Profile {
        name: "Logged".into(),
        kind: "raw".into(),
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        log_path: dir.path().join("device.log").display().to_string(),
        ..Default::default()
    };
    let ctx = app.ctx.clone();
    app.state_mut().open_session(&ctx, profile);
    let (mut peer, _) = listener.accept().unwrap();
    peer.write_all(b"device output\r\n").unwrap();
    app.run_ok();
    app.get_by_label("Logging");
    app.get_by_label("Open log folder");
    drop(peer);
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.query_by_label("Logging off").is_none() {
        assert!(Instant::now() < deadline);
        app.run_ok();
        std::thread::sleep(Duration::from_millis(5));
    }
    app.state_mut().open_session(
        &ctx,
        Profile {
            name: "Failed log".into(),
            kind: "raw".into(),
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            log_path: dir.path().display().to_string(),
            ..Default::default()
        },
    );
    let (_peer, _) = listener.accept().unwrap();
    app.run_ok();
    app.get_by_label("Logging failed");
}

fn open_raw_tab(harness: &mut Harness<'static, SnekkieApp>, name: &str) -> std::net::TcpStream {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    open_raw_tab_on_listener(harness, name, &listener)
}

fn open_raw_tab_on_listener(
    harness: &mut Harness<'static, SnekkieApp>,
    name: &str,
    listener: &std::net::TcpListener,
) -> std::net::TcpStream {
    use std::io::Write;
    use std::time::{Duration, Instant};

    let ctx = harness.ctx.clone();
    harness.state_mut().open_session(
        &ctx,
        snekkie::profiles::Profile {
            name: name.into(),
            kind: "raw".into(),
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            ..Default::default()
        },
    );
    let (mut device, _) = listener.accept().unwrap();
    let prompt = format!("{name}>");
    device.write_all(prompt.as_bytes()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while harness.state().active_screen_text().is_none_or(|text| text.trim() != prompt) {
        assert!(Instant::now() < deadline, "{name} never connected");
        harness.run_ok();
        std::thread::sleep(Duration::from_millis(20));
    }
    harness.run_ok();
    device
}

/// Runs frames until the find bar says `status`.
fn wait_for_search(harness: &mut Harness<'static, SnekkieApp>, status: &str) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while harness.state().active_search_status().as_deref() != Some(status) {
        assert!(
            std::time::Instant::now() < deadline,
            "find bar says {:?}, not {status:?}, looking for {:?}",
            harness.state().active_search_status(),
            harness.query_by_label("Find in terminal").and_then(|field| field.value())
        );
        harness.run_ok();
    }
}

/// Sends output from the device and waits for its last line to show.
fn device_prints(harness: &mut Harness<'static, SnekkieApp>, device: &mut std::net::TcpStream, text: &str) {
    use std::io::Write;
    device.write_all(text.as_bytes()).unwrap();
    let last = text.trim_end().rsplit('\n').next().unwrap().trim().to_string();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while harness.state().active_screen_text().is_none_or(|screen| !screen.contains(&last)) {
        assert!(std::time::Instant::now() < deadline, "{last:?} never arrived");
        harness.run_ok();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    harness.run_ok();
}

fn assert_device_received_nothing(device: &mut std::net::TcpStream) {
    use std::io::Read;
    device.set_read_timeout(Some(std::time::Duration::from_millis(150))).unwrap();
    match device.read(&mut [0; 64]) {
        Err(error) => {
            assert!(matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut))
        }
        Ok(n) => panic!("the device received {n} bytes"),
    }
}

fn wait_for_paste(app: &mut Harness<'static, SnekkieApp>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while app.state().paste_running() {
        assert!(std::time::Instant::now() < deadline);
        app.run_ok();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.run_ok();
}

#[test]
fn multiline_paste_reviews_edits_and_cancels_without_sending_or_retargeting() {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut original = open_raw_tab(&mut app, "Original");
    app.get_by_label("Terminal output").focus();
    app.run_ok();
    app.event(egui::Event::Paste("one\r\ntwo\r\r".into()));
    app.event(egui::Event::Text("must stay local".into()));
    app.run_ok();
    app.get_by_label("Review paste");
    assert_device_received_nothing(&mut original);
    app.get_by_role_and_label(Role::MultilineTextInput, "Paste text").focus();
    app.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    app.event(egui::Event::Text("edited\n\nlast".into()));
    app.run_ok();
    app.get_by_label("Cancel").click();
    app.run_ok();
    assert_device_received_nothing(&mut original);
    let ctx = app.ctx.clone();
    app.state_mut().paste_clipboard_text(&ctx, "edited\n\nlast");
    let mut other = open_raw_tab(&mut app, "Other");
    app.get_by_label("Send paste").click();
    app.run_ok();
    wait_for_paste(&mut app);
    original.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    let mut bytes = [0; 12];
    original.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"edited\r\rlast");
    assert_device_received_nothing(&mut other);
}

#[test]
fn paced_paste_stop_discards_remaining_lines_and_preview_fits_small_window() {
    use snekkie::settings::{AppSettings, SettingsStore};
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    SettingsStore::new(dir.path().join("settings.json"))
        .save(&AppSettings { paste_delay_ms: 5000, ..Default::default() })
        .unwrap();
    let mut app = harness_sized(&dir, [520.0, 320.0]);
    let mut device = open_raw_tab(&mut app, "Lab");
    let ctx = app.ctx.clone();
    app.state_mut().paste_clipboard_text(&ctx, "first\nsecond\nthird\n");
    app.run_ok();
    for label in ["Send paste", "Cancel"] {
        let rect = app.get_by_label(label).rect();
        assert!(rect.bottom() < 320.0 && rect.left() >= 0.0 && rect.right() <= 520.0, "{label}: {rect:?}");
    }
    app.get_by_label("Send paste").click();
    app.run_ok();
    device.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    let mut bytes = [0; 6];
    device.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"first\r");
    app.event(egui::Event::Text("must not interleave".into()));
    app.run_ok();
    app.get_by_label("Stop paste").click();
    app.run_ok();
    assert!(!app.state().paste_running());
    assert_device_received_nothing(&mut device);
    app.get_by_label("Terminal output").click();
    app.run_ok();
    app.event(egui::Event::Paste("single line".into()));
    app.run_ok();
    let mut bytes = [0; 11];
    device.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"single line");
    app.state_mut().paste_clipboard_text(&ctx, "stale\ncommands");
    app.run_ok();
    device.shutdown(std::net::Shutdown::Both).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !app.state().tab_titles().iter().any(|title| title.ends_with("(closed)")) {
        assert!(std::time::Instant::now() < deadline);
        app.run_ok();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.run_ok();
    assert!(app.get_by_label("Send paste").accesskit_node().is_disabled());
    assert!(app.get_by_label("Cancel").rect().bottom() < 320.0);
    app.get_by_label("Cancel").click();
    app.run_ok();
}

#[test]
fn opening_find_keeps_text_in_the_same_frame_off_the_wire() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "fast find");
    device_prints(&mut app, &mut device, "needle\r\nready");
    app.get_by_label("Terminal output").focus();
    app.run_ok();
    app.key_press_modifiers(app_modifiers(false), egui::Key::F);
    app.event(egui::Event::Text("needle".into()));
    app.run_ok();
    assert_device_received_nothing(&mut device);
    assert_eq!(app.get_by_label("Find in terminal").value().as_deref(), Some("needle"));
    wait_for_search(&mut app, "1 of 1");
}

#[test]
fn find_keeps_a_current_result_after_the_terminal_reflows() {
    let dir = tempfile::tempdir().unwrap();
    snekkie::settings::SettingsStore::new(dir.path().join("settings.json"))
        .save(&snekkie::settings::AppSettings {
            theme: "CRT Super".into(),
            check_for_updates: false,
            ..Default::default()
        })
        .unwrap();
    let mut app = harness_sized(&dir, [520.0, 320.0]);
    let mut device = open_raw_tab(&mut app, "reflow");
    device_prints(&mut app, &mut device, "R1#show ip interface brief\r\nGi0/0 192.0.2.1 up up\r\nR1#");
    app.key_press_modifiers(app_modifiers(false), egui::Key::F);
    app.run_ok();
    app.run_ok();
    app.event(egui::Event::Text("192.0.2.1".into()));
    wait_for_search(&mut app, "1 of 1");
    app.key_press_modifiers(app_modifiers(false), egui::Key::B);
    for _ in 0..5 {
        app.run_ok();
    }
    assert_eq!(app.state().active_search_status().as_deref(), Some("1 of 1"));
    app.set_size(egui::vec2(1000.0, 640.0));
    for _ in 0..5 {
        app.run_ok();
    }
    assert_eq!(app.state().active_search_status().as_deref(), Some("1 of 1"));
    assert_device_received_nothing(&mut device);
}

#[test]
fn find_bar_steps_through_history_without_sending_anything_and_escape_restores_typing() {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "core");
    let output: String = (0..80)
        .map(|i| format!("\r\nline {i}{}", if i % 30 == 5 { " interface GigabitEthernet1/0/5" } else { "" }))
        .collect();
    device_prints(&mut app, &mut device, &output);
    assert_eq!(app.state().active_display_offset(), Some(0));

    app.key_press_modifiers(app_modifiers(false), egui::Key::F);
    app.run_ok();
    app.run_ok();
    assert!(app.get_by_label("Find in terminal").is_focused());
    app.event(egui::Event::Text("gigabitethernet1/0/5".into()));
    app.run_ok();
    // Matches on lines 5, 35 and 65; the nearest above the bottom is current.
    wait_for_search(&mut app, "3 of 3");
    app.key_press(egui::Key::Enter);
    wait_for_search(&mut app, "2 of 3");
    let offset = app.state().active_display_offset().unwrap();
    assert!(offset > 0, "jumped back into the history");
    app.key_press(egui::Key::Enter);
    wait_for_search(&mut app, "1 of 3");
    assert!(app.state().active_display_offset().unwrap() > offset);
    // Past the oldest, round to the newest; Shift+Enter comes back down.
    app.key_press(egui::Key::Enter);
    wait_for_search(&mut app, "3 of 3");
    app.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Enter);
    wait_for_search(&mut app, "1 of 3");
    app.get_by_label("Next match").click();
    wait_for_search(&mut app, "2 of 3");
    app.get_by_label("Previous match").click();
    wait_for_search(&mut app, "1 of 3");
    assert_device_received_nothing(&mut device);

    // Escape closes the bar and gives typing back to the terminal.
    app.get_by_label("Find in terminal").click();
    app.run_ok();
    app.key_press(egui::Key::Escape);
    app.run_ok();
    app.run_ok();
    assert_eq!(app.state().active_search_status(), None);
    assert!(app.query_by_label("Find in terminal").is_none());
    assert_device_received_nothing(&mut device);
    app.event(egui::Event::Text("show clock".into()));
    app.run_ok();
    device.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    let mut bytes = [0; 10];
    device.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"show clock");
}

#[test]
fn find_options_errors_and_the_edit_menu() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "edge");
    device_prints(&mut app, &mut device, "\r\nVlan10 up\r\nvlan20 down\r\nVLAN30 up\r\n");

    app.get_by_label("Edit").click();
    app.run_ok();
    app.get_by_label_contains("Find…").click();
    app.run_ok();
    app.run_ok();
    app.event(egui::Event::Text("vlan".into()));
    wait_for_search(&mut app, "3 of 3");
    app.get_by_label("Match case").click();
    wait_for_search(&mut app, "1 of 1");
    app.get_by_label("Match case").click();
    app.get_by_label("Regular expression").click();
    app.run_ok();
    app.get_by_label("Find in terminal").focus();
    app.run_ok();
    app.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    app.event(egui::Event::Text(r"vlan\d+ up$".into()));
    wait_for_search(&mut app, "2 of 2");
    app.event(egui::Event::Text("(".into()));
    app.run_ok();
    app.run_ok();
    let status = app.state().active_search_status().unwrap();
    assert!(status.starts_with("Invalid regex"), "{status}");
    app.key_press(egui::Key::Backspace);
    wait_for_search(&mut app, "2 of 2");
    app.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    app.event(egui::Event::Text("nothing like this".into()));
    wait_for_search(&mut app, "No matches");
    app.get_by_label("Close search").click();
    app.run_ok();
    assert_eq!(app.state().active_search_status(), None);
    assert_device_received_nothing(&mut device);
}

#[test]
fn find_bar_refreshes_after_no_matches_and_after_clearing_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "live");
    app.key_press_modifiers(app_modifiers(false), egui::Key::F);
    app.run_ok();
    app.run_ok();
    app.event(egui::Event::Text("needle".into()));
    wait_for_search(&mut app, "No matches");

    device_prints(&mut app, &mut device, "\r\nneedle\r\nready");
    wait_for_search(&mut app, "1 of 1");
    app.key_press_modifiers(app_modifiers(true), egui::Key::L);
    wait_for_search(&mut app, "No matches");
    device_prints(&mut app, &mut device, "\r\nnew needle\r\nready again");
    wait_for_search(&mut app, "1 of 1");
    assert_device_received_nothing(&mut device);
}

#[test]
fn find_bar_escape_closes_from_controls_and_terminal_without_reaching_the_device() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "escape");
    for focus in ["Match case", "Previous match", "Terminal output"] {
        app.key_press_modifiers(app_modifiers(false), egui::Key::F);
        app.run_ok();
        app.run_ok();
        app.get_by_label(focus).focus();
        app.run_ok();
        app.key_press(egui::Key::Escape);
        app.run_ok();
        app.run_ok();
        assert_eq!(app.state().active_search_status(), None, "Escape with {focus} focused");
        assert!(app.query_by_label("Find in terminal").is_none());
        assert_device_received_nothing(&mut device);
    }
}

#[test]
fn find_queries_and_options_stay_with_each_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut first = open_raw_tab(&mut app, "first");
    device_prints(&mut app, &mut first, "\r\nneedle\r\nready");
    app.key_press_modifiers(app_modifiers(false), egui::Key::F);
    app.run_ok();
    app.run_ok();
    app.event(egui::Event::Text("needle".into()));
    wait_for_search(&mut app, "1 of 1");

    let mut second = open_raw_tab(&mut app, "second");
    device_prints(&mut app, &mut second, "\r\nVLAN10\r\nvlan20\r\nready");
    assert_eq!(app.state().active_search_status(), None);
    app.key_press_modifiers(app_modifiers(false), egui::Key::F);
    app.run_ok();
    app.run_ok();
    app.event(egui::Event::Text("VLAN".into()));
    wait_for_search(&mut app, "2 of 2");
    app.get_by_label("Match case").click();
    wait_for_search(&mut app, "1 of 1");

    for (modifiers, query) in
        [(egui::Modifiers { ctrl: true, shift: true, ..Default::default() }, "needle"), (egui::Modifiers::CTRL, "VLAN")]
    {
        app.key_press_modifiers(modifiers, egui::Key::Tab);
        app.run_ok();
        app.key_press_modifiers(app_modifiers(false), egui::Key::F);
        app.run_ok();
        app.run_ok();
        assert_eq!(app.get_by_label("Find in terminal").value().as_deref(), Some(query));
        wait_for_search(&mut app, "1 of 1");
    }
    assert_device_received_nothing(&mut first);
    assert_device_received_nothing(&mut second);
}

#[test]
fn find_bar_fits_the_minimum_window_with_sidebar_and_keeps_its_match_visible() {
    for theme in ["Snekkie Dark", "CRT Super", "E-Ink Super"] {
        let dir = tempfile::tempdir().unwrap();
        snekkie::settings::SettingsStore::new(dir.path().join("settings.json"))
            .save(&snekkie::settings::AppSettings {
                theme: theme.into(),
                check_for_updates: false,
                ..Default::default()
            })
            .unwrap();
        let mut app = harness_sized(&dir, [520.0, 320.0]);
        let mut device = open_raw_tab(&mut app, "small");
        // Start the IP at column zero: platform fonts can wrap this narrow
        // pane differently, and the visibility check needs it on one row.
        device_prints(&mut app, &mut device, "\r\nR1#show ip interface brief\r\n192.0.2.1 up up\r\nready");
        app.key_press_modifiers(app_modifiers(false), egui::Key::F);
        app.run_ok();
        app.run_ok();
        assert!(
            app.query_by_label("Find in terminal").is_some_and(|field| field.is_focused()),
            "{theme}: terminal {:?}, sidebar width {}",
            app.get_by_label("Terminal output").rect(),
            sidebar_width(&app)
        );
        app.event(egui::Event::Text("192.0.2.1".into()));
        wait_for_search(&mut app, "1 of 1");
        app.run_ok();
        let terminal = app.get_by_label("Terminal output").rect();
        let mut bar = egui::Rect::NOTHING;
        for label in
            ["Find in terminal", "Match case", "Regular expression", "Previous match", "Next match", "Close search"]
        {
            let rect = app.get_by_label(label).rect();
            assert!(app.ctx.content_rect().contains_rect(rect), "{label} does not fit in {theme}");
            bar = bar.union(rect);
        }
        let screen = app.state().active_screen_text().unwrap();
        let row_height = terminal.height() / screen.lines().count() as f32;
        let row = screen.lines().position(|line| line.contains("192.0.2.1")).unwrap() as f32;
        let matched_row = egui::Rect::from_min_max(
            egui::pos2(terminal.left(), terminal.top() + row * row_height),
            egui::pos2(terminal.right(), terminal.top() + (row + 1.0) * row_height),
        );
        assert!(!bar.expand(4.0).intersects(matched_row), "the search bar covers the result in {theme}");
        for option in ["Match case", "Regular expression"] {
            app.get_by_label(option).click();
            app.run_ok();
            assert_eq!(app.get_by_label(option).accesskit_node().toggled(), Some(Toggled::True), "{theme}");
        }
        app.get_by_label("Previous match").click();
        wait_for_search(&mut app, "1 of 1");
        app.get_by_label("Close search").click();
        app.run_ok();
        assert_eq!(app.state().active_search_status(), None);
        assert_device_received_nothing(&mut device);
    }
}

#[test]
fn find_bar_keeps_its_query_but_drops_old_results_after_reconnect_and_reset() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let ctx = app.ctx.clone();
    app.state_mut().open_session(
        &ctx,
        snekkie::profiles::Profile {
            name: "reconnect".into(),
            kind: "raw".into(),
            host: "127.0.0.1".into(),
            port: listener.local_addr().unwrap().port(),
            ..Default::default()
        },
    );
    let (mut old_device, _) = listener.accept().unwrap();
    device_prints(&mut app, &mut old_device, "old needle\r\nready");
    app.key_press_modifiers(app_modifiers(false), egui::Key::F);
    app.run_ok();
    app.run_ok();
    app.event(egui::Event::Text("needle".into()));
    wait_for_search(&mut app, "1 of 1");

    app.key_press_modifiers(app_modifiers(true), egui::Key::R);
    app.run_ok();
    let (mut new_device, _) = listener.accept().unwrap();
    device_prints(&mut app, &mut new_device, "new connection\r\nready after reconnect");
    wait_for_search(&mut app, "No matches");
    assert_eq!(app.get_by_label("Find in terminal").value().as_deref(), Some("needle"));
    device_prints(&mut app, &mut new_device, "\r\nnew needle\r\nready to reset");
    wait_for_search(&mut app, "1 of 1");

    app.get_by_label("Terminal").click();
    app.run_ok();
    app.get_by_label_contains("Reset terminal").click();
    app.run_ok();
    wait_for_search(&mut app, "No matches");
    assert_eq!(app.get_by_label("Find in terminal").value().as_deref(), Some("needle"));
    new_device.write_all(b"needle after reset\r\nready again").unwrap();
    wait_for_search(&mut app, "1 of 1");
    assert_device_received_nothing(&mut new_device);
}

#[test]
fn selected_text_on_one_line_becomes_the_query() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut device = open_raw_tab(&mut app, "dist");
    device_prints(&mut app, &mut device, "\r\nneedle haystack\r\n");
    // Drag across the start of the row that says "needle".
    let terminal = app.get_by_label("Terminal output").rect();
    let row_height = terminal.height() / app.state().active_screen_text().unwrap().lines().count().max(24) as f32;
    let y = terminal.top() + 4.0 + row_height * 1.5;
    let (from, to) = (egui::pos2(terminal.left() + 5.0, y), egui::pos2(terminal.left() + 40.0, y));
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    app.event(egui::Event::PointerMoved(from));
    app.event(button(from, true));
    app.run_ok();
    for step in 1..=5 {
        app.event(egui::Event::PointerMoved(from + (to - from) * step as f32 / 5.0));
        app.run_ok();
    }
    app.event(button(to, false));
    app.run_ok();
    app.key_press_modifiers(app_modifiers(false), egui::Key::F);
    app.run_ok();
    app.run_ok();
    let query = app.get_by_label("Find in terminal").value().unwrap_or_default();
    assert!(query.len() > 1 && "needle haystack".contains(&query), "{query:?}");
    wait_for_search(&mut app, "1 of 1");
    assert_device_received_nothing(&mut device);
}

#[test]
fn terminal_context_menu_keeps_navigation_and_escape_off_the_wire_and_restores_typing() {
    use std::io::Read;
    use std::time::Duration;

    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let mut device = open_raw_tab(&mut harness, "switch");
    device.set_read_timeout(Some(Duration::from_millis(150))).unwrap();
    harness
        .get_by_label("Terminal output")
        .click_button_modifiers(egui::PointerButton::Secondary, egui::Modifiers::CTRL);
    harness.run_ok();
    harness.get_by_label("Copy all");
    harness.key_press(egui::Key::ArrowDown);
    harness.key_press(egui::Key::Escape);
    harness.run_ok();
    assert!(harness.query_by_label("Copy all").is_none());
    let error = device.read(&mut [0; 64]).unwrap_err();
    assert!(matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut));

    harness.event(egui::Event::Text("show run".into()));
    harness.run_ok();
    device.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut bytes = [0; 8];
    device.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"show run");

    // Enter activates the focused Copy all item locally, rather than
    // submitting the command currently being typed on the device.
    harness
        .get_by_label("Terminal output")
        .click_button_modifiers(egui::PointerButton::Secondary, egui::Modifiers::CTRL);
    harness.run_ok();
    harness.key_press(egui::Key::Enter);
    harness.run_ok();
    assert!(harness.query_by_label("Copy all").is_none());
    device.set_read_timeout(Some(Duration::from_millis(150))).unwrap();
    let error = device.read(&mut [0; 64]).unwrap_err();
    assert!(matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut));
    harness.event(egui::Event::Text("x".into()));
    harness.run_ok();
    device.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let mut byte = [0];
    device.read_exact(&mut byte).unwrap();
    assert_eq!(&byte, b"x");
}

#[test]
fn right_click_preference_defaults_to_paste_cancel_discards_and_menu_mode_persists() {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut peer = open_raw_tab(&mut app, "router");
    let label = "Right-click pastes (PuTTY style)";
    open_preferences(&mut app);
    show_page(&mut app, "Input & paste");
    app.get_by_role_and_label(Role::CheckBox, label).scroll_to_me();
    app.run_ok();
    assert_eq!(app.get_by_role_and_label(Role::CheckBox, label).accesskit_node().toggled(), Some(Toggled::True));
    app.get_by_role_and_label(Role::CheckBox, label).click();
    app.run_ok();
    app.get_by_label("Cancel").click();
    app.run_ok();
    open_preferences(&mut app);
    show_page(&mut app, "Input & paste");
    app.get_by_role_and_label(Role::CheckBox, label).scroll_to_me();
    app.run_ok();
    assert_eq!(app.get_by_role_and_label(Role::CheckBox, label).accesskit_node().toggled(), Some(Toggled::True));
    app.get_by_role_and_label(Role::CheckBox, label).click();
    app.run_ok();
    app.get_by_label("Save changes").click();
    app.run_ok();
    assert_eq!(saved_settings(&dir).unwrap()["right_click_paste"], false);
    app.get_by_label("Filter saved sessions").click();
    app.run_ok();
    app.get_by_label("Terminal output").click_secondary();
    app.run_ok();
    app.get_by_label("Copy all");
    assert_device_received_nothing(&mut peer);
    app.key_press(egui::Key::ArrowDown);
    app.key_press(egui::Key::Escape);
    app.run_ok();
    assert_device_received_nothing(&mut peer);
    app.event(egui::Event::Text("x".into()));
    app.run_ok();
    peer.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut byte = [0];
    peer.read_exact(&mut byte).unwrap();
    assert_eq!(&byte, b"x");
    drop(app);
    let mut app = harness(&dir);
    let mut peer = open_raw_tab(&mut app, "restarted");
    app.get_by_label("Terminal output").click_secondary();
    app.run_ok();
    app.get_by_label("Copy all");
    assert_device_received_nothing(&mut peer);
    app.key_press(egui::Key::Escape);
    app.run_ok();
    open_preferences(&mut app);
    show_page(&mut app, "Input & paste");
    app.get_by_role_and_label(Role::CheckBox, label).scroll_to_me();
    app.run_ok();
    assert_eq!(app.get_by_role_and_label(Role::CheckBox, label).accesskit_node().toggled(), Some(Toggled::False));
    app.get_by_role_and_label(Role::CheckBox, label).click();
    app.run_ok();
    app.get_by_label("Save changes").click();
    app.run_ok();
    assert_eq!(saved_settings(&dir).unwrap()["right_click_paste"], true);
}

#[test]
fn new_connections_with_other_tabs_open_do_not_inherit_the_last_saved_session_name() {
    use snekkie::profiles::{Profile, ProfileStore};
    use std::net::TcpListener;

    let dir = tempfile::tempdir().unwrap();
    let first_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let second_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut store = ProfileStore::open(dir.path().join("sessions.json"));
    store
        .put(Profile {
            name: "saved console".into(),
            kind: "raw".into(),
            host: "127.0.0.1".into(),
            port: first_listener.local_addr().unwrap().port(),
            ..Default::default()
        })
        .unwrap();
    let mut harness = harness(&dir);
    let _existing = open_raw_tab(&mut harness, "already open");
    harness.get_by_label("saved console").click();
    harness.run_ok();
    harness.get_by_label("Edit connection").click();
    harness.run_ok();
    harness.get_by_label("Connect").click();
    harness.run_ok();
    let (_first, _) = first_listener.accept().unwrap();
    assert_eq!(harness.state().tab_titles(), ["already open", "saved console"]);

    // The same console server, but a different port and therefore a
    // different console. Its tab must be named for that destination.
    let port = second_listener.local_addr().unwrap().port();
    harness.state_mut().sidebar_draft().port = port;
    harness.run_ok();
    harness.get_by_label("Connect").click();
    harness.run_ok();
    let (_second, _) = second_listener.accept().unwrap();
    assert_eq!(harness.state().tab_titles(), ["already open", "saved console", &format!("127.0.0.1:{port}")]);

    // Saving the edited form associates its new alias with the new
    // destination, without changing earlier tabs or the original profile.
    harness.get_by_label("Save…").click();
    harness.run_ok();
    harness
        .get_all_by_value(&format!("127.0.0.1:{port}"))
        .find(|node| node.accesskit_node().role() == Role::TextInput)
        .unwrap()
        .click();
    harness.run_ok();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.event(egui::Event::Text("second console".into()));
    harness.run_ok();
    harness.get_by_label("OK").click();
    harness.run_ok();
    harness.get_by_label("Connect").click();
    harness.run_ok();
    let (_third, _) = second_listener.accept().unwrap();
    assert_eq!(
        harness.state().tab_titles(),
        ["already open", "saved console", &format!("127.0.0.1:{port}"), "second console"]
    );
    let saved = ProfileStore::open(dir.path().join("sessions.json"));
    assert_eq!(saved.get("saved console").unwrap().port, first_listener.local_addr().unwrap().port());
    assert_eq!(saved.get("second console").unwrap().port, port);

    harness.key_press_modifiers(app_modifiers(true), egui::Key::N);
    harness.run_ok();
    assert_eq!(harness.state_mut().sidebar_draft().name, "New session");
    assert_eq!(harness.state_mut().sidebar_draft().host, "");
    assert!(harness.get_by_label("Edit connection").accesskit_node().is_disabled());
}

#[test]
fn tab_x_closes_a_disconnected_session() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let device = open_raw_tab(&mut harness, "switch");
    drop(device);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while harness.state().tab_titles() != ["switch (closed)"] {
        assert!(std::time::Instant::now() < deadline, "session did not disconnect");
        harness.run_ok();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    harness.run_ok();
    harness.get_by_label("×").click();
    harness.run_ok();
    assert!(harness.state().tab_titles().is_empty(), "the tab's X did not close it");
    assert!(harness.state().dialog_texts().is_empty());
}

#[test]
fn tab_x_confirms_the_correct_session_without_selecting_it() {
    use std::io::Read;

    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let mut first = open_raw_tab(&mut harness, "first");
    let mut second = open_raw_tab(&mut harness, "second");
    harness.get_all_by_label("×").next().unwrap().click();
    harness.run_ok();
    assert_eq!(harness.state().dialog_texts(), ["“first” is still connected. Close it?"]);
    harness.get_by_label("No").click();
    harness.run_ok();
    assert_eq!(harness.state().tab_titles(), ["first", "second"]);
    assert_eq!(harness.state().active_screen_text().unwrap().trim(), "second>");

    harness.get_all_by_label("×").next().unwrap().click();
    harness.run_ok();
    harness.get_by_label("Yes").click();
    harness.run_ok();
    assert_eq!(harness.state().tab_titles(), ["second"]);
    first.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    assert_eq!(first.read(&mut [0; 1]).unwrap(), 0, "the closed session did not hang up");

    harness.get_by_label("×").click();
    harness.run_ok();
    assert_eq!(harness.state().dialog_texts(), ["“second” is still connected. Close it?"]);
    harness.get_by_label("Yes").click();
    harness.run_ok();
    assert!(harness.state().tab_titles().is_empty());
    second.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    assert_eq!(second.read(&mut [0; 1]).unwrap(), 0);
}

#[test]
fn tab_body_still_selects_drags_and_offers_other_close_gestures() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let _first = open_raw_tab(&mut harness, "first");
    let _second = open_raw_tab(&mut harness, "second");
    harness.get_by_label("first").click();
    harness.run_ok();
    assert_eq!(harness.state().active_screen_text().unwrap().trim(), "first>");

    let from = harness.get_by_label("first").rect().center();
    let to = harness.get_by_label("second").rect().center();
    harness.hover_at(from);
    harness.drag_at(from);
    harness.run_ok();
    harness.hover_at(to);
    harness.run_ok();
    harness.drop_at(to);
    harness.run_ok();
    assert_eq!(harness.state().tab_titles(), ["second", "first"]);
    assert_eq!(harness.state().active_screen_text().unwrap().trim(), "first>");

    harness.get_by_label("second").click_secondary();
    harness.run_ok();
    harness.get_by_label("Close").click();
    harness.run_ok();
    assert_eq!(harness.state().dialog_texts(), ["“second” is still connected. Close it?"]);
    harness.key_press(egui::Key::Escape);
    harness.run_ok();
    harness.get_by_label("second").click_button(egui::PointerButton::Middle);
    harness.run_ok();
    assert_eq!(harness.state().dialog_texts(), ["“second” is still connected. Close it?"]);
    harness.get_by_label("Yes").click();
    harness.run_ok();
    assert_eq!(harness.state().tab_titles(), ["first"]);
}

#[test]
fn open_top_menu_switches_on_hover_in_both_directions() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let menus = [
        ("Session", "New session…"),
        ("Edit", "Copy"),
        ("Terminal", "Reset terminal"),
        ("View", "Next tab"),
        ("Settings", "Preferences…"),
        ("Help", "About Snekkie"),
    ];
    harness.get_by_label("Session").click();
    harness.run_ok();
    harness.get_by_label_contains("New session…");
    // Switching also works while a nested menu is open.
    harness.get_by_label_contains("Open saved").hover();
    harness.run_ok();
    harness.get_by_label("(none saved yet)");

    for (menu, item) in menus.iter().skip(1).chain(menus.iter().rev().skip(1)) {
        harness.get_by_label(menu).hover();
        harness.run_ok();
        assert!(harness.query_by_label_contains(item).is_some(), "hovering {menu} didn't open it");
        for (other_menu, other_item) in menus {
            if other_menu != *menu {
                assert!(harness.query_by_label_contains(other_item).is_none(), "{other_menu} stayed open over {menu}");
            }
        }
        assert!(harness.query_by_label("(none saved yet)").is_none(), "the previous submenu stayed open");
    }
    // Moving straight to a distant menu doesn't require crossing its neighbours.
    harness.get_by_label("Help").hover();
    harness.run_ok();
    harness.get_by_label("About Snekkie");
    assert!(harness.query_by_label_contains("New session…").is_none());
    // A menu opened by hovering can still be dismissed with a click.
    harness.get_by_label("Help").click();
    harness.run_ok();
    assert!(harness.query_by_label("About Snekkie").is_none());
    harness.get_by_label("Session").click();
    harness.run_ok();
    harness.get_by_label_contains("New session…");
}

#[test]
fn top_menu_hover_only_opens_after_a_click_and_stops_after_dismissal() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    harness.get_by_label("Edit").hover();
    harness.run_ok();
    assert!(harness.query_by_label_contains("Copy").is_none());

    harness.get_by_label("Session").click();
    harness.run_ok();
    harness.get_by_label("Edit").hover();
    harness.run_ok();
    assert!(harness.query_by_label_contains("Copy").is_some(), "hovering Edit didn't open it");
    harness.get_by_label_contains("Copy").hover();
    harness.run_ok();
    harness.get_by_label_contains("Paste");
    harness.key_press(egui::Key::Escape);
    harness.run_ok();
    harness.get_by_label("Terminal").hover();
    harness.run_ok();
    assert!(harness.query_by_label("Reset terminal").is_none());

    harness.get_by_label("Terminal").click();
    harness.run_ok();
    harness.get_by_label_contains("No session open.").click();
    harness.run_ok();
    harness.get_by_label("View").hover();
    harness.run_ok();
    assert!(harness.query_by_label_contains("Next tab").is_none());

    harness.get_by_label("View").click();
    harness.run_ok();
    harness.get_by_label("View").click();
    harness.run_ok();
    harness.get_by_label("Settings").hover();
    harness.run_ok();
    assert!(harness.query_by_label_contains("Preferences…").is_none());

    harness.get_by_label("Settings").click();
    harness.run_ok();
    harness.get_by_label_contains("Preferences…").click();
    harness.run_ok();
    harness.get_by_label("Preferences");
    assert!(harness.query_by_label_contains("Preferences…").is_none());
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    harness.get_by_label("Help").hover();
    harness.run_ok();
    assert!(harness.query_by_label("About Snekkie").is_none());
}

#[test]
fn two_cables_need_an_explicit_choice() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    harness.state_mut().set_form_kind(Kind::Serial);
    harness.run_ok();
    harness.get_by_value("Choose a port (2 detected)");

    harness.get_by_label("Connect").click();
    harness.run_ok();
    assert_eq!(harness.state().dialog_texts(), ["Choose a serial port from the Port list."]);
    assert!(harness.state().tab_titles().is_empty());
}

#[test]
fn picking_a_cable_from_the_list_connects_to_that_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    harness.state_mut().set_form_kind(Kind::Serial);
    harness.run_ok();

    harness.get_by_value("Choose a port (2 detected)").click();
    harness.run_ok();
    harness.get_by_label("COM10 — USB Serial Port  [SN B77Q2Z]").click();
    harness.run_ok();
    assert_eq!(harness.state_mut().sidebar_draft().device, "COM10");

    harness.get_by_label("Connect").click();
    harness.run_ok();
    // There's no COM10 on the test machine, so the tab opens and reports it.
    for _ in 0..50 {
        if harness.state().tab_titles() == ["COM10 (closed)"] {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        harness.run_ok();
    }
    assert_eq!(harness.state().tab_titles(), ["COM10 (closed)"]);
    // The worker can close the tab between the last frame and the state
    // check. Render that final state before querying its error message.
    harness.run_ok();
    harness.get_by_label_contains("Could not open COM10");
}

#[test]
fn sidebar_keeps_its_width_on_every_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let start = sidebar_width(&harness);
    assert!(start <= 321.0, "sidebar starts at {start}");
    harness.state_mut().set_form_kind(Kind::Serial);
    harness.run_ok();
    harness.run_ok();
    assert_eq!(sidebar_width(&harness), start);
    harness.get_by_label("Advanced").click();
    harness.run_ok();
    harness.run_ok();
    assert_eq!(sidebar_width(&harness), start);
    // The saved-session rows are sized from the panel's width; any overflow
    // would widen the panel a little more on every frame.
    harness.get_by_label("More profile actions").scroll_to_me();
    harness.run_ok();
    harness.get_by_label("More profile actions").click();
    for _ in 0..5 {
        harness.run_ok();
    }
    harness.get_by_label("Import profiles…");
    assert_eq!(sidebar_width(&harness), start);
}

/// A dialog's Enter must answer the dialog, not also go to the device.
#[cfg(unix)]
#[test]
fn confirming_a_dialog_sends_nothing_to_the_device() {
    use serialport::SerialPort;
    use std::io::Read;

    let (mut device, cable) = serialport::TTYPort::pair().unwrap();
    let path = cable.name().unwrap();
    std::mem::forget(cable);
    device.set_timeout(std::time::Duration::from_millis(50)).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let ctx = harness.ctx.clone();
    let profile = snekkie::profiles::Profile {
        name: "console".into(),
        kind: "serial".into(),
        device: path,
        ..Default::default()
    };
    harness.state_mut().open_session(&ctx, profile);
    for _ in 0..50 {
        harness.run_ok();
        if harness.state().tab_titles() == ["console"] && harness.state().active_screen_text().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // Give the serial worker time to report it's connected.
    std::thread::sleep(std::time::Duration::from_millis(200));
    harness.run_ok();

    // Typing reaches the device...
    harness.key_press(egui::Key::Enter);
    harness.run_ok();
    let mut buf = [0u8; 16];
    assert_eq!(device.read(&mut buf).unwrap_or(0), 1, "Enter should reach the device");

    // Answering No to closing it hands the keyboard back to the terminal.
    harness.key_press_modifiers(app_modifiers(false), egui::Key::W);
    harness.run_ok();
    harness.key_press(egui::Key::Escape);
    harness.run_ok();
    assert!(harness.state().dialog_texts().is_empty());
    harness.key_press(egui::Key::Enter);
    harness.run_ok();
    assert_eq!(device.read(&mut buf).unwrap_or(0), 1, "the terminal should have the keyboard back");

    // ...and the Enter that confirms closing the tab doesn't reach the device.
    harness.key_press_modifiers(app_modifiers(false), egui::Key::W);
    harness.run_ok();
    assert_eq!(harness.state().dialog_texts(), ["“console” is still connected. Close it?"]);
    harness.key_press(egui::Key::Enter);
    harness.run_ok();
    assert!(harness.state().tab_titles().is_empty());
    assert_eq!(device.read(&mut buf).unwrap_or(0), 0, "the dialog's Enter leaked to the device");
}

/// Picking Telnet in the form shows its settings, and connecting from it
/// reaches a device with the negotiation kept off the screen.
#[test]
fn telnet_session_from_the_form() {
    use std::io::Write;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    harness.get_by_value("SSH").click();
    harness.run_ok();
    harness.get_by_label("Telnet").click();
    harness.run_ok();
    // No login fields for telnet, its usual port, keepalives on.
    assert!(harness.query_by_label("Username").is_none());
    assert_eq!(harness.state_mut().sidebar_draft().port, 23);
    assert!(harness.query_by_label("Keepalive").is_none());
    harness.get_by_label("Advanced").click();
    harness.run_ok();
    harness.get_by_value("60 s");
    harness.get_by_label("Telnet").click();
    harness.run_ok();

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let draft = harness.state_mut().sidebar_draft();
    draft.host = "127.0.0.1".into();
    draft.port = port;
    harness.get_by_label("Connect").click();
    harness.run_ok();

    let (mut device, _) = listener.accept().unwrap();
    device.write_all(b"\xff\xfb\x01Router>").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while harness.state().active_screen_text().is_none_or(|text| text.trim() != "Router>") {
        assert!(Instant::now() < deadline, "screen: {:?}", harness.state().active_screen_text());
        harness.run_ok();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(harness.state().tab_titles(), [format!("127.0.0.1:{port}")]);
}

fn newer_release(installer_url: &str) -> snekkie::update::Release {
    snekkie::update::Release {
        version: "99.0.0".into(),
        page: "https://github.com/Dynamitecrown/Snekkie/releases/tag/v99.0.0".into(),
        installer: Some(snekkie::update::Asset {
            name: "Snekkie-Setup-99.0.0.exe".into(),
            url: installer_url.into(),
            size: 1000,
            sha256: "0".repeat(64),
        }),
    }
}

fn update_summary() -> String {
    format!("Snekkie 99.0.0 is available. You have {}.", env!("CARGO_PKG_VERSION"))
}

/// A newer release shows in the menu bar. A copy the installer didn't put
/// there can't update itself, so it points at the release page.
#[test]
fn a_portable_copy_points_at_the_release_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    assert!(harness.query_by_label_contains("Update to").is_none());

    harness.state_mut().offer_update(newer_release("https://example.invalid/setup.exe"), false);
    harness.run_ok();
    harness.get_by_label("Update to 99.0.0").click();
    harness.run_ok();
    assert_eq!(harness.state().dialog_texts(), [update_summary()]);
    harness.get_by_label("Open release page");
    assert!(harness.query_by_label("Update now").is_none());

    harness.get_by_label("Later").click();
    harness.run_ok();
    assert!(harness.state().dialog_texts().is_empty());
    // Still on offer for later.
    harness.get_by_label("Update to 99.0.0");
}

/// An installed copy offers to update itself, but never on a stray Enter,
/// and a failed download is reported and can be tried again.
#[test]
fn an_installed_copy_updates_itself_only_when_asked() {
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    // Plain http is refused, so this fails without touching the network.
    harness.state_mut().offer_update(newer_release("http://127.0.0.1:9/Snekkie-Setup-99.0.0.exe"), true);
    harness.run_ok();
    harness.get_by_label("Update to 99.0.0").click();
    harness.run_ok();
    harness.get_by_label("What's new in 99.0.0");

    harness.key_press(egui::Key::Enter);
    harness.run_ok();
    assert_eq!(harness.state().dialog_texts(), [update_summary()], "Enter should not start the update");

    harness.get_by_label("Update now").click();
    harness.run_ok();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !harness.state().dialog_texts().iter().any(|t| t.starts_with("Could not download the update")) {
        assert!(Instant::now() < deadline, "dialogs: {:?}", harness.state().dialog_texts());
        std::thread::sleep(Duration::from_millis(20));
        harness.run_ok();
    }
    harness.key_press(egui::Key::Enter);
    harness.run_ok();
    harness.get_by_label("Update to 99.0.0");
}

/// A telnet device that hasn't agreed to echo gets what's typed drawn
/// locally, until it says it will. Backspace sends what the session asks.
#[test]
fn telnet_local_echo_follows_the_device() {
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    fn wait(
        harness: &mut Harness<'static, SnekkieApp>,
        what: &str,
        done: impl Fn(&Harness<'static, SnekkieApp>) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(harness) {
            assert!(Instant::now() < deadline, "{what}; screen: {:?}", harness.state().active_screen_text());
            harness.run_ok();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn screen(harness: &Harness<'static, SnekkieApp>) -> String {
        harness.state().active_screen_text().unwrap_or_default().trim().to_string()
    }

    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let profile = snekkie::profiles::Profile {
        name: "old-box".into(),
        kind: "telnet".into(),
        host: "127.0.0.1".into(),
        port: listener.local_addr().unwrap().port(),
        backspace: "ctrl-h".into(),
        ..Default::default()
    };
    let ctx = harness.ctx.clone();
    harness.state_mut().open_session(&ctx, profile);
    let (mut device, _) = listener.accept().unwrap();
    device.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut device_out = device.try_clone().unwrap();
    wait(&mut harness, "never connected", |h| h.query_by_label_contains("[connected]").is_some());

    let mut received = Vec::new();
    let mut expect = |needle: &[u8]| {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut buf = [0u8; 256];
        while !received.windows(needle.len()).any(|w| w == needle) {
            assert!(Instant::now() < deadline, "device never got {needle:?}; got {received:?}");
            if let Ok(n) = device.read(&mut buf) {
                received.extend_from_slice(&buf[..n]);
            }
        }
    };

    // The device hasn't agreed to echo: typing shows up anyway, and
    // Backspace (sent as ^H) rubs out what it deletes.
    harness.event(egui::Event::Text("sh".into()));
    harness.key_press(egui::Key::Backspace);
    harness.run_ok();
    expect(b"sh\x08");
    assert_eq!(screen(&harness), "s");

    // Once it says it will echo, Snekkie stops drawing keystrokes itself.
    device_out.write_all(b"\xff\xfb\x01|").unwrap();
    wait(&mut harness, "device output never arrived", |h| screen(h) == "s|");
    harness.event(egui::Event::Text("x".into()));
    harness.run_ok();
    expect(b"x");
    harness.run_ok();
    assert_eq!(screen(&harness), "s|", "typed text was drawn although the device echoes");
}

fn open_preferences(harness: &mut Harness<'static, SnekkieApp>) {
    harness.key_press_modifiers(app_modifiers(false), egui::Key::Comma);
    harness.run_ok();
    harness.get_by_label("Preferences");
}

fn show_page(harness: &mut Harness<'static, SnekkieApp>, page: &str) {
    // The app menu also has a Terminal button behind the modal.
    harness.get_all_by_role_and_label(Role::Button, page).next_back().unwrap().click();
    harness.run_ok();
}

/// The master switch on the Animations page.
fn animations_ticked(harness: &Harness<'static, SnekkieApp>) -> bool {
    let master = harness.get_by_role_and_label(Role::CheckBox, "Animations");
    master.accesskit_node().toggled() == Some(Toggled::True)
}

fn saved_settings(dir: &tempfile::TempDir) -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(dir.path().join("settings.json")).ok()?;
    Some(serde_json::from_str(&text).unwrap())
}

fn edit_cursor_red(harness: &mut Harness<'static, SnekkieApp>, from: u8, to: u8) {
    harness.get_by_role_and_label(Role::ColorWell, "Cursor").click();
    harness.run_ok();
    harness.get_by_value(&format!("R {from}")).click();
    harness.run_ok();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run_ok();
    harness.event(egui::Event::Text(to.to_string()));
    harness.run_ok();
    harness.key_press(egui::Key::Enter);
    harness.run_ok();
    harness.get_by_role_and_label(Role::Label, "Color theme").click();
    harness.run_ok();
    harness.get_by_value("Custom");
}

fn save_theme_as(harness: &mut Harness<'static, SnekkieApp>, name: &str) {
    harness.get_by_label("Save as…").click();
    harness.run_ok();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run_ok();
    harness.event(egui::Event::Text(name.into()));
    harness.run_ok();
    // Naming a theme is a separate dialog; the Preferences draft stays open.
    harness.get_by_role_and_label(Role::Button, "OK").click();
    harness.run_ok();
}

#[test]
fn selected_theme_colors_can_be_edited_and_saved_as_a_named_copy() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    harness.get_by_value("Snekkie Dark").click();
    harness.run_ok();
    harness.get_by_label("Monokai").scroll_to_me();
    harness.run_ok();
    harness.get_by_label("Monokai").click();
    harness.run_ok();
    for color in harness.get_all_by_role(Role::ColorWell) {
        assert!(!color.accesskit_node().is_disabled(), "the selected theme's colors should be editable");
    }
    edit_cursor_red(&mut harness, 166, 10);
    for color in ["#f8f8f2", "#272822", "#0ae22e", "#49483e"] {
        harness.get_by_label(color);
    }
    save_theme_as(&mut harness, "Monokai blue");
    harness.get_by_value("Monokai blue");
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    let saved = saved_settings(&dir).unwrap();
    assert_eq!(saved["theme"], "Monokai blue");
    assert_eq!(saved["custom_cursor"], "#0ae22e");
    assert_eq!(
        saved["saved_themes"]["Monokai blue"],
        serde_json::json!({
            "fg": "#f8f8f2", "bg": "#272822", "cursor": "#0ae22e", "selection": "#49483e"
        })
    );

    // A fresh app loads the named copy; selecting its base preset still
    // shows the original palette, and selecting the copy restores the edits.
    drop(harness);
    let mut restarted = harness_sized(&dir, [1000.0, 640.0]);
    open_preferences(&mut restarted);
    restarted.get_by_value("Monokai blue").click();
    restarted.run_ok();
    restarted.get_by_label("Monokai").scroll_to_me();
    restarted.run_ok();
    restarted.get_by_label("Monokai").click();
    restarted.run_ok();
    restarted.get_by_label("#a6e22e");
    restarted.get_by_value("Monokai").click();
    restarted.run_ok();
    restarted.get_by_label("Monokai blue").scroll_to_me();
    restarted.run_ok();
    restarted.get_by_label("Monokai blue").click();
    restarted.run_ok();
    restarted.get_by_label("#0ae22e");
}

#[test]
fn crt_effects_survive_color_edits_and_named_saves_and_can_be_toggled() {
    use snekkie::settings::{SettingsStore, ThemeEffects};

    let dir = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(dir.path().join("settings.json"));
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    harness.get_by_value("Snekkie Dark").click();
    harness.run_ok();
    harness.get_by_label("CRT").scroll_to_me();
    harness.run_ok();
    harness.get_by_label("CRT").click();
    harness.run_ok();
    for label in ["Monochrome output", "CRT glow and scanlines"] {
        assert_eq!(
            harness.get_by_role_and_label(Role::CheckBox, label).accesskit_node().toggled(),
            Some(Toggled::True)
        );
    }
    edit_cursor_red(&mut harness, 164, 112);
    save_theme_as(&mut harness, "My CRT");
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    let saved = store.load();
    assert_eq!(saved.theme, "My CRT");
    assert_eq!(saved.colors().effects, ThemeEffects { monochrome: true, crt: true, ..ThemeEffects::default() });
    assert_eq!(saved.custom_theme().effects, saved.colors().effects);
    assert_eq!(saved.colors().cursor, egui::Color32::from_rgb(112, 255, 187));
    assert!(!saved.animations.enabled);

    drop(harness);
    let mut restarted = harness_sized(&dir, [1000.0, 640.0]);
    open_preferences(&mut restarted);
    restarted.get_by_role_and_label(Role::CheckBox, "CRT glow and scanlines").click();
    restarted.run_ok();
    restarted.get_by_value("Custom");
    assert_eq!(
        restarted.get_by_role_and_label(Role::CheckBox, "Monochrome output").accesskit_node().toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        restarted.get_by_role_and_label(Role::CheckBox, "CRT glow and scanlines").accesskit_node().toggled(),
        Some(Toggled::False)
    );
    restarted.get_by_label("#70ffbb");
    restarted.get_by_label("Cancel").click();
    restarted.run_ok();
    assert_eq!(store.load(), saved, "cancel must discard effect changes");
}

#[test]
fn highlighting_slider_is_global_saved_and_cancelable_and_vendors_are_available() {
    use snekkie::settings::SettingsStore;
    let dir = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(dir.path().join("settings.json"));
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    show_page(&mut harness, "Highlighting");
    harness.get_by_role_and_label(Role::Slider, "Intensity").focus();
    harness.run_ok();
    for _ in 0..2 {
        harness.key_press(egui::Key::ArrowLeft);
        harness.run_ok();
    }
    harness.get_by_label("Essential");
    harness.get_by_value("Cisco IOS / IOS XE").click();
    harness.run_ok();
    harness.get_by_label("Juniper Junos").click();
    harness.run_ok();
    harness.get_by_value("Juniper Junos");
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    assert_eq!(store.load().highlighting_intensity, 1);
    open_preferences(&mut harness);
    show_page(&mut harness, "Highlighting");
    harness.get_by_role_and_label(Role::Slider, "Intensity").focus();
    harness.run_ok();
    for _ in 0..4 {
        harness.key_press(egui::Key::ArrowRight);
        harness.run_ok();
    }
    harness.get_by_label("Full");
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    assert_eq!(store.load().highlighting_intensity, 1);

    harness.get_by_value("Off").click();
    harness.run_ok();
    for (_, label) in snekkie::terminal::highlight::syntax_options() {
        harness.get_by_label(label);
    }
    harness.get_by_label("Fortinet FortiOS").scroll_to_me();
    harness.run_ok();
    harness.get_by_label("Fortinet FortiOS").click();
    harness.run_ok();
    harness.get_by_value("Fortinet FortiOS");
}

#[test]
fn crt_super_changes_app_and_terminal_then_regular_crt_restores_chrome() {
    use std::io::Read;
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let mut device = open_raw_tab(&mut harness, "Lab");
    device.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    let original = harness.get_by_label("Terminal output").rect();
    open_preferences(&mut harness);
    choose_theme(&mut harness, "Snekkie Dark", "CRT Super");
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    let retro = harness.ctx.global_style();
    assert!(retro.visuals.override_text_color.is_some());
    assert_eq!(retro.text_styles[&egui::TextStyle::Button].family, egui::FontFamily::Monospace);
    let framed = harness.get_by_label("Terminal output").rect();
    assert!(framed.width() < original.width() && framed.height() < original.height());
    harness.get_by_label("Terminal output").click();
    harness.run_ok();
    harness.event(egui::Event::Text("show".into()));
    harness.run_ok();
    let mut typed = [0; 4];
    device.read_exact(&mut typed).unwrap();
    assert_eq!(&typed, b"show");

    open_preferences(&mut harness);
    choose_theme(&mut harness, "CRT Super", "CRT");
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    assert!(harness.ctx.global_style().visuals.override_text_color.is_none());
    assert_eq!(harness.ctx.global_style().text_styles[&egui::TextStyle::Button].family, egui::FontFamily::Proportional);
    assert_eq!(harness.get_by_label("Terminal output").rect(), original);
}

#[test]
fn editing_a_saved_theme_requires_replacement_confirmation_and_cancel_discards_edits() {
    use snekkie::settings::{AppSettings, SettingsStore};

    let dir = tempfile::tempdir().unwrap();
    let store = SettingsStore::new(dir.path().join("settings.json"));
    let mut settings = AppSettings { theme: "Monokai".into(), ..Default::default() };
    settings.saved_themes.insert("Original".into(), settings.colors().to_scheme());
    settings.theme = "Original".into();
    store.save(&settings).unwrap();
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    edit_cursor_red(&mut harness, 166, 10);
    save_theme_as(&mut harness, "Original");
    assert_eq!(harness.state().dialog_texts(), ["Replace the saved theme “Original”?"]);
    harness.get_by_label("No").click();
    harness.run_ok();
    harness.get_by_value("Custom");
    assert_eq!(store.load(), settings);

    save_theme_as(&mut harness, "Original");
    harness.get_by_label("Yes").click();
    harness.run_ok();
    harness.get_by_value("Original");
    harness.get_by_label("#0ae22e");
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    assert_eq!(store.load(), settings, "cancel saved the replacement or the draft colors");
    open_preferences(&mut harness);
    harness.get_by_value("Original");
    harness.get_by_label("#a6e22e");
}

const TYPING: [&str; 5] = ["Cursor movement", "Cursor blink", "Typed characters", "Keystroke burst", "Screen shake"];
const OUTPUT: [&str; 4] = ["New text", "Reveal", "Scrolling", "New lines"];

/// Animations are off until ticked in Preferences, with every style greyed
/// out meanwhile, and what's picked is saved with OK.
#[test]
fn animations_are_turned_on_and_styled_in_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    // It opens on the General page.
    harness.get_by_label("Color theme");
    show_page(&mut harness, "Animations");
    assert!(!animations_ticked(&harness));
    for kind in TYPING.iter().chain(&OUTPUT) {
        assert!(harness.get_by_label(kind).accesskit_node().is_disabled(), "{kind} should be greyed out");
    }

    harness.get_by_role_and_label(Role::CheckBox, "Animations").click();
    harness.run_ok();
    assert!(animations_ticked(&harness));
    let motion = harness.get_by_label("Cursor movement");
    assert!(!motion.accesskit_node().is_disabled());
    assert_eq!(motion.value().as_deref(), Some("Glide"));
    motion.click();
    harness.run_ok();
    harness.get_by_label("Smear").click();
    harness.run_ok();
    assert_eq!(harness.get_by_label("Cursor movement").value().as_deref(), Some("Smear"));

    harness.get_by_label("Save changes").click();
    harness.run_ok();
    assert!(harness.query_by_label("Preferences").is_none(), "Preferences should have closed");
    let saved = saved_settings(&dir).expect("settings.json wasn't written");
    assert_eq!(saved["animations"]["enabled"], true, "{saved:#}");
    assert_eq!(saved["animations"]["cursor_motion"], "smear", "{saved:#}");
    // Everything else as it was.
    assert_eq!(saved["animations"]["new_text"], "fade", "{saved:#}");
    assert_eq!(saved["theme"], "Snekkie Dark", "{saved:#}");
}

#[test]
fn cancelling_preferences_leaves_animations_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    show_page(&mut harness, "Animations");
    harness.get_by_role_and_label(Role::CheckBox, "Animations").click();
    harness.run_ok();
    assert!(animations_ticked(&harness));
    harness.get_by_label("Cancel").click();
    harness.run_ok();
    assert!(harness.query_by_label("Preferences").is_none(), "Preferences should have closed");
    assert!(saved_settings(&dir).is_none_or(|saved| saved["animations"]["enabled"] != true));

    open_preferences(&mut harness);
    show_page(&mut harness, "Animations");
    assert!(!animations_ticked(&harness), "the cancelled change came back");
}

/// The agent cue switch is on both pages, works while Animations is off,
/// and each copy shows what the other set.
#[test]
fn agent_activity_animation_is_switched_from_either_page() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    let ticked = |harness: &Harness<'static, SnekkieApp>| {
        let checkbox = harness.get_by_role_and_label(Role::CheckBox, "Animate agent activity");
        assert!(!checkbox.accesskit_node().is_disabled(), "greyed out");
        checkbox.accesskit_node().toggled() == Some(Toggled::True)
    };
    let click = |harness: &mut Harness<'static, SnekkieApp>| {
        harness.get_by_role_and_label(Role::CheckBox, "Animate agent activity").scroll_to_me();
        harness.run_ok();
        harness.get_by_role_and_label(Role::CheckBox, "Animate agent activity").click();
        harness.run_ok();
    };
    open_preferences(&mut harness);
    show_page(&mut harness, "Animations");
    assert!(!animations_ticked(&harness));
    assert!(ticked(&harness), "on by default");
    click(&mut harness);
    show_page(&mut harness, "Network");
    assert!(!ticked(&harness), "the Network page didn't see the change");
    click(&mut harness);
    show_page(&mut harness, "Animations");
    assert!(ticked(&harness), "the Animations page didn't see the change");
    click(&mut harness);
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    assert_eq!(saved_settings(&dir).unwrap()["agent_animations"], false);
}

#[test]
fn automatic_paging_defaults_off_and_both_toggles_save_the_same_setting() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    show_page(&mut harness, "Input & paste");
    let checkbox = harness.get_by_role_and_label(Role::CheckBox, "Automatically page through show commands");
    assert_eq!(checkbox.accesskit_node().toggled(), Some(Toggled::False));
    harness.get_by_label("Cancel").click();
    harness.run_ok();

    harness.get_by_label("Terminal").click();
    harness.run_ok();
    harness.get_by_label_contains("Auto-page show commands").click();
    harness.run_ok();
    assert_eq!(saved_settings(&dir).unwrap()["auto_paging"], true);

    open_preferences(&mut harness);
    show_page(&mut harness, "Input & paste");
    let checkbox = harness.get_by_role_and_label(Role::CheckBox, "Automatically page through show commands");
    assert_eq!(checkbox.accesskit_node().toggled(), Some(Toggled::True));
    checkbox.scroll_to_me();
    harness.run_ok();
    harness.get_by_role_and_label(Role::CheckBox, "Automatically page through show commands").click();
    harness.run_ok();
    harness.get_by_label("Save changes").click();
    harness.run_ok();
    assert_eq!(saved_settings(&dir).unwrap()["auto_paging"], false);

    // Reopening the app reads the saved choice, rather than just keeping
    // the last menu state in memory.
    drop(harness);
    let mut restarted = harness_sized(&dir, [1000.0, 640.0]);
    open_preferences(&mut restarted);
    show_page(&mut restarted, "Input & paste");
    let checkbox = restarted.get_by_role_and_label(Role::CheckBox, "Automatically page through show commands");
    assert_eq!(checkbox.accesskit_node().toggled(), Some(Toggled::False));
}

/// Both pages fit the window Snekkie opens with, the two groups of styles
/// side by side, and switching pages doesn't move the buttons.
#[test]
fn preferences_fit_the_window_on_both_pages() {
    let dir = tempfile::tempdir().unwrap();
    let mut harness = harness(&dir);
    open_preferences(&mut harness);
    let mut buttons = Vec::new();
    for page in ["Appearance", "Animations", "Appearance"] {
        show_page(&mut harness, page);
        let heading = harness.get_by_label("Preferences").rect();
        let ok = harness.get_by_label("Save changes").rect();
        assert!(heading.min.x >= 0.0 && heading.min.y >= 0.0, "{page}: heading at {heading:?}");
        assert!(ok.max.y <= 640.0, "{page}: OK at {ok:?}");
        buttons.push(ok);
    }
    assert_eq!(buttons[0].min.x, buttons[1].min.x, "the dialog changed width");
    assert_eq!(buttons[1], buttons[2], "the buttons moved going back to General");

    show_page(&mut harness, "Animations");
    let left = harness.get_by_role_and_label(Role::CheckBox, "Animations").rect().min.x;
    let right = left + snekkie::ui::preferences::WIDTH;
    assert!(right <= 1000.0);
    let output = harness.get_by_label("Output").rect();
    for kind in TYPING {
        let rect = harness.get_by_label(kind).rect();
        assert!(rect.max.x < output.min.x, "{kind} at {rect:?} runs into the Output group at {output:?}");
    }
    for kind in OUTPUT {
        let rect = harness.get_by_label(kind).rect();
        assert!(rect.min.x > output.min.x && rect.max.x <= right, "{kind} at {rect:?}");
    }
}

/// In a window too short for a page, the page scrolls: the heading, the tabs
/// and the buttons stay where they can be reached, whatever order the pages
/// were visited in, and what's picked is saved.
#[test]
fn preferences_stay_usable_in_a_short_window() {
    // The one Snekkie is meant to be usable in, and the smallest it opens at.
    for size in [[1000.0, 480.0], [520.0, 320.0]] {
        let dir = tempfile::tempdir().unwrap();
        let mut harness = harness_sized(&dir, size);
        open_preferences(&mut harness);
        for page in ["Appearance", "Animations", "Appearance", "Animations"] {
            show_page(&mut harness, page);
            for (role, label) in [
                (Role::Label, "Preferences"),
                (Role::Button, "Appearance"),
                (Role::Button, "Animations"),
                (Role::Button, "Cancel"),
                (Role::Button, "Save changes"),
            ] {
                let rect = harness.get_by_role_and_label(role, label).rect();
                let inside = rect.min.x >= 0.0 && rect.min.y >= 0.0 && rect.max.x <= size[0] && rect.max.y <= size[1];
                assert!(inside, "{size:?}, {page} page: {label} at {rect:?}");
            }
        }

        // Ticked on the Animations page, then a change on the other one, and
        // OK to save them both.
        harness.get_by_role_and_label(Role::CheckBox, "Animations").click();
        harness.run_ok();
        show_page(&mut harness, "Appearance");
        harness.get_by_value("Snekkie Dark").click();
        harness.run_ok();
        harness.get_by_label("Monokai").scroll_to_me();
        harness.run_ok();
        harness.get_by_label("Monokai").click();
        harness.run_ok();
        harness.get_by_label("Save changes").click();
        harness.run_ok();
        assert!(harness.query_by_label("Preferences").is_none(), "{size:?}: Preferences should have closed");
        let saved = saved_settings(&dir).unwrap_or_else(|| panic!("{size:?}: settings.json wasn't written"));
        assert_eq!(saved["animations"]["enabled"], true, "{size:?}: {saved:#}");
        assert_eq!(saved["theme"], "Monokai", "{size:?}: {saved:#}");
    }
}

const PREFERENCE_PAGES: [&str; 6] =
    ["Appearance", "Terminal", "Input & paste", "Network", "Highlighting", "Animations"];

fn set_preference_number(app: &mut Harness<'static, SnekkieApp>, label: &str, value: &str) {
    app.get_by_label(label).scroll_to_me();
    app.run_ok();
    app.get_by_label(label).click();
    app.run_ok();
    app.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    app.event(egui::Event::Text(value.into()));
    app.key_press(egui::Key::Enter);
    app.run_ok();
}

#[test]
fn preferences_sections_save_together_and_cancel_discards_every_section() {
    use snekkie::settings::{AppSettings, SettingsStore};
    for save in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::new(dir.path().join("settings.json"));
        let original = AppSettings { check_for_updates: false, ..Default::default() };
        store.save(&original).unwrap();
        let mut app = harness(&dir);
        open_preferences(&mut app);
        // Theme selection must work on the first opening click.
        app.get_by_value("Snekkie Dark").click();
        app.run_ok();
        app.get_by_label("Monokai").scroll_to_me();
        app.run_ok();
        app.get_by_label("Monokai").click();
        app.run_ok();
        show_page(&mut app, "Terminal");
        set_preference_number(&mut app, "Font size", "18");
        set_preference_number(&mut app, "Scrollback lines", "12345");
        app.get_by_label("Preview — 18 pt");
        show_page(&mut app, "Input & paste");
        app.get_by_label("Right-click pastes (PuTTY style)").click();
        app.run_ok();
        set_preference_number(&mut app, "Paste delay between lines", "250");
        show_page(&mut app, "Animations");
        app.get_by_role_and_label(Role::CheckBox, "Animations").click();
        app.run_ok();
        show_page(&mut app, "Network");
        app.get_by_label("Check for updates when Snekkie starts").click();
        app.run_ok();
        assert_eq!(store.load(), original, "a section wrote settings before Save changes");
        app.get_by_label(if save { "Save changes" } else { "Cancel" }).click();
        app.run_ok();
        let saved = store.load();
        if save {
            assert_eq!(saved.theme, "Monokai");
            assert_eq!(saved.font_size, 18);
            assert_eq!(saved.scrollback, 12345);
            assert_eq!(saved.paste_delay_ms, 250);
            assert!(!saved.right_click_paste);
            assert!(saved.animations.enabled);
            assert!(saved.check_for_updates);
        } else {
            assert_eq!(saved, original);
        }
    }
}

#[test]
fn preferences_pages_and_footer_fit_all_themes_and_compact_animations_stack() {
    use snekkie::settings::{AppSettings, SettingsStore};
    for theme in ["Snekkie Dark", "Paper Light", "CRT Super", "E-Ink Super"] {
        for size in [[1000.0, 640.0], [520.0, 320.0]] {
            let dir = tempfile::tempdir().unwrap();
            SettingsStore::new(dir.path().join("settings.json"))
                .save(&AppSettings { theme: theme.into(), check_for_updates: false, ..Default::default() })
                .unwrap();
            let mut app = harness_sized(&dir, size);
            open_preferences(&mut app);
            let footer = app.get_by_label("Save changes").rect();
            for page in PREFERENCE_PAGES {
                show_page(&mut app, page);
                let save = app.get_by_label("Save changes").rect();
                let cancel = app.get_by_label("Cancel").rect();
                assert_eq!(save, footer, "{theme}, {size:?}, {page}: footer moved");
                assert!(save.right() <= size[0] - 8.0 && save.bottom() <= size[1] - 8.0);
                assert!(save.left() > cancel.right(), "Save changes is not right of Cancel");
                for name in PREFERENCE_PAGES {
                    let tab = app.get_all_by_role_and_label(Role::Button, name).next_back().unwrap().rect();
                    assert!(
                        tab.left() >= 8.0 && tab.right() <= size[0] - 8.0 && tab.bottom() < save.top(),
                        "{theme}, {size:?}, {name}: {tab:?}"
                    );
                }
            }
            let typing = app.get_by_label("Screen shake").rect();
            let output = app.get_by_label("Output").rect();
            if size[0] < 600.0 {
                assert!(output.top() > typing.bottom(), "{theme}: compact animation groups did not stack");
            } else {
                assert!(output.left() > typing.right(), "{theme}: wide animation groups did not form columns");
            }
            // Every style remains reachable by scrolling without losing the footer.
            for name in TYPING.into_iter().chain(OUTPUT) {
                app.get_by_label(name).scroll_to_me();
                app.run_ok();
                let control = app.get_by_label(name).rect();
                assert!(
                    control.left() >= 8.0 && control.right() <= size[0] - 8.0 && control.bottom() < footer.top(),
                    "{theme}, {size:?}, {name}: {control:?}"
                );
                assert_eq!(app.get_by_label("Save changes").rect(), footer);
            }
        }
    }
}

#[test]
fn offline_warning_counts_live_network_sessions_and_cancel_keeps_them_connected() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let mut peer = open_raw_tab(&mut app, "Live switch");
    open_preferences(&mut app);
    show_page(&mut app, "Network");
    app.get_by_label("Offline mode").click();
    app.run_ok();
    app.get_by_label("Saving will close 1 open network session. Serial sessions stay connected.");
    assert!(app.get_by_label("Check for updates when Snekkie starts").accesskit_node().is_disabled());
    assert!(!app.state().tab_titles()[0].contains("closed"));
    app.get_by_label("Cancel").click();
    app.run_ok();
    device_prints(&mut app, &mut peer, "still connected>");
    assert!(app.state().active_screen_text().unwrap().contains("still connected>"));
}

fn toggle_agent_access(app: &mut Harness<'static, SnekkieApp>) {
    open_preferences(app);
    show_page(app, "Network");
    let label = "Let AI agents on this computer use open sessions (MCP)";
    app.get_by_role_and_label(Role::CheckBox, label).scroll_to_me();
    app.run_ok();
    app.get_by_role_and_label(Role::CheckBox, label).click();
    app.run_ok();
    app.get_by_label("Save changes").click();
    app.run_ok();
}

#[test]
fn agents_reach_open_tabs_through_the_bridge_only_while_access_is_on() {
    use std::io::{BufRead, Read, Write};
    use std::process::{Command, Stdio};

    // Where the bridge looks for the app on each platform.
    let root = tempfile::tempdir().unwrap();
    let config = if cfg!(target_os = "macos") {
        root.path().join("Library").join("Application Support").join("snekkie")
    } else {
        root.path().join("snekkie")
    };
    std::fs::create_dir_all(&config).unwrap();
    let file = config.join("mcp.json");
    let paths = Paths { sessions: config.join("sessions.json"), settings: config.join("settings.json") };
    let mut app = Harness::builder()
        .with_size([1000.0, 640.0])
        .build_eframe(move |_cc| SnekkieApp::with_port_lister(paths, two_cables));
    app.run_ok();
    let mut device = open_raw_tab(&mut app, "lab-switch");
    assert!(!file.exists(), "agent access is off by default");

    let mut bridge = Command::new(env!("CARGO_BIN_EXE_snekkie"))
        .arg("--mcp")
        .env("APPDATA", root.path())
        .env("XDG_CONFIG_HOME", root.path())
        .env("HOME", root.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to_bridge = bridge.stdin.take().unwrap();
    let mut from_bridge = std::io::BufReader::new(bridge.stdout.take().unwrap());
    let mut ask = |id: u32, method: &str, params: serde_json::Value| {
        let message = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        writeln!(to_bridge, "{message}").unwrap();
        let mut reply = String::new();
        from_bridge.read_line(&mut reply).unwrap();
        let reply: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(reply["id"], id);
        reply["result"].clone()
    };
    let tool = |name: &str, arguments: serde_json::Value| serde_json::json!({ "name": name, "arguments": arguments });

    // An agent started before access is on still connects and learns why.
    let hello = serde_json::json!({ "protocolVersion": "2025-06-18", "clientInfo": { "name": "claude-code" } });
    assert_eq!(ask(1, "initialize", hello)["serverInfo"]["name"], "snekkie");
    let refused = ask(2, "tools/call", tool("list_sessions", serde_json::json!({})));
    assert_eq!(refused["isError"], true);
    assert!(refused["content"][0]["text"].as_str().unwrap().contains("AI agent access is off"));

    toggle_agent_access(&mut app);
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(config.join("settings.json")).unwrap()).unwrap();
    assert_eq!(saved["agent_access"], true);
    assert!(file.exists());
    // The bridge finds the app again by itself and the status bar names its agent.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.query_by_label("Claude Code connected").is_none() {
        assert!(std::time::Instant::now() < deadline, "the agent never showed as connected");
        app.run_ok();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let listed = ask(3, "tools/call", tool("list_sessions", serde_json::json!({})));
    let sessions: serde_json::Value = serde_json::from_str(listed["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(
        (&sessions[0]["name"], &sessions[0]["selected"]),
        (&serde_json::json!("lab-switch"), &serde_json::json!(true))
    );

    let id = sessions[0]["session_id"].clone();
    let answering = std::thread::spawn(move || {
        let (mut seen, mut buf) = (Vec::new(), [0u8; 256]);
        while !seen.ends_with(b"show vlan brief\r") {
            let n = device.read(&mut buf).unwrap();
            assert!(n > 0, "hung up after {seen:?}");
            seen.extend_from_slice(&buf[..n]);
        }
        device.write_all(b"show vlan brief\r\n10   users    active\r\nlab-switch>").unwrap();
        device
    });
    let ran = ask(
        4,
        "tools/call",
        tool("send_command", serde_json::json!({ "session_id": id, "command": "show vlan brief" })),
    );
    assert_eq!(ran["isError"], false, "{ran}");
    assert_eq!(ran["content"][0]["text"], "show vlan brief\n10   users    active\nlab-switch>");
    let _device = answering.join().unwrap();
    app.run_ok();
    assert!(app.state().active_screen_text().unwrap().contains("10   users    active"), "the user sees it too");
    // Typing shows first, then reading the output; which one depends on timing.
    let status = ["Claude Code is typing in lab-switch", "Claude Code is reading lab-switch"];
    assert!(status.iter().any(|text| app.query_by_label(text).is_some()), "the status bar says what the agent does");

    toggle_agent_access(&mut app);
    assert!(!file.exists());
    assert!(app.query_by_label_contains("Claude Code").is_none(), "no agent status once access is off");
    let refused = ask(5, "tools/call", tool("read_output", serde_json::json!({ "session_id": id })));
    assert_eq!(refused["isError"], true);

    drop(to_bridge);
    assert!(bridge.wait().unwrap().success());
}

/// A running app with agent access on, and where its bridge looks for it.
fn app_with_agent_access() -> (Harness<'static, SnekkieApp>, tempfile::TempDir, std::path::PathBuf) {
    let config = tempfile::tempdir().unwrap();
    let file = config.path().join("mcp.json");
    let paths = Paths { sessions: config.path().join("sessions.json"), settings: config.path().join("settings.json") };
    let mut app = Harness::builder()
        .with_size([1000.0, 640.0])
        .build_eframe(move |_cc| SnekkieApp::with_port_lister(paths, two_cables));
    app.run_ok();
    toggle_agent_access(&mut app);
    (app, config, file)
}

/// The listed session with this name, once `state` says what's wanted.
fn agent_sees(
    app: &mut Harness<'static, SnekkieApp>,
    file: &std::path::Path,
    name: &str,
    wanted: impl Fn(&str) -> bool,
) -> serde_json::Value {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        app.run_ok();
        let (text, error) = snekkie::mcp::forward(file, "Test agent", "list_sessions", &serde_json::json!({})).unwrap();
        assert!(!error, "{text}");
        if let Ok(serde_json::Value::Array(list)) = serde_json::from_str(&text)
            && let Some(found) = list.into_iter().find(|session| session["name"] == name)
            && wanted(found["state"].as_str().unwrap())
        {
            return found["session_id"].clone();
        }
        assert!(std::time::Instant::now() < deadline, "{name} is not as expected: {text}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Runs a reconnect on another thread, with frames going, until it answers.
fn agent_reconnects(
    app: &mut Harness<'static, SnekkieApp>,
    file: &std::path::Path,
    id: &serde_json::Value,
    mut each_frame: impl FnMut(),
) -> (String, bool) {
    let (file, arguments) = (file.to_path_buf(), serde_json::json!({ "session_id": id, "timeout_seconds": 20 }));
    let call = std::thread::spawn(move || snekkie::mcp::forward(&file, "Test agent", "reconnect_session", &arguments));
    while !call.is_finished() {
        app.run_ok();
        each_frame();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    app.run_ok();
    call.join().unwrap().unwrap()
}

#[test]
fn agents_reconnect_a_dropped_session_without_taking_the_users_tab() {
    use std::io::Write;

    let (mut app, _config, file) = app_with_agent_access();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let device = open_raw_tab_on_listener(&mut app, "lab-router", &listener);
    let _other = open_raw_tab(&mut app, "lab-switch");
    assert_eq!(app.state().active_title().as_deref(), Some("lab-switch"));

    drop(device);
    let id = agent_sees(&mut app, &file, "lab-router", |state| state.starts_with("disconnected"));
    let send = serde_json::json!({ "session_id": id, "command": "show clock" });
    let (text, error) = snekkie::mcp::forward(&file, "Test agent", "send_command", &send).unwrap();
    assert!(error && text.contains("reconnect_session"), "agents are told what to do: {text}");

    listener.set_nonblocking(true).unwrap();
    let mut device = None;
    let (text, error) = agent_reconnects(&mut app, &file, &id, || {
        if device.is_none()
            && let Ok((accepted, _)) = listener.accept()
        {
            device = Some(accepted);
        }
    });
    assert!(!error && text.contains("connected again"), "{text}");
    assert_eq!(app.state().active_title().as_deref(), Some("lab-switch"), "the user stays on their own tab");

    // It runs nothing on the device, and the agent can carry on.
    let mut device = device.expect("the device saw a new connection");
    device.set_nonblocking(false).unwrap();
    assert_device_received_nothing(&mut device);
    device.write_all(b"lab-router#").unwrap();
    let read = serde_json::json!({ "session_id": id, "lines": 1 });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while snekkie::mcp::forward(&file, "Test agent", "read_output", &read).unwrap().0 != "lab-router#" {
        assert!(std::time::Instant::now() < deadline, "the reconnected session never showed output");
        app.run_ok();
    }
    let (text, error) = agent_reconnects(&mut app, &file, &id, || {});
    assert!(!error && text.contains("already connected"), "{text}");
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "a connected session is left alone");

    // A failed attempt says so.
    drop(device);
    let id = agent_sees(&mut app, &file, "lab-router", |state| state.starts_with("disconnected"));
    drop(listener);
    let (text, error) = agent_reconnects(&mut app, &file, &id, || {});
    assert!(error && text.contains("did not reconnect"), "{text}");
}

#[test]
fn agents_leave_a_password_to_the_user_when_reconnecting() {
    let (mut app, _config, file) = app_with_agent_access();
    let unused = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = unused.local_addr().unwrap().port();
    drop(unused);
    let ctx = app.ctx.clone();
    app.state_mut().open_session(
        &ctx,
        snekkie::profiles::Profile {
            name: "lab-ssh".into(),
            kind: "ssh".into(),
            host: "127.0.0.1".into(),
            port,
            auth: "password".into(),
            ..Default::default()
        },
    );
    app.run_ok();
    app.get_by_label("OK").click();
    app.run_ok();
    let id = agent_sees(&mut app, &file, "lab-ssh", |state| state.starts_with("disconnected:"));
    let prompts = |app: &Harness<'static, SnekkieApp>| {
        app.state().dialog_texts().iter().filter(|text| text.contains("Password for")).count()
    };
    assert_eq!(prompts(&app), 0);

    // The agent learns who has to answer, and asking again adds no second prompt.
    for _ in 0..2 {
        let (text, error) = agent_reconnects(&mut app, &file, &id, || {});
        assert!(error && text.contains("Only the user can answer"), "{text}");
        assert_eq!(prompts(&app), 1);
    }

    // Declining leaves the session down, and the agent can't get around it.
    app.get_by_label("Cancel").click();
    app.run_ok();
    assert_eq!(prompts(&app), 0);
    agent_sees(&mut app, &file, "lab-ssh", |state| state.starts_with("disconnected:"));
}

fn seed_saved(dir: &tempfile::TempDir, sessions: &[(&str, &str)]) {
    let mut store = snekkie::profiles::ProfileStore::open(dir.path().join("sessions.json"));
    for (name, folder) in sessions {
        store
            .put(snekkie::profiles::Profile {
                name: (*name).into(),
                host: "192.0.2.1".into(),
                folder: (*folder).into(),
                ..Default::default()
            })
            .unwrap();
    }
}

fn saved(dir: &tempfile::TempDir) -> snekkie::profiles::ProfileStore {
    snekkie::profiles::ProfileStore::open(dir.path().join("sessions.json"))
}

/// The input dialog opens with its field focused and its text selected.
fn answer_dialog(app: &mut Harness<'static, SnekkieApp>, text: &str) {
    app.run_ok();
    app.input_mut().events.push(egui::Event::Key {
        key: egui::Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: app_modifiers(false),
    });
    app.input_mut().events.push(egui::Event::Text(text.into()));
    app.run_ok();
    app.get_by_label("OK").click();
    app.run_ok();
}

#[test]
fn folders_are_created_filled_collapsed_and_remembered() {
    let dir = tempfile::tempdir().unwrap();
    seed_saved(&dir, &[("router", ""), ("switch", "")]);
    let mut app = harness(&dir);

    app.get_by_label("More profile actions").click();
    app.run_ok();
    app.get_by_label("New folder…").click();
    app.run_ok();
    answer_dialog(&mut app, "Lab");
    assert!(app.query_by_label("Folder Lab").is_some());
    assert_eq!(saved(&dir).folders(), ["Lab"]);

    // Move one in from its right-click menu.
    app.get_by_label("router").click_secondary();
    app.run_ok();
    app.get_by_label_contains("Move to folder").hover();
    app.run_ok();
    app.get_by_label("Lab").click();
    app.run_ok();
    assert_eq!(saved(&dir).get("router").unwrap().folder, "Lab");

    // Collapsing hides it, and stays that way after a restart.
    app.get_by_label("Folder Lab").click();
    app.run_ok();
    assert!(app.query_by_label("router").is_none());
    assert!(app.query_by_label("switch").is_some(), "other sessions stay");
    drop(app);
    let mut app = harness(&dir);
    assert!(app.query_by_label("Folder Lab").is_some());
    assert!(app.query_by_label("router").is_none());

    // A filter looks inside collapsed folders.
    app.get_by_label("Filter saved sessions").click();
    app.run_ok();
    app.input_mut().events.push(egui::Event::Text("rout".into()));
    app.run_ok();
    assert!(app.query_by_label("router").is_some());
    assert!(app.query_by_label("switch").is_none());
}

#[test]
fn a_session_can_be_dragged_into_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    seed_saved(&dir, &[("inside", "Lab"), ("router", "")]);
    let mut app = harness(&dir);
    let from = app.get_by_label("router").rect().center();
    let to = app.get_by_label("Folder Lab").rect().center();
    app.hover_at(from);
    app.drag_at(from);
    app.run_ok();
    app.hover_at(from + (to - from) / 2.0);
    app.run_ok();
    app.hover_at(to);
    app.run_ok();
    app.drop_at(to);
    app.run_ok();
    assert_eq!(saved(&dir).get("router").unwrap().folder, "Lab");
}

#[test]
fn deleting_a_folder_asks_and_keeps_its_sessions() {
    let dir = tempfile::tempdir().unwrap();
    seed_saved(&dir, &[("router", "Site/Lab"), ("other", "Site")]);
    let mut app = harness(&dir);
    app.get_by_label("Folder Lab").click_secondary();
    app.run_ok();
    app.get_by_label("Delete folder…").click();
    app.run_ok();
    assert!(app.state().dialog_texts().iter().any(|t| t.contains("1 saved session") && t.contains("Site")));
    assert_eq!(saved(&dir).get("router").unwrap().folder, "Site/Lab", "nothing until confirmed");
    app.get_by_label("Yes").click();
    app.run_ok();
    let store = saved(&dir);
    assert_eq!(store.get("router").unwrap().folder, "Site");
    assert_eq!(store.folders(), ["Site"]);
}

#[test]
fn renaming_a_folder_refuses_bad_names_and_keeps_its_contents() {
    let dir = tempfile::tempdir().unwrap();
    seed_saved(&dir, &[("router", "Lab"), ("other", "Prod")]);
    let mut app = harness(&dir);
    app.get_by_label("Folder Lab").click_secondary();
    app.run_ok();
    app.get_by_label("Rename…").click();
    app.run_ok();
    answer_dialog(&mut app, "Prod");
    assert!(app.state().dialog_texts().iter().any(|t| t.contains("already a folder")));
    app.get_by_label("OK").click();
    app.run_ok();
    assert_eq!(saved(&dir).get("router").unwrap().folder, "Lab");

    app.get_by_label("Folder Lab").click_secondary();
    app.run_ok();
    app.get_by_label("Rename…").click();
    app.run_ok();
    answer_dialog(&mut app, "Test");
    assert_eq!(saved(&dir).get("router").unwrap().folder, "Test");
}

#[test]
fn new_session_here_saves_into_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    seed_saved(&dir, &[("router", "Lab")]);
    let mut app = harness(&dir);
    app.get_by_label("Folder Lab").click_secondary();
    app.run_ok();
    app.get_by_label("New session here").click();
    app.run_ok();
    app.state_mut().sidebar_draft().host = "192.0.2.9".into();
    app.run_ok();
    app.get_by_label("Save…").click();
    app.run_ok();
    assert!(app.state().dialog_texts().iter().any(|t| t.contains("in Lab")));
    app.get_by_label("OK").click();
    app.run_ok();
    let store = saved(&dir);
    assert_eq!(store.profiles.iter().find(|p| p.host == "192.0.2.9").unwrap().folder, "Lab");
}

/// Drag a tab by its label to this spot, frame by frame, as a mouse would.
fn drag_tab(app: &mut Harness<'static, SnekkieApp>, name: &str, to: egui::Pos2) {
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

/// Points in the left and right of the area a terminal draws in.
fn workspace_sides(app: &Harness<'static, SnekkieApp>) -> (egui::Pos2, egui::Pos2) {
    let area = app.get_by_label("Terminal output").rect();
    (area.center() - egui::vec2(area.width() / 4.0, 0.0), area.center() + egui::vec2(area.width() / 4.0, 0.0))
}

fn pair(left: &str, right: &str) -> Option<Vec<Vec<String>>> {
    grid(&[&[left], &[right]])
}

fn grid(columns: &[&[&str]]) -> Option<Vec<Vec<String>>> {
    Some(columns.iter().map(|column| column.iter().map(|tab| tab.to_string()).collect()).collect())
}

#[test]
fn dragging_a_tab_onto_a_side_of_the_workspace_puts_it_beside_the_tab_on_show() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let _first = open_raw_tab(&mut app, "first");
    let _second = open_raw_tab(&mut app, "second");
    assert_eq!(app.state().active_title().as_deref(), Some("second"));
    let (_, right) = workspace_sides(&app);

    drag_tab(&mut app, "first", right);
    assert_eq!(app.state().split_titles(), pair("second", "first"));
    assert_eq!(app.state().active_title().as_deref(), Some("first"), "the dragged tab has the keyboard");
    assert_eq!(app.get_all_by_label("Terminal output").count(), 2);
    assert_eq!(app.state().tab_titles(), ["first", "second"], "the strip keeps its order");
}

#[test]
fn dragging_the_tab_on_show_puts_it_beside_the_one_shown_before() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let _first = open_raw_tab(&mut app, "first");
    let _second = open_raw_tab(&mut app, "second");
    let (left, _) = workspace_sides(&app);
    drag_tab(&mut app, "second", left);
    assert_eq!(app.state().split_titles(), pair("second", "first"));
}

#[test]
fn dropping_on_a_pane_of_a_pair_replaces_or_swaps_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness_sized(&dir, [1400.0, 700.0]);
    let _first = open_raw_tab(&mut app, "first");
    let _second = open_raw_tab(&mut app, "second");
    let _third = open_raw_tab(&mut app, "third");
    app.get_by_label("second").click();
    app.run_ok();
    let (left, right) = workspace_sides(&app);
    drag_tab(&mut app, "first", right);
    assert_eq!(app.state().split_titles(), pair("second", "first"));

    // A third tab takes the pane it lands on.
    drag_tab(&mut app, "third", left);
    assert_eq!(app.state().split_titles(), pair("third", "first"));

    // A tab of the pair dropped on the other pane swaps them.
    drag_tab(&mut app, "first", left);
    assert_eq!(app.state().split_titles(), pair("first", "third"));

    // Dropped on its own pane, nothing changes.
    drag_tab(&mut app, "first", left);
    assert_eq!(app.state().split_titles(), pair("first", "third"));
}

#[test]
fn dragging_along_the_strip_only_reorders_and_a_miss_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let _first = open_raw_tab(&mut app, "first");
    let _second = open_raw_tab(&mut app, "second");
    let to = app.get_by_label("second").rect().center();
    drag_tab(&mut app, "first", to);
    assert_eq!(app.state().tab_titles(), ["second", "first"]);
    assert_eq!(app.state().split_titles(), None);
    assert_eq!(app.state().active_title().as_deref(), Some("first"));

    // Let go over the sidebar: no pair, and the dragged tab stays selected.
    let sidebar = app.get_by_label("Filter saved sessions").rect().center();
    drag_tab(&mut app, "second", sidebar);
    assert_eq!(app.state().split_titles(), None);
    assert_eq!(app.state().active_title().as_deref(), Some("second"));
}

#[test]
fn a_window_too_narrow_for_two_panes_offers_no_drop() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness_sized(&dir, [600.0, 640.0]);
    let _first = open_raw_tab(&mut app, "first");
    let _second = open_raw_tab(&mut app, "second");
    let (_, right) = workspace_sides(&app);
    drag_tab(&mut app, "first", right);
    assert_eq!(app.state().split_titles(), None);
    assert_eq!(app.state().active_title().as_deref(), Some("first"));
}

#[test]
fn the_game_tab_never_joins_a_pair() {
    let dir = tempfile::tempdir().unwrap();
    // The game is hidden until found in About; start with it found.
    std::fs::write(dir.path().join("settings.json"), r#"{"invade": true}"#).unwrap();
    let mut app = harness(&dir);
    let _first = open_raw_tab(&mut app, "first");
    let (_, right) = workspace_sides(&app);
    app.get_by_label("Help").click();
    app.run_ok();
    app.get_by_label("About Snekkie").click();
    app.run_ok();
    app.get_by_role_and_label(Role::Button, "Invade").click();
    app.run_ok();
    let from = app.get_by_label("Invade").rect().center();
    app.hover_at(from);
    app.drag_at(from);
    app.run_ok();
    app.hover_at(right);
    app.run_ok();
    app.drop_at(right);
    app.run_ok();
    assert_eq!(app.state().split_titles(), None);
}

/// Near one edge of the pane showing this terminal's output.
fn edge_of(app: &Harness<'static, SnekkieApp>, index: usize, x: f32, y: f32) -> egui::Pos2 {
    let panes: Vec<_> = app.get_all_by_label("Terminal output").map(|node| node.rect()).collect();
    let pane = panes[index];
    pane.min + egui::vec2(pane.width() * x, pane.height() * y)
}

#[test]
fn tabs_arrange_up_to_four_across_and_two_down() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness_sized(&dir, [1900.0, 1000.0]);
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
    let _links: Vec<_> = names.iter().map(|name| open_raw_tab(&mut app, name)).collect();
    app.get_by_label("a").click();
    app.run_ok();

    // Across: each drop lands on the right edge of the last pane.
    let to = edge_of(&app, 0, 0.9, 0.5);
    drag_tab(&mut app, "b", to);
    let to = edge_of(&app, 1, 0.9, 0.5);
    drag_tab(&mut app, "c", to);
    let to = edge_of(&app, 2, 0.9, 0.5);
    drag_tab(&mut app, "d", to);
    assert_eq!(app.state().split_titles(), grid(&[&["a"], &["b"], &["c"], &["d"]]));
    assert_eq!(app.get_all_by_label("Terminal output").count(), 4);

    // Down: the bottom edge of each pane, in the order the panes are drawn.
    let to = edge_of(&app, 0, 0.5, 0.9);
    drag_tab(&mut app, "e", to);
    let to = edge_of(&app, 2, 0.5, 0.9);
    drag_tab(&mut app, "f", to);
    let to = edge_of(&app, 4, 0.5, 0.9);
    drag_tab(&mut app, "g", to);
    let to = edge_of(&app, 6, 0.5, 0.9);
    drag_tab(&mut app, "h", to);
    assert_eq!(app.state().split_titles(), grid(&[&["a", "e"], &["b", "f"], &["c", "g"], &["d", "h"]]));
    let panes: Vec<_> = app.get_all_by_label("Terminal output").map(|node| node.rect()).collect();
    assert_eq!(panes.len(), 8);
    for (index, pane) in panes.iter().enumerate() {
        for other in &panes[index + 1..] {
            assert!(!pane.intersects(*other), "{pane:?} overlaps {other:?}");
        }
    }

    // Full: a ninth tab can't make a fifth column, so it takes the pane.
    let to = edge_of(&app, 6, 0.95, 0.25);
    drag_tab(&mut app, "i", to);
    assert_eq!(app.state().split_titles(), grid(&[&["a", "e"], &["b", "f"], &["c", "g"], &["i", "h"]]));
    assert_eq!(app.state().active_title().as_deref(), Some("i"));

    // Only the active pane types: click one and it has the keyboard.
    let target = app.get_all_by_label("Terminal output").nth(1).unwrap().rect().center();
    app.hover_at(target);
    app.run_ok();
    app.drag_at(target);
    app.drop_at(target);
    app.run_ok();
    assert_eq!(app.state().active_title().as_deref(), Some("e"));

    // Its menu takes one tab out and the column closes up.
    app.get_by_label("e").click_secondary();
    app.run_ok();
    app.get_by_label("Take out of side by side").click();
    app.run_ok();
    assert_eq!(app.state().split_titles(), grid(&[&["a"], &["b", "f"], &["c", "g"], &["i", "h"]]));
}

#[test]
fn the_edit_program_saves_with_preferences_and_cancel_discards_it() {
    use snekkie::settings::SettingsStore;
    let dir = tempfile::tempdir().unwrap();
    let saved = || SettingsStore::new(dir.path().join("settings.json")).load().explorer_editor;
    let mut app = harness_sized(&dir, [1000.0, 640.0]);

    let type_program = |app: &mut Harness<'static, SnekkieApp>| {
        open_preferences(app);
        show_page(app, "Files");
        let field = app.get_by_role_and_label(Role::TextInput, "Open with");
        field.focus();
        field.type_text("my-editor");
        app.run_ok();
    };
    type_program(&mut app);
    app.get_by_label("Cancel").click();
    app.run_ok();
    assert_eq!(saved(), "");

    type_program(&mut app);
    app.get_by_label("Save changes").click();
    app.run_ok();
    assert_eq!(saved(), "my-editor");

    open_preferences(&mut app);
    show_page(&mut app, "Files");
    app.get_by_label("Use default app").click();
    app.run_ok();
    app.get_by_label("Save changes").click();
    app.run_ok();
    assert_eq!(saved(), "");
}

#[test]
fn tab_menu_shows_the_tunnels_window_for_an_ssh_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = harness(&dir);
    let unused = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = unused.local_addr().unwrap().port();
    drop(unused);
    let ctx = app.ctx.clone();
    app.state_mut().open_session(
        &ctx,
        snekkie::profiles::Profile {
            name: "lab-ssh".into(),
            kind: "ssh".into(),
            host: "127.0.0.1".into(),
            port,
            auth: "password".into(),
            tunnels: vec![snekkie::profiles::Tunnel { listen_port: 8080, port: 80, ..Default::default() }],
            ..Default::default()
        },
    );
    app.run_ok();
    app.get_by_label("OK").click();
    app.run_ok();
    app.get_by_label_contains("lab-ssh").click_secondary();
    app.run_ok();
    app.get_by_label("Tunnels…").click();
    app.run_ok();
    app.get_by_label("Tunnels — lab-ssh");
    app.get_by_label("Tunnels start once the session is connected.");
}
