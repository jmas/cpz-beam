//! Beam's screens: sharing, folders, server address and settings.

use crate::backend::{Backend, RealBackend, ServerState};
use crate::config::{self, Config};
use crate::format;
use gh0st_app::prelude::*;
use gh0st_app::{Pick, PickSpec};
use std::fs;
use std::path::PathBuf;

const CMD_ADD: u32 = 1;
const CMD_SERVER: u32 = 2;
const CMD_SETTINGS: u32 = 3;
const CMD_TOGGLE: u32 = 4;
const CMD_REMOVE: u32 = 5;

const ASK_REMOVE: u32 = 1;
const ASK_NAME: u32 = 2;
const ASK_PORT: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Screen {
    Home,
    Folders,
    Server,
    Settings,
}

pub struct App {
    backend: Box<dyn Backend>,
    screen: Screen,
    home_list: List,
    folder_list: List,
    settings_list: List,
    cfg: Config,
    data_dir: PathBuf,
    home: PathBuf,
    pending_remove: Option<usize>,
}

impl App {
    pub fn new() -> App {
        App::with_backend(Box::new(RealBackend::new()), PathBuf::new())
    }

    pub fn with_backend(backend: Box<dyn Backend>, data_dir: PathBuf) -> App {
        App {
            backend,
            screen: Screen::Home,
            home_list: List::new(),
            folder_list: List::stopping(),
            settings_list: List::new(),
            cfg: Config::default(),
            data_dir,
            home: PathBuf::new(),
            pending_remove: None,
        }
    }

    fn config_path(&self) -> PathBuf {
        self.data_dir.join("config")
    }

    fn save(&self, cx: &mut Cx) -> bool {
        if let Err(e) = self.cfg.save(&self.config_path()) {
            eprintln!("cpz-beam: saving settings: {e}");
            cx.toast_tone(Tone::Critical, "Couldn't save settings.");
            return false;
        }
        true
    }

    fn apply(&mut self, cx: &mut Cx) {
        if self.cfg.enabled && !self.cfg.folders.is_empty() {
            self.backend.start(cx, &self.cfg.server());
        } else {
            self.backend.stop(cx);
        }
    }

    fn save_and_apply(&mut self, cx: &mut Cx) {
        if self.save(cx) {
            self.apply(cx);
        }
    }

    fn toggle_sharing(&mut self, cx: &mut Cx) {
        if self.cfg.folders.is_empty() {
            return;
        }
        self.cfg.enabled = !self.cfg.enabled;
        self.save_and_apply(cx);
    }

    fn selected_folder(&self) -> Option<usize> {
        let row = self.folder_list.selected();
        if row == 0 {
            return None;
        }
        let idx = row - 1;
        (idx < self.cfg.folders.len()).then_some(idx)
    }

    fn sync_lists(&mut self) {
        self.home_list.set_len(4);
        self.folder_list.set_len(1 + self.cfg.folders.len());
        self.settings_list.set_len(2);
        let max_folder = self.cfg.folders.len();
        if self.folder_list.selected() > max_folder {
            self.folder_list.select(max_folder);
        }
    }

    fn open(&mut self, screen: Screen) {
        self.screen = screen;
        self.pending_remove = None;
        self.sync_lists();
    }

    fn pick_folder(&mut self, cx: &mut Cx) {
        cx.pick(PickSpec::folder().starting_in(&self.home));
    }

    fn ask_remove(&mut self, cx: &mut Cx) {
        let Some(idx) = self.selected_folder() else {
            return;
        };
        let Some(path) = self.cfg.folders.get(idx) else {
            return;
        };
        self.pending_remove = Some(idx);
        let line = format!("{}. Files stay on the card.", format::folder_name(path));
        cx.ask(
            ASK_REMOVE,
            Dialog::confirm("Stop sharing this folder?", &line).yes("remove"),
        );
    }

    fn ask_name(&self, cx: &mut Cx) {
        cx.ask(
            ASK_NAME,
            Dialog::text("Device name", "Name")
                .value(&self.cfg.name)
                .yes("save"),
        );
    }

    fn ask_port(&self, cx: &mut Cx) {
        let port = self.cfg.port.to_string();
        cx.ask(
            ASK_PORT,
            Dialog::text("Port", "8500").value(&port).yes("save"),
        );
    }

    fn draw_home(&self, ui: &mut Ui) {
        let has = !self.cfg.folders.is_empty();
        let sharing = self.cfg.enabled && has;
        let count = self.cfg.folders.len().to_string();
        let state = self.backend.state();
        let mut toggle = Row::toggle("Sharing", sharing).icon("wifi");
        if !has {
            toggle = toggle.disabled("add a folder first");
        }
        let mut server = Row::link("Server").value(state.word()).icon("server");
        if matches!(state, ServerState::Error(_)) {
            server = server.danger();
        }
        let rows = [
            toggle,
            Row::link("Folders").value(&count).icon("folder"),
            server,
            Row::link("Settings").icon("settings"),
        ];
        ui.list(&self.home_list, &rows);
    }

