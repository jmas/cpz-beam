//! Beam's screens into mockups/cpz-beam.
//!
//!     cargo run --example mockups

use cpz_beam::app::App;
use cpz_beam::backend::FakeBackend;
use cpz_beam::config::Config;
use gh0st_app::testing::Driver;
use std::fs;
use std::path::{Path, PathBuf};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cpz-beam-mockups-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let data = dir.join("home/.local/share/cpz-beam");
    fs::create_dir_all(&data).unwrap();
    data
}

fn save_config(data: &Path, enabled: bool) {
    let cfg = Config {
        name: "Beam".into(),
        port: 8500,
        enabled,
        uuid: "00000000-0000-4000-8000-000000000001".into(),
        folders: vec![PathBuf::from("/srv/Videos"), PathBuf::from("/srv/Films")],
    };
    cfg.save(&data.join("config")).unwrap();
}

fn app(fake: FakeBackend, data: &Path) -> Driver {
    let mut d = Driver::new(App::with_backend(Box::new(fake), data.to_path_buf()));
    d.frame();
    d
}

fn each_scene(mut each: impl FnMut(&str, &mut Driver)) {
    let scenes: &[(&str, &str)] = &[
        ("01-home", "home"),
        ("02-folders", "folders"),
        ("03-server", "server"),
        ("04-settings", "settings"),
        ("05-remove-dialog", "remove"),
        ("06-off", "off"),
        ("07-error", "error"),
        ("08-starting", "starting"),
    ];
    for &(name, kind) in scenes {
        let data = scratch(name);
        match kind {
            "home" => {
                save_config(&data, true);
                let mut d = app(FakeBackend::new(), &data);
                each(name, &mut d);
            }
            "folders" => {
                save_config(&data, true);
                let mut d = app(FakeBackend::new(), &data);
                d.keys("down\nenter");
                d.frame();
                each(name, &mut d);
            }
            "server" => {
                save_config(&data, true);
                let mut d = app(FakeBackend::new(), &data);
                d.keys("down\ndown\nenter");
                d.frame();
                each(name, &mut d);
            }
            "settings" => {
                save_config(&data, true);
                let mut d = app(FakeBackend::new(), &data);
                d.keys("down\ndown\ndown\nenter");
                d.frame();
                each(name, &mut d);
            }
            "remove" => {
                save_config(&data, true);
                let mut d = app(FakeBackend::new(), &data);
                d.keys("down\nenter\ndown\n7");
                d.frame();
                each(name, &mut d);
            }
            "off" => {
                save_config(&data, false);
                let mut d = app(FakeBackend::new(), &data);
                d.keys("down\ndown\nenter");
                d.frame();
                each(name, &mut d);
            }
            "error" => {
                save_config(&data, true);
                let fake =
                    FakeBackend::failing("Port 8500 is already in use. Pick another in Settings.");
                let mut d = app(fake, &data);
                d.keys("down\ndown\nenter");
                d.frame();
                each(name, &mut d);
            }
            "starting" => {
                save_config(&data, true);
                let mut d = app(FakeBackend::starting(), &data);
                d.keys("down\ndown\nenter");
                d.frame();
                each(name, &mut d);
            }
            _ => {}
        }
        let _ = fs::remove_dir_all(data.ancestors().nth(4).unwrap_or(&data));
    }
}

fn main() {
    let out = PathBuf::from("mockups/cpz-beam");
    fs::create_dir_all(&out).unwrap();
    each_scene(|name, d| {
        d.save(&out.join(format!("{name}.png"))).unwrap();
    });
    println!("wrote {}", out.display());
}

#[test]
fn every_scene_keeps_the_design_rules() {
    let mut found = Vec::new();
    each_scene(|name, d| {
        for p in gh0st_app::gfx::theme::PALETTES {
            d.palette(p.name);
            found.extend(
                d.lint()
                    .into_iter()
                    .map(|f| format!("{name} {}: {f}", p.name)),
            );
        }
    });
    assert!(found.is_empty(), "{found:#?}");
}
