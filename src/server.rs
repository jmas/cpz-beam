//! The helper process: HTTP, DLNA and SSDP on one poll loop.

use crate::backend::ServerConfig;
use crate::dlna::Catalog;
use crate::http;
use crate::router::{self, Reply};
use crate::ssdp::{self, Ssdp};
use std::fs::File;
use std::io::{self, Write as _};
use std::net::{Ipv4Addr, TcpListener};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const MAX_CONNS: usize = 16;
const MAX_REQUEST: usize = http::MAX_HEAD + http::MAX_BODY + 8;
const FILE_CHUNK: usize = 64 * 1024;

pub fn config_from_args(args: &[String]) -> Result<ServerConfig, String> {
    let mut name = String::from(crate::config::APP_NAME);
    let mut uuid = String::new();
    let mut port: Option<u16> = None;
    let mut folders = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = || {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("Missing value for {arg}"))
        };
        match arg.as_str() {
            "--name" => name = value()?,
            "--uuid" => uuid = value()?,
            "--port" => {
                let text = value()?;
                let parsed: u16 = text.parse().map_err(|_| format!("Invalid port: {text}"))?;
                if parsed < crate::config::MIN_PORT {
                    return Err(format!(
                        "Use a port from {} to 65535.",
                        crate::config::MIN_PORT
                    ));
                }
                port = Some(parsed);
            }
            "--folder" => folders.push(PathBuf::from(value()?)),
            other => return Err(format!("Unknown argument: {other}")),
        }
    }
    let port = port.ok_or("Missing --port")?;
    if uuid.is_empty() {
        return Err("Missing --uuid".into());
    }
    if folders.is_empty() {
        return Err("No folders to share".into());
    }
    Ok(ServerConfig {
        name,
        uuid,
        port,
        folders,
    })
}

#[derive(Debug)]
struct Conn {
    fd: OwnedFd,
    state: ConnState,
}

#[derive(Debug)]
enum ConnState {
    Reading {
        buf: Vec<u8>,
    },
    Writing {
        out: Vec<u8>,
        pos: usize,
    },
    Sending {
        head: Vec<u8>,
        head_pos: usize,
        file: File,
        offset: u64,
        remaining: u64,
        buf: Box<[u8]>,
        pos: usize,
        len: usize,
    },
}

pub struct Server {
    catalog: Catalog,
    listener: TcpListener,
    ssdp: Option<Ssdp>,
    conns: Vec<Conn>,
}