    fn draw_folders(&self, ui: &mut Ui) {
        let names: Vec<String> = self
            .cfg
            .folders
            .iter()
            .map(|path| format::folder_name(path))
            .collect();
        let mut rows = Vec::with_capacity(names.len() + 1);
        rows.push(Row::link("Add folder").icon("folder-plus"));
        for name in &names {
            rows.push(Row::text(name).icon("folder"));
        }
        ui.list(&self.folder_list, &rows);
    }

    fn draw_server(&self, ui: &mut Ui) {
        let state = self.backend.state();
        match &state {
            ServerState::Running(url) => {
                let shown = url.trim_start_matches("http://").trim_end_matches('/');
                ui.note("Open the address or pick Beam on TV.");
                ui.qr(
                    url,
                    &[("Address", shown), ("Device", self.cfg.name.as_str())],
                );
            }
            ServerState::Starting => ui.message("clock", "Starting sharing"),
            ServerState::Error(message) => ui.notice(
                "triangle-alert",
                Some(Tone::Critical),
                "Couldn't start sharing",
                message,
                &[],
            ),
            ServerState::Off => ui.notice(
                "wifi-off",
                None,
                "Sharing is off",
                "Turn on Sharing to open folders on other devices.",
                &[],
            ),
        }
    }

    fn draw_settings(&self, ui: &mut Ui) {
        let port = self.cfg.port.to_string();
        let rows = [
            Row::link("Device name").value(&self.cfg.name).icon("tag"),
            Row::link("Port").value(&port).icon("network"),
        ];
        ui.list(&self.settings_list, &rows);
        ui.note("Beam keeps sharing behind other apps and with the screen off.");
    }
}

impl Default for App {
    fn default() -> App {
        App::new()
    }
}

impl Page for App {
    fn title(&self) -> &str {
        match self.screen {
            Screen::Home => "Beam",
            Screen::Folders => "Folders",
            Screen::Server => "Server",
            Screen::Settings => "Settings",
        }
    }

    fn icon(&self) -> &str {
        "wifi"
    }

    fn can_back(&self) -> bool {
        self.screen != Screen::Home
    }

    fn about(&self) -> &str {
        "Beam shares a folder's videos, music and photos with TVs, phones and computers on your Wi-Fi. Pick Beam in a TV's media list or open the address from the Server page in a browser."
    }

    fn bars(&self) -> Bars {
        match self.screen {
            Screen::Home => Bars::top()
                .chip(5, Chip::new("folder-plus", "Add").runs(CMD_ADD))
                .chip(7, Chip::new("qr-code", "QR").runs(CMD_SERVER)),
            Screen::Folders => Bars::top()
                .chip(5, Chip::new("folder-plus", "Add").runs(CMD_ADD))
                .chip(
                    7,
                    Chip::new("trash-2", "Remove")
                        .runs(CMD_REMOVE)
                        .danger()
                        .disabled(self.selected_folder().is_none()),
                ),
            _ => Bars::top(),
        }
    }

    fn commands(&self, c: &mut Commands) {
        match self.screen {
            Screen::Home => {
                let has = !self.cfg.folders.is_empty();
                c.group("Sharing");
                c.add(Command::action(CMD_ADD, "Add folder").keys("a").opens());
                c.add(
                    Command::toggle(CMD_TOGGLE, "Sharing", self.cfg.enabled && has)
                        .keys("space")
                        .enabled(has),
                );
                c.group("Beam");
                c.add(
                    Command::action(CMD_SERVER, "Server address")
                        .keys("i")
                        .opens(),
                );
                c.add(Command::action(CMD_SETTINGS, "Settings").keys("s").opens());
            }
            Screen::Folders => {
                let can = self.selected_folder().is_some();
                c.group("Folders");
                c.add(Command::action(CMD_ADD, "Add folder").keys("a").opens());
                c.add(
                    Command::action(CMD_REMOVE, "Remove folder")
                        .keys("r")
                        .opens()
                        .enabled(can),
                );
            }
            _ => {}
        }
    }

    fn start(&mut self, cx: &mut Cx) {
        let dir = if self.data_dir.as_os_str().is_empty() {
            cx.data_dir()
        } else {
            self.data_dir.clone()
        };
        self.home = config::roots(&dir);
        self.data_dir = dir;
        let _ = fs::create_dir_all(&self.data_dir);
        self.cfg = Config::load(&self.config_path());
        self.sync_lists();
        if self.cfg.enabled && !self.cfg.folders.is_empty() {
            self.backend.start(cx, &self.cfg.server());
        }
    }

    fn stop(&mut self, cx: &mut Cx) {
        self.backend.stop(cx);
    }

    fn ready(&mut self, watch: Watch, cx: &mut Cx) {
        if self.backend.on_ready(watch, cx) {
            cx.redraw();
        }
    }

