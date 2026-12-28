//! The server helper: the app starts the same binary with `--serve` and
//! talks to it through its output pipe. Tests use a fake.

use gh0st_app::prelude::{Cx, JobEvent, Watch};
use std::io;
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{ChildStdout, Command, Stdio};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerConfig {
    pub name: String,
    pub uuid: String,
    pub port: u16,
    pub folders: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerState {
    Off,
    Starting,
    Running(String),
    Error(String),
}

impl ServerState {
    pub fn word(&self) -> &'static str {
        match self {
            ServerState::Off => "Off",
            ServerState::Starting => "Starting",
            ServerState::Running(_) => "On",
            ServerState::Error(_) => "Error",
        }
    }

    pub fn url(&self) -> Option<&str> {
        match self {
            ServerState::Running(url) => Some(url),
            _ => None,
        }
    }
}

pub trait Backend {
    fn state(&self) -> ServerState;
    fn start(&mut self, cx: &mut Cx, cfg: &ServerConfig);
    fn stop(&mut self, cx: &mut Cx);
    fn on_ready(&mut self, watch: Watch, cx: &mut Cx) -> bool;
    fn on_exited(&mut self, pid: i32, cx: &mut Cx) -> bool;
    fn on_job(&mut self, _job: gh0st_app::Job, _event: JobEvent) -> bool {
        false
    }
}

pub struct RealBackend {
    state: ServerState,
    pid: Option<i32>,
    out: Option<ChildStdout>,
    watch: Option<Watch>,
    buf: Vec<u8>,
}

impl RealBackend {
    pub fn new() -> RealBackend {
        RealBackend {
            state: ServerState::Off,
            pid: None,
            out: None,
            watch: None,
            buf: Vec::new(),
        }
    }

    fn spawn_args(cfg: &ServerConfig) -> Vec<String> {
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "cpz-beam".into());
        let mut args = vec![
            exe,
            "--serve".into(),
            "--name".into(),
            cfg.name.clone(),
            "--uuid".into(),
            cfg.uuid.clone(),
            "--port".into(),
            cfg.port.to_string(),
        ];
        for folder in &cfg.folders {
            args.push("--folder".into());
            args.push(folder.to_string_lossy().into_owned());
        }
        args
    }

    fn handle_line(&mut self, line: &str) -> bool {
        if let Some(url) = line.strip_prefix("ready ") {
            let url = url.trim().to_string();
            if self.state != ServerState::Running(url.clone()) {
                self.state = ServerState::Running(url);
                return true;
            }
        } else if let Some(message) = line.strip_prefix("error ") {
            let message = message.trim().to_string();
            if self.state != ServerState::Error(message.clone()) {
                self.state = ServerState::Error(message);
                return true;
            }
        }
        false
    }
}