impl Server {
    pub fn bind(
        cfg: &ServerConfig,
        ip: &str,
        tcp_port: u16,
        ssdp_port: Option<u16>,
    ) -> io::Result<Server> {
        let listener = TcpListener::bind(("0.0.0.0", tcp_port)).map_err(|e| {
            if e.kind() == io::ErrorKind::AddrInUse {
                io::Error::new(
                    e.kind(),
                    format!(
                        "Port {} is already in use. Pick another in Settings.",
                        cfg.port
                    ),
                )
            } else {
                e
            }
        })?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let catalog = Catalog::new(&cfg.name, &cfg.uuid, ip, port, cfg.folders.clone());
        let ssdp = match ssdp_port {
            Some(p) => Some(Ssdp::bind(&catalog.location(), &cfg.uuid, p).map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!("Couldn't start network discovery on port {p}: {e}"),
                )
            })?),
            None => None,
        };
        Ok(Server {
            catalog,
            listener,
            ssdp,
            conns: Vec::new(),
        })
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn announce(&mut self) {
        if let Some(ssdp) = &mut self.ssdp {
            ssdp.announce();
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(ssdp) = &mut self.ssdp {
            ssdp.byebye();
        }
        self.conns.clear();
    }

    pub fn poll_once(&mut self, timeout_ms: i32) {
        let mut fds: Vec<libc::pollfd> = Vec::with_capacity(self.conns.len() + 2);
        let mut kinds: Vec<usize> = Vec::with_capacity(self.conns.len() + 2);
        fds.push(libc::pollfd {
            fd: self.listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        });
        kinds.push(usize::MAX);
        if let Some(ssdp) = &self.ssdp {
            fds.push(libc::pollfd {
                fd: ssdp.fd(),
                events: libc::POLLIN,
                revents: 0,
            });
            kinds.push(usize::MAX - 1);
        }
        for (i, conn) in self.conns.iter().enumerate() {
            let events = match conn.state {
                ConnState::Reading { .. } => libc::POLLIN,
                _ => libc::POLLOUT,
            };
            fds.push(libc::pollfd {
                fd: conn.fd.as_raw_fd(),
                events,
                revents: 0,
            });
            kinds.push(i);
        }
        // SAFETY: fds is a valid array of pollfd for its length.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
        if ready <= 0 {
            return;
        }
        let mut conn_ready = Vec::new();
        for (fd, kind) in fds.iter().zip(&kinds) {
            if fd.revents == 0 {
                continue;
            }
            if *kind == usize::MAX {
                self.accept_conns();
            } else if *kind == usize::MAX - 1 {
                if let Some(ssdp) = &mut self.ssdp {
                    ssdp.poll();
                }
            } else {
                conn_ready.push(*kind);
            }
        }
        for idx in conn_ready {
            if self.drive(idx) {
                self.conns.swap_remove(idx);
                // The swapped-in connection moved down; poll marks it again next turn.
                break;
            }
        }
        if let Some(ssdp) = &mut self.ssdp {
            ssdp.tick(Instant::now());
        }
    }

    fn accept_conns(&mut self) {
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if self.conns.len() >= MAX_CONNS {
                        continue;
                    }
                    let _ = stream.set_nonblocking(true);
                    let _ = stream.set_nodelay(true);
                    let fd = stream.into_raw_fd();
                    // SAFETY: into_raw_fd handed us a fresh open fd.
                    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
                    self.conns.push(Conn {
                        fd,
                        state: ConnState::Reading { buf: Vec::new() },
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
    }

    /// Reads or writes one connection. True when it should be closed.
    fn drive(&mut self, idx: usize) -> bool {
        let fd = self.conns[idx].fd.as_raw_fd();
        if let ConnState::Reading { buf } = &mut self.conns[idx].state {
            let mut chunk = [0u8; 8192];
            loop {
                // SAFETY: reads into a buffer of its own length.
                let n = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
                if n > 0 {
                    buf.extend_from_slice(&chunk[..n as usize]);
                    if buf.len() > MAX_REQUEST {
                        return true;
                    }
                    continue;
                }
                if n == 0 {
                    return true;
                }
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::WouldBlock {
                    break;
                }
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return true;
            }
            let total = match http::request_complete(buf) {
                Ok(Some(total)) => total,
                Ok(None) => return false,
                Err(_) => return true,
            };
            let raw = buf[..total].to_vec();
            let Ok(req) = http::parse_request(&raw) else {
                return true;
            };
            let reply = router::route(&self.catalog, &req);
            self.conns[idx].state = state_for(reply);
        }
        let conn = &mut self.conns[idx];
        match &mut conn.state {
            ConnState::Reading { .. } => false,
            ConnState::Writing { out, pos } => match write_buf(fd, out, pos) {
                Written::Blocked => false,
                Written::Done | Written::Closed => true,
            },
            ConnState::Sending {
                head,
                head_pos,
                file,
                offset,
                remaining,
                buf,
                pos,
                len,
            } => {
                if *head_pos < head.len() {
                    match write_buf(fd, head, head_pos) {
                        Written::Blocked => return false,
                        Written::Closed => return true,
                        Written::Done => {}
                    }
                }
                loop {
                    if *pos == *len {
                        if *remaining == 0 {
                            return true;
                        }
                        let want = (*remaining).min(buf.len() as u64) as usize;
                        match file.read_at(&mut buf[..want], *offset) {
                            Ok(0) => return true,
                            Ok(n) => {
                                *offset += n as u64;
                                *remaining -= n as u64;
                                *pos = 0;
                                *len = n;
                            }
                            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                            Err(_) => return true,
                        }
                    }
                    match write_buf(fd, &buf[..*len], pos) {
                        Written::Blocked => return false,
                        Written::Closed => return true,
                        Written::Done => {}
                    }
                }
            }
        }
    }
}

enum Written {
    Done,
    Blocked,
    Closed,
}

fn write_buf(fd: RawFd, buf: &[u8], pos: &mut usize) -> Written {
    while *pos < buf.len() {
        // SAFETY: buf[pos..] is valid for writing its length to fd.
        let n = unsafe { libc::write(fd, buf[*pos..].as_ptr().cast(), buf.len() - *pos) };
        if n > 0 {
            *pos += n as usize;
            continue;
        }
        if n == 0 {
            return Written::Closed;
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::WouldBlock {
            return Written::Blocked;
        }
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Written::Closed;
    }
    Written::Done
}

fn head_bytes(
    status: u16,
    content_type: &str,
    length: Option<u64>,
    extra: &[(String, String)],
) -> Vec<u8> {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nConnection: close\r\nServer: Beam/{}\r\n",
        http::reason(status),
        env!("CARGO_PKG_VERSION")
    );
    if let Some(len) = length {
        head.push_str(&format!("Content-Length: {len}\r\n"));
    }
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    head.into_bytes()
}

fn state_for(reply: Reply) -> ConnState {
    match reply {
        Reply::Bytes {
            status,
            content_type,
            headers,
            body,
            head_only,
        } => {
            let mut out = head_bytes(status, content_type, Some(body.len() as u64), &headers);
            if !head_only {
                out.extend_from_slice(&body);
            }
            ConnState::Writing { out, pos: 0 }
        }
        Reply::File {
            status,
            content_type,
            headers,
            path,
            offset,
            len,
            head_only,
        } => {
            let head = head_bytes(status, content_type, Some(len), &headers);
            if head_only || len == 0 {
                return ConnState::Writing { out: head, pos: 0 };
            }
            match File::open(&path) {
                Ok(file) => ConnState::Sending {
                    head,
                    head_pos: 0,
                    file,
                    offset,
                    remaining: len,
                    buf: vec![0u8; FILE_CHUNK].into_boxed_slice(),
                    pos: 0,
                    len: 0,
                },
                Err(_) => {
                    let body = b"Couldn't open the file.\n";
                    let mut out = head_bytes(
                        500,
                        "text/plain; charset=utf-8",
                        Some(body.len() as u64),
                        &[],
                    );
                    out.extend_from_slice(body);
                    ConnState::Writing { out, pos: 0 }
                }
            }
        }
    }
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

fn say(line: &str) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// Runs the server helper until SIGTERM or SIGINT.
pub fn run(cfg: ServerConfig) -> i32 {
    STOP.store(false, Ordering::Relaxed);
    // SAFETY: plain signal installation with a handler that only sets an atomic.
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
    let Some(ip) = ssdp::primary_ipv4() else {
        say("error Not connected to a network.");
        return 1;
    };
    let ip_text = ip.to_string();
    let mut server = match Server::bind(&cfg, &ip_text, cfg.port, Some(ssdp::SSDP_PORT)) {
        Ok(server) => server,
        Err(e) => {
            say(&format!("error {e}"));
            return 1;
        }
    };
    say(&format!(
        "ready http://{}:{}/",
        ip_text, server.catalog.port
    ));
    server.announce();
    while !STOP.load(Ordering::Relaxed) {
        server.poll_once(200);
    }
    server.shutdown();
    0
}

/// Finds the device address; useful to the helper and to tests.
pub fn local_ipv4() -> Option<Ipv4Addr> {
    ssdp::primary_ipv4()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Read;
    use std::net::TcpStream;
    use std::time::Duration;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("cpz-beam-server-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn args_round_trip() {
        let args: Vec<String> = [
            "--name",
            "Living room",
            "--uuid",
            "abc",
            "--port",
            "8500",
            "--folder",
            "/media/films",
            "--folder",
            "/media/music",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let cfg = config_from_args(&args).unwrap();
        assert_eq!(cfg.name, "Living room");
        assert_eq!(cfg.port, 8500);
        assert_eq!(cfg.folders.len(), 2);
        assert!(config_from_args(&["--port".into(), "80".into()]).is_err());
        assert!(config_from_args(&["--port".into(), "8500".into()]).is_err());
    }

    #[test]
    fn serves_http_on_localhost() {
        let dir = scratch("http");
        let videos = dir.join("Videos");
        fs::create_dir_all(&videos).unwrap();
        let data: Vec<u8> = (0..2000u32).map(|i| (i % 251) as u8).collect();
        fs::write(videos.join("Film.mp4"), &data).unwrap();
        let cfg = ServerConfig {
            name: "Beam".into(),
            uuid: "00000000-0000-4000-8000-000000000001".into(),
            port: 8500,
            folders: vec![videos],
        };
        let mut server = Server::bind(&cfg, "127.0.0.1", 0, None).unwrap();
        let port = server.catalog.port;
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let handle = std::thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                server.poll_once(10);
            }
        });
        let reply = request(port, "GET /description.xml HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(reply.starts_with("HTTP/1.1 200 OK"));
        assert!(reply.contains("<friendlyName>Beam</friendlyName>"));
        let reply = request(
            port,
            "GET /f/0/Film.mp4 HTTP/1.1\r\nHost: x\r\nRange: bytes=10-19\r\n\r\n",
        );
        assert!(reply.starts_with("HTTP/1.1 206 Partial Content"));
        let split = reply.find("\r\n\r\n").unwrap() + 4;
        assert_eq!(&reply.as_bytes()[split..], &data[10..20]);
        let reply = request(port, "HEAD /f/0/Film.mp4 HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(reply.starts_with("HTTP/1.1 200 OK"));
        assert!(reply.contains("Content-Length: 2000"));
        let split = reply.find("\r\n\r\n").unwrap() + 4;
        assert_eq!(split, reply.len());
        let body = "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:Browse xmlns:u=\"urn:schemas-upnp-org:service:ContentDirectory:1\"><ObjectID>f0</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag><StartingIndex>0</StartingIndex><RequestedCount>0</RequestedCount></u:Browse></s:Body></s:Envelope>";
        let raw = format!(
            "POST /upnp/control/ContentDirectory HTTP/1.1\r\nHost: x\r\nSoapAction: \"urn:schemas-upnp-org:service:ContentDirectory:1#Browse\"\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let reply = request(port, &raw);
        assert!(reply.starts_with("HTTP/1.1 200 OK"));
        assert!(reply.contains("Film.mp4"));
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
        let _ = fs::remove_dir_all(dir);
    }

    fn request(port: u16, raw: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream.write_all(raw.as_bytes()).unwrap();
        let mut out = Vec::new();
        let _ = stream.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }
}
