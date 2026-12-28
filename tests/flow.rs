//! Beam's screens against the in-memory backend.

use cpz_beam::app::App;
use cpz_beam::backend::FakeBackend;
use cpz_beam::config::Config;
use gh0st_app::PickMode;
use gh0st_app::testing::Driver;
use std::fs;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cpz-beam-test-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn data_dir(root: &Path) -> PathBuf {
    let dir = root.join("home/.local/share/cpz-beam");
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn folder(root: &Path, name: &str) -> PathBuf {
    let dir = root.join("home").join(name);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn app_with(fake: FakeBackend, root: &Path) -> Driver {
    let dir = data_dir(root);
    let mut d = Driver::new(App::with_backend(Box::new(fake), dir));
    d.frame();
    d
}

fn save_config(root: &Path, cfg: &Config) {
    let dir = data_dir(root);
    cfg.save(&dir.join("config")).unwrap();
}

fn config(port: u16, enabled: bool, folders: Vec<PathBuf>) -> Config {
    Config {
        name: "Beam".into(),
        port,
        enabled,
        uuid: "00000000-0000-4000-8000-000000000001".into(),
        folders,
    }
}

#[test]
fn starts_off_without_folders_and_ignores_the_idle_clock() {
    let root = scratch("start");
    let fake = FakeBackend::new();
    let mut d = app_with(fake, &root);
    assert_eq!(d.title(), "Beam");
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    assert_eq!(d.idle_wakes(3000), 0, "Beam needs no timer while idle");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn saved_config_starts_sharing_when_enabled() {
    let root = scratch("autostart");
    let videos = folder(&root, "Videos");
    save_config(&root, &config(8500, true, vec![videos.clone()]));
    let fake = FakeBackend::new();
    let mut d = app_with(fake.clone(), &root);
    assert_eq!(fake.starts().len(), 1);
    assert_eq!(fake.starts()[0].folders, vec![videos.clone()]);
    // The server page shows the QR code and address, with no timer.
    d.keys("down\ndown\nenter");
    assert_eq!(d.title(), "Server");
    d.frame();
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    assert_eq!(d.idle_wakes(3000), 0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn disabled_config_stays_off() {
    let root = scratch("disabled");
    let videos = folder(&root, "Videos");
    save_config(&root, &config(8500, false, vec![videos]));
    let fake = FakeBackend::new();
    let mut d = app_with(fake.clone(), &root);
    assert!(fake.starts().is_empty());
    d.keys("down\ndown\nenter");
    assert_eq!(d.title(), "Server");
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn add_a_folder_shares_it_at_once() {
    let root = scratch("add");
    let videos = folder(&root, "Videos");
    let fake = FakeBackend::new();
    let mut d = app_with(fake.clone(), &root);
    d.keys("5");
    let picks = d.picks();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].mode, PickMode::Folder);
    d.answer_pick(Some(vec![videos.clone()]));
    d.frame();
    assert_eq!(fake.starts().len(), 1);
    assert_eq!(fake.starts()[0].folders, vec![videos.clone()]);
    assert_eq!(d.toast(), Some("Added Videos"));
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    let saved = Config::load(&data_dir(&root).join("config"));
    assert_eq!(saved.folders, vec![videos.clone()]);
    // Adding the same folder again is refused with a toast.
    d.keys("5");
    d.answer_pick(Some(vec![videos.clone()]));
    d.frame();
    assert_eq!(fake.starts().len(), 1);
    assert_eq!(d.toast(), Some("That folder is already shared."));
    // Cancelling the picker changes nothing.
    d.keys("5");
    d.answer_pick(None);
    d.frame();
    assert_eq!(fake.starts().len(), 1);
    // A path that is not a folder is refused.
    let file = root.join("home/not-a-folder.txt");
    fs::write(&file, b"x").unwrap();
    d.keys("5");
    d.answer_pick(Some(vec![file]));
    d.frame();
    assert_eq!(d.toast(), Some("That folder can't be opened."));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn sharing_toggle_stops_and_starts() {
    let root = scratch("toggle");
    let videos = folder(&root, "Videos");
    save_config(&root, &config(8500, true, vec![videos]));
    let fake = FakeBackend::new();
    let mut d = app_with(fake.clone(), &root);
    assert_eq!(fake.starts().len(), 1);
    d.keys("enter");
    assert_eq!(fake.stops(), 1);
    assert!(!Config::load(&data_dir(&root).join("config")).enabled);
    d.keys("enter");
    assert_eq!(fake.starts().len(), 2);
    assert!(Config::load(&data_dir(&root).join("config")).enabled);
    // Space in the menu does the same.
    d.keys("space");
    assert_eq!(fake.stops(), 2);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn folders_page_adds_and_removes() {
    let root = scratch("folders");
    let videos = folder(&root, "Videos");
    let music = folder(&root, "Music");
    let fake = FakeBackend::new();
    let mut d = app_with(fake.clone(), &root);
    d.keys("down\nenter");
    assert_eq!(d.title(), "Folders");
    d.frame();
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    d.keys("5");
    d.answer_pick(Some(vec![videos.clone()]));
    d.keys("5");
    d.answer_pick(Some(vec![music.clone()]));
    d.frame();
    assert_eq!(fake.starts().len(), 2);
    assert_eq!(d.title(), "Folders");
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    // Select Music, remove it and confirm.
    d.keys("down\ndown");
    d.keys("7");
    assert!(d.dialog().is_some());
    d.frame();
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    d.keys("enter");
    d.frame();
    assert_eq!(d.toast(), Some("Stopped sharing Music"));
    assert_eq!(
        Config::load(&data_dir(&root).join("config")).folders,
        vec![videos]
    );
    // Removing the last folder stops sharing.
    d.keys("7\nenter");
    d.frame();
    assert_eq!(fake.stops(), 1);
    assert!(
        Config::load(&data_dir(&root).join("config"))
            .folders
            .is_empty()
    );
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    // Esc goes back home.
    d.keys("esc");
    assert_eq!(d.title(), "Beam");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn remove_cancelled_keeps_the_folder() {
    let root = scratch("remove-cancel");
    let videos = folder(&root, "Videos");
    save_config(&root, &config(8500, true, vec![videos.clone()]));
    let fake = FakeBackend::new();
    let mut d = app_with(fake, &root);
    d.keys("down\nenter\ndown\n7\nesc");
    d.frame();
    assert_eq!(
        Config::load(&data_dir(&root).join("config")).folders,
        vec![videos]
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn settings_rename_and_port_restart_the_server() {
    let root = scratch("settings");
    let videos = folder(&root, "Videos");
    save_config(&root, &config(8500, true, vec![videos]));
    let fake = FakeBackend::new();
    let mut d = app_with(fake.clone(), &root);
    d.keys("down\ndown\ndown\nenter");
    assert_eq!(d.title(), "Settings");
    d.frame();
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    // Device name.
    d.keys("enter");
    assert!(d.dialog().is_some());
    for _ in 0.."Beam".len() {
        d.keys("backspace");
    }
    d.keys("type Living room\nenter");
    d.frame();
    assert!(d.dialog().is_none());
    assert_eq!(
        Config::load(&data_dir(&root).join("config")).name,
        "Living room"
    );
    assert_eq!(fake.starts().last().unwrap().name, "Living room");
    // Empty name is refused.
    d.keys("enter");
    for _ in 0.."Living room".len() {
        d.keys("backspace");
    }
    d.keys("enter");
    assert!(d.dialog().is_some());
    d.keys("esc");
    assert_eq!(
        Config::load(&data_dir(&root).join("config")).name,
        "Living room"
    );
    // Port: a bad value keeps the dialog open, a good one is saved.
    d.keys("down\nenter");
    for _ in 0.."8500".len() {
        d.keys("backspace");
    }
    d.keys("type 80\nenter");
    assert!(d.dialog().is_some());
    for _ in 0.."80".len() {
        d.keys("backspace");
    }
    d.keys("type 9000\nenter");
    d.frame();
    assert!(d.dialog().is_none());
    let saved = Config::load(&data_dir(&root).join("config"));
    assert_eq!(saved.port, 9000);
    assert_eq!(fake.starts().last().unwrap().port, 9000);
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    // Esc goes back home.
    d.keys("esc");
    assert_eq!(d.title(), "Beam");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn server_error_and_network_change() {
    let root = scratch("error");
    let videos = folder(&root, "Videos");
    save_config(&root, &config(8500, true, vec![videos.clone()]));
    let fake = FakeBackend::failing("Port 8500 is already in use. Pick another in Settings.");
    let mut d = app_with(fake.clone(), &root);
    d.keys("down\ndown\nenter");
    d.frame();
    assert_eq!(d.title(), "Server");
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    d.keys("esc\nesc");
    // The home row marks the error.
    d.network_changed();
    assert_eq!(fake.starts().len(), 2, "network change retries the server");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn starting_and_off_pages_keep_the_rules() {
    let root = scratch("starting");
    let videos = folder(&root, "Videos");
    save_config(&root, &config(8500, true, vec![videos.clone()]));
    let mut d = app_with(FakeBackend::starting(), &root);
    d.keys("down\ndown\nenter");
    d.frame();
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    let _ = fs::remove_dir_all(root);

    let root = scratch("off");
    save_config(&root, &config(8500, false, vec![videos]));
    let mut d = app_with(FakeBackend::new(), &root);
    d.keys("down\ndown\nenter");
    d.frame();
    assert!(d.lint().is_empty(), "{:?}", d.lint());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn home_and_menu_keep_the_rules_in_every_palette() {
    let root = scratch("palettes");
    let videos = folder(&root, "Videos");
    let movies = folder(&root, "Films");
    save_config(&root, &config(8500, true, vec![videos, movies]));
    let mut d = app_with(FakeBackend::new(), &root);
    for palette in gh0st_app::gfx::theme::PALETTES {
        d.palette(palette.name);
        d.frame();
        assert!(d.lint().is_empty(), "{}: {:?}", palette.name, d.lint());
    }
    let _ = fs::remove_dir_all(root);
}

#[test]
fn desktop_entry_runs_in_the_background_with_network() {
    let desktop =
        fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/cpz-beam.desktop")).unwrap();
    assert!(desktop.contains("X-Gh0st-Background=true"));
    assert!(desktop.contains("X-Gh0st-Permissions=network"));
    assert!(desktop.contains("X-Gh0st-SDK=1"));
    assert!(desktop.contains("Exec=/usr/share/APPLaunch/bin/cpz-beam"));
}