fn set_nonblocking(fd: i32) {
    // SAFETY: fcntl only reads and updates flags on an open fd.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL, 0);
        if flags >= 0 {
            let _ = libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}

impl Backend for RealBackend {
    fn state(&self) -> ServerState {
        self.state.clone()
    }

    fn start(&mut self, cx: &mut Cx, cfg: &ServerConfig) {
        self.stop(cx);
        self.state = ServerState::Starting;
        let args = Self::spawn_args(cfg);
        let mut command = Command::new(&args[0]);
        command
            .args(&args[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(target_os = "linux")]
        {
            // SAFETY: prctl and getppid are async-signal-safe between
            // fork and exec. The helper exits when its app does.
            unsafe {
                command.pre_exec(|| {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                    if libc::getppid() == 1 {
                        return Err(io::Error::other("parent exited"));
                    }
                    Ok(())
                });
            }
        }
        match command.spawn() {
            Ok(mut child) => {
                let pid = child.id() as i32;
                let Some(out) = child.stdout.take() else {
                    self.state = ServerState::Error("Couldn't start the server.".into());
                    return;
                };
                let fd = out.as_raw_fd();
                set_nonblocking(fd);
                let watch = cx.watch(fd);
                cx.adopt(pid);
                self.pid = Some(pid);
                self.out = Some(out);
                self.watch = Some(watch);
                self.buf.clear();
            }
            Err(e) => {
                eprintln!("cpz-beam: couldn't start the server helper: {e}");
                self.state = ServerState::Error("Couldn't start the server.".into());
            }
        }
    }

    fn stop(&mut self, cx: &mut Cx) {
        if let Some(watch) = self.watch.take() {
            cx.unwatch(watch);
        }
        self.out = None;
        if let Some(pid) = self.pid.take() {
            // SAFETY: we started this child and still own its pid until reaped.
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
        }
        self.buf.clear();
        self.state = ServerState::Off;
    }

    fn on_ready(&mut self, watch: Watch, cx: &mut Cx) -> bool {
        if self.watch != Some(watch) {
            return false;
        }
        let Some(out) = self.out.as_ref() else {
            return false;
        };
        let fd = out.as_raw_fd();
        let mut got = false;
        let mut eof = false;
        loop {
            let mut chunk = [0u8; 1024];
            // SAFETY: reads into a buffer of its own length.
            let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
            if n > 0 {
                self.buf.extend_from_slice(&chunk[..n as usize]);
                got = true;
                continue;
            }
            if n == 0 {
                eof = true;
                break;
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::WouldBlock {
                break;
            }
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            eof = true;
            break;
        }
        if eof {
            if let Some(watch) = self.watch.take() {
                cx.unwatch(watch);
            }
            self.out = None;
        }
        if !got {
            return false;
        }
        let mut changed = false;
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end_matches(['\r', '\n']);
            changed |= self.handle_line(text);
        }
        changed
    }

    fn on_exited(&mut self, pid: i32, cx: &mut Cx) -> bool {
        if self.pid != Some(pid) {
            return false;
        }
        self.pid = None;
        if let Some(watch) = self.watch.take() {
            cx.unwatch(watch);
        }
        self.out = None;
        self.buf.clear();
        match &self.state {
            ServerState::Starting => {
                self.state = ServerState::Error("The server stopped before it was ready.".into());
                true
            }
            ServerState::Running(_) => {
                self.state = ServerState::Off;
                true
            }
            _ => false,
        }
    }
}

impl Default for RealBackend {
    fn default() -> Self {
        RealBackend::new()
    }
}

/// An in-memory backend for tests and mockups.
#[derive(Clone)]
pub struct FakeBackend {
    inner: std::sync::Arc<std::sync::Mutex<FakeData>>,
}

struct FakeData {
    state: ServerState,
    url: String,
    fail: Option<String>,
    stay_starting: bool,
    starts: Vec<ServerConfig>,
    stops: usize,
}

impl FakeBackend {
    fn lock(&self) -> std::sync::MutexGuard<'_, FakeData> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn new() -> FakeBackend {
        FakeBackend {
            inner: std::sync::Arc::new(std::sync::Mutex::new(FakeData {
                state: ServerState::Off,
                url: "http://192.168.1.20:8500/".into(),
                fail: None,
                stay_starting: false,
                starts: Vec::new(),
                stops: 0,
            })),
        }
    }

    pub fn failing(message: &str) -> FakeBackend {
        let fake = FakeBackend::new();
        fake.lock().fail = Some(message.to_string());
        fake
    }

    pub fn starting() -> FakeBackend {
        let fake = FakeBackend::new();
        fake.lock().stay_starting = true;
        fake
    }

    pub fn with_url(self, url: &str) -> FakeBackend {
        self.lock().url = url.to_string();
        self
    }

    pub fn starts(&self) -> Vec<ServerConfig> {
        self.lock().starts.clone()
    }

    pub fn stops(&self) -> usize {
        self.lock().stops
    }
}

impl Default for FakeBackend {
    fn default() -> Self {
        FakeBackend::new()
    }
}

impl Backend for FakeBackend {
    fn state(&self) -> ServerState {
        self.lock().state.clone()
    }

    fn start(&mut self, _cx: &mut Cx, cfg: &ServerConfig) {
        let mut data = self.lock();
        data.starts.push(cfg.clone());
        data.state = if let Some(message) = &data.fail {
            ServerState::Error(message.clone())
        } else if data.stay_starting {
            ServerState::Starting
        } else {
            ServerState::Running(data.url.clone())
        };
    }

    fn stop(&mut self, _cx: &mut Cx) {
        let mut data = self.lock();
        data.stops += 1;
        data.state = ServerState::Off;
    }

    fn on_ready(&mut self, _watch: Watch, _cx: &mut Cx) -> bool {
        false
    }

    fn on_exited(&mut self, _pid: i32, _cx: &mut Cx) -> bool {
        false
    }
}