    fn exited(&mut self, pid: i32, _code: Option<i32>, cx: &mut Cx) {
        if !self.backend.on_exited(pid, cx) {
            return;
        }
        if self.cfg.enabled
            && !self.cfg.folders.is_empty()
            && self.backend.state() == ServerState::Off
        {
            self.cfg.enabled = false;
            let _ = self.save(cx);
            cx.toast_tone(Tone::Warning, "Sharing stopped.");
        }
        cx.redraw();
    }

    fn job(&mut self, job: Job, event: JobEvent, cx: &mut Cx) {
        let _ = cx;
        if self.backend.on_job(job, event) {
            cx.redraw();
        }
    }

    fn network_changed(&mut self, cx: &mut Cx) {
        if self.cfg.enabled && !self.cfg.folders.is_empty() {
            self.apply(cx);
        }
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        match self.screen {
            Screen::Home => match self.home_list.key(key) {
                Some(Action::Open(0) | Action::Change(0, _)) => self.toggle_sharing(cx),
                Some(Action::Open(1)) => self.open(Screen::Folders),
                Some(Action::Open(2)) => self.open(Screen::Server),
                Some(Action::Open(3)) => self.open(Screen::Settings),
                _ => {}
            },
            Screen::Folders => {
                if let Some(Action::Open(0)) = self.folder_list.key(key) {
                    self.pick_folder(cx);
                }
            }
            Screen::Settings => match self.settings_list.key(key) {
                Some(Action::Open(0)) => self.ask_name(cx),
                Some(Action::Open(1)) => self.ask_port(cx),
                _ => {}
            },
            Screen::Server => {}
        }
    }

    fn back(&mut self, _cx: &mut Cx) -> bool {
        if self.screen == Screen::Home {
            return true;
        }
        self.screen = Screen::Home;
        self.pending_remove = None;
        false
    }

    fn command(&mut self, id: u32, _step: Step, cx: &mut Cx) {
        match id {
            CMD_ADD => self.pick_folder(cx),
            CMD_SERVER => self.open(Screen::Server),
            CMD_SETTINGS => self.open(Screen::Settings),
            CMD_TOGGLE => self.toggle_sharing(cx),
            CMD_REMOVE => self.ask_remove(cx),
            _ => {}
        }
    }

    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        match id {
            ASK_REMOVE => {
                let target = self.pending_remove.take();
                if matches!(answer, Answer::Yes(_))
                    && let Some(idx) = target
                    && let Some(path) = self.cfg.remove_folder(idx)
                {
                    let name = format::folder_name(&path);
                    self.save_and_apply(cx);
                    self.sync_lists();
                    cx.toast(&format!("Stopped sharing {name}"));
                }
            }
            ASK_NAME => {
                let Answer::Yes(text) = answer else {
                    return;
                };
                let name = config::clean_name(&text);
                if name.is_empty() {
                    cx.ask(
                        ASK_NAME,
                        Dialog::text("Device name", "Name")
                            .value(&text)
                            .error("Enter a device name.")
                            .yes("save"),
                    );
                    return;
                }
                if name != self.cfg.name {
                    self.cfg.name = name;
                    if self.save(cx) {
                        self.apply(cx);
                    }
                }
            }
            ASK_PORT => {
                let Answer::Yes(text) = answer else {
                    return;
                };
                match format::parse_port(&text) {
                    Some(port) => {
                        if port != self.cfg.port {
                            self.cfg.port = port;
                            if self.save(cx) {
                                self.apply(cx);
                            }
                        }
                    }
                    None => {
                        cx.ask(
                            ASK_PORT,
                            Dialog::text("Port", "8500")
                                .value(&text)
                                .error("Use a port from 1024 to 65535.")
                                .yes("save"),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    fn picked(&mut self, _pick: Pick, paths: Option<Vec<PathBuf>>, cx: &mut Cx) {
        let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
            return;
        };
        match fs::metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            _ => {
                cx.toast_tone(Tone::Critical, "That folder can't be opened.");
                return;
            }
        }
        if !self.cfg.add_folder(&path) {
            cx.toast("That folder is already shared.");
            return;
        }
        let name = format::folder_name(&path);
        self.save_and_apply(cx);
        self.sync_lists();
        cx.toast(&format!("Added {name}"));
    }

    fn detail(&self) -> Vec<(&str, String)> {
        if self.screen == Screen::Folders
            && let Some(idx) = self.selected_folder()
            && let Some(path) = self.cfg.folders.get(idx)
        {
            return vec![("Path", format::abbreviate_home(path, &self.home))];
        }
        Vec::new()
    }

    fn draw(&self, ui: &mut Ui) {
        match self.screen {
            Screen::Home => self.draw_home(ui),
            Screen::Folders => self.draw_folders(ui),
            Screen::Server => self.draw_server(ui),
            Screen::Settings => self.draw_settings(ui),
        }
    }
}
