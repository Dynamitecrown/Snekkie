//! Network Farm's hidden switch inside the real app, headless.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use snekkie::ui::{Paths, SnekkieApp};

fn frames(app: &mut Harness<'static, SnekkieApp>, n: usize) {
    for _ in 0..n {
        app.step();
    }
}

fn open_about(app: &mut Harness<'static, SnekkieApp>) {
    app.get_by_label("Help").click();
    frames(app, 3);
    app.get_by_role_and_label(Role::Button, "About Snekkie").click();
    frames(app, 3);
}

#[test]
fn seven_clicks_on_the_version_reveal_the_farm_switch() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths { sessions: dir.path().join("sessions.json"), settings: dir.path().join("settings.json") };
    let mut app = Harness::builder()
        .with_size([1000.0, 700.0])
        .build_eframe(move |_| SnekkieApp::with_port_lister(paths, Vec::new));
    app.run_ok();

    app.get_by_label("Help").click();
    frames(&mut app, 3);
    assert!(app.query_by_label("Network Farm").is_none(), "hidden from the menu while off");
    app.key_press(egui::Key::Escape);
    frames(&mut app, 2);

    open_about(&mut app);
    let version = format!("Snekkie {}", env!("CARGO_PKG_VERSION"));
    for _ in 0..6 {
        app.get_by_label(&version).click();
        frames(&mut app, 2);
    }
    assert!(app.query_by_label("Network Farm").is_none(), "six clicks are not enough");
    app.get_by_label(&version).click();
    frames(&mut app, 2);
    app.get_by_role_and_label(Role::CheckBox, "Network Farm").click();
    frames(&mut app, 4);

    let settings = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(settings.contains("\"network_farm\": true"), "the switch is saved");
    assert!(app.query_by_label("FIELD").is_some(), "the farm opens");
    assert!(!dir.path().join("farm.json").exists(), "nothing written until something happens");

    // Plant a free radish: the farm saves to farm.json.
    app.query_all_by_label_contains("empty").next().unwrap().click();
    frames(&mut app, 3);
    let farm = std::fs::read_to_string(dir.path().join("farm.json")).unwrap();
    assert!(farm.contains("radish"), "{farm}");

    // Once on, the switch shows straight away and turns the farm off again.
    open_about(&mut app);
    app.get_by_role_and_label(Role::CheckBox, "Network Farm").click();
    frames(&mut app, 4);
    assert!(app.query_by_label("FIELD").is_none());
    let settings = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(settings.contains("\"network_farm\": false"));
    assert!(dir.path().join("farm.json").exists(), "turning it off keeps the farm");
}
