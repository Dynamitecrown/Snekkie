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
    assert!(app.query_by_label("Invade").is_none(), "Invade is hidden too");
    app.key_press(egui::Key::Escape);
    frames(&mut app, 2);

    open_about(&mut app);
    let version = format!("Snekkie {}", env!("CARGO_PKG_VERSION"));
    assert!(app.query_by_label("Invade").is_none(), "no Invade button until found");
    for _ in 0..4 {
        app.get_by_label(&version).click();
        frames(&mut app, 2);
    }
    assert!(app.query_by_label("Invade").is_none(), "four clicks are not enough");
    app.get_by_label(&version).click();
    frames(&mut app, 2);
    assert!(app.query_by_role_and_label(Role::CheckBox, "Invade").is_some(), "five reveal Invade");
    app.get_by_label(&version).click();
    frames(&mut app, 2);
    assert!(app.query_by_label("Network Farm").is_none(), "six clicks are not enough for the farm");
    app.get_by_label(&version).click();
    frames(&mut app, 2);
    app.get_by_role_and_label(Role::CheckBox, "Network Farm").click();
    frames(&mut app, 4);

    let settings = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(settings.contains("\"network_farm\": true"), "the switch is saved");
    assert!(app.query_by_label("FIELDS").is_some(), "the farm opens");
    assert_eq!(app.state().workspace_titles(), ["Network Farm"], "as a tab, like Invade");
    assert_eq!(app.state().active_title().as_deref(), Some("Network Farm"));
    let farm = std::fs::read_to_string(dir.path().join("farm.json")).unwrap();
    assert!(farm.contains("\"orders_day\""), "opening posts the day's orders: {farm}");
    assert!(app.query_by_label("ORDERS  (0 filled)").is_some());

    // Plant a free radish: the farm saves to farm.json.
    app.query_all_by_label_contains("empty").next().unwrap().click();
    frames(&mut app, 3);
    let farm = std::fs::read_to_string(dir.path().join("farm.json")).unwrap();
    assert!(farm.contains("radish"), "{farm}");

    // Closing the tab keeps the farm on; Help reopens it.
    app.get_by_label("×").click();
    frames(&mut app, 3);
    assert!(app.state().workspace_titles().is_empty());
    app.get_by_label("Help").click();
    frames(&mut app, 3);
    app.get_by_role_and_label(Role::Button, "Network Farm").click();
    frames(&mut app, 3);
    assert_eq!(app.state().workspace_titles(), ["Network Farm"]);

    // Once on, the switch shows straight away and turns the farm off again.
    open_about(&mut app);
    app.get_by_role_and_label(Role::CheckBox, "Network Farm").click();
    frames(&mut app, 4);
    assert!(app.query_by_label("FIELDS").is_none());
    assert!(app.state().workspace_titles().is_empty(), "turning it off closes the tab");
    let settings = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(settings.contains("\"network_farm\": false"));
    assert!(dir.path().join("farm.json").exists(), "turning it off keeps the farm");
}

#[test]
fn five_clicks_reveal_invade_which_then_lives_in_help() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths { sessions: dir.path().join("sessions.json"), settings: dir.path().join("settings.json") };
    let mut app = Harness::builder()
        .with_size([1000.0, 700.0])
        .build_eframe(move |_| SnekkieApp::with_port_lister(paths, Vec::new));
    app.run_ok();
    open_about(&mut app);
    let version = format!("Snekkie {}", env!("CARGO_PKG_VERSION"));
    for _ in 0..5 {
        app.get_by_label(&version).click();
        frames(&mut app, 2);
    }
    app.get_by_role_and_label(Role::CheckBox, "Invade").click();
    frames(&mut app, 4);
    let settings = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    assert!(settings.contains("\"invade\": true"), "the switch is saved");
    assert_eq!(app.state().active_title().as_deref(), Some("Invade"), "turning it on opens the game");

    app.get_by_label("Help").click();
    frames(&mut app, 3);
    app.get_by_role_and_label(Role::Button, "Invade").click();
    frames(&mut app, 3);
    assert_eq!(app.state().workspace_titles(), ["Invade"], "Help shows the one game tab");

    open_about(&mut app);
    app.get_by_role_and_label(Role::CheckBox, "Invade").click();
    frames(&mut app, 4);
    assert!(app.state().workspace_titles().is_empty(), "off closes its tab");
    app.get_by_label("Help").click();
    frames(&mut app, 3);
    assert!(app.query_by_label("Invade").is_none(), "and hides it again");
}

#[test]
fn github_sync_lives_in_settings_and_never_names_the_games() {
    let dir = tempfile::tempdir().unwrap();
    let paths = Paths { sessions: dir.path().join("sessions.json"), settings: dir.path().join("settings.json") };
    let mut app = Harness::builder()
        .with_size([1000.0, 700.0])
        .build_eframe(move |_| SnekkieApp::with_port_lister(paths, Vec::new));
    app.run_ok();
    app.get_by_label("Settings").click();
    frames(&mut app, 3);
    app.get_by_role_and_label(Role::Button, "GitHub sync…").click();
    frames(&mut app, 3);
    app.get_by_label_contains("saved sessions, snippets and app data");
    for hidden in ["farm", "Farm", "Invade", "game"] {
        assert!(app.query_by_label_contains(hidden).is_none(), "the sync window gives the easter eggs away: {hidden}");
    }
    assert!(
        app.query_by_label("Sign in with GitHub").is_some() || app.query_by_label("Signed in to GitHub.").is_some(),
        "the window offers sign-in or shows it"
    );
}
