//! SSDP discovery: the UDP hello that lets TVs and phones find Beam.

use crate::dlna::{CONNECTION_MANAGER, CONTENT_DIRECTORY, DEVICE_TYPE};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::time::{Duration, Instant};

pub const MULTICAST: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 250);
pub const SSDP_PORT: u16 = 1900;
pub const MAX_AGE: u32 = 1800;
const ALIVE_EVERY: Duration = Duration::from_secs(900);

fn server_string() -> String {
    format!("Linux/6.0 UPnP/1.0 Beam/{}", env!("CARGO_PKG_VERSION"))
}

/// Every non-loopback IPv4 address of an up interface, link-local last.
pub fn local_ipv4s() -> Vec<Ipv4Addr> {
    let mut found = Vec::new();
    // SAFETY: getifaddrs fills a list we walk and free.
    unsafe {
        let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
        if libc::getifaddrs(&mut list) != 0 {
            return found;
        }
        let mut cur = list;
        while !cur.is_null() {
            let ifa = &*cur;
            cur = ifa.ifa_next;
            if ifa.ifa_addr.is_null() {
                continue;
            }
            if i32::from((*ifa.ifa_addr).sa_family) != libc::AF_INET {
                continue;
            }
            let flags = ifa.ifa_flags;
            if flags & (libc::IFF_UP as u32) == 0 || flags & (libc::IFF_LOOPBACK as u32) != 0 {
                continue;
            }
            let sin = &*(ifa.ifa_addr as *const libc::sockaddr_in);
            let ip = Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
            if !ip.is_unspecified() && !found.contains(&ip) {
                found.push(ip);
            }
        }
        libc::freeifaddrs(list);
    }
    found.sort_by_key(|ip| ip.octets()[0] == 169 && ip.octets()[1] == 254);
    found
}

/// The address Beam's own URLs should use.
pub fn primary_ipv4() -> Option<Ipv4Addr> {
    local_ipv4s().into_iter().next()
}

pub struct Ssdp {
    sock: UdpSocket,
    location: String,
    uuid: String,
    last_alive: Instant,
    every: Duration,
}

impl Ssdp {
    pub fn bind(location: &str, uuid: &str, port: u16) -> io::Result<Ssdp> {
        let sock = bind_reuse(port)?;
        let _ = sock.set_multicast_ttl_v4(2);
        join_multicast(&sock);
        Ok(Ssdp {
            sock,
            location: location.to_string(),
            uuid: uuid.to_string(),
            last_alive: Instant::now(),
            every: ALIVE_EVERY,
        })
    }

    pub fn fd(&self) -> RawFd {
        self.sock.as_raw_fd()
    }

    pub fn announce(&mut self) {
        let packets = alive_packets(&self.location, &self.uuid);
        let to = SocketAddr::from(SocketAddrV4::new(MULTICAST, SSDP_PORT));
        for packet in packets {
            let _ = self.sock.send_to(packet.as_bytes(), to);
        }
        self.last_alive = Instant::now();
    }

    pub fn byebye(&mut self) {
        let packets = byebye_packets(&self.uuid);
        let to = SocketAddr::from(SocketAddrV4::new(MULTICAST, SSDP_PORT));
        for packet in packets {
            let _ = self.sock.send_to(packet.as_bytes(), to);
        }
    }

    /// Reads every waiting datagram and answers any M-SEARCH.
    pub fn poll(&mut self) {
        let mut buf = [0u8; 2048];
        loop {
            match self.sock.recv_from(&mut buf) {
                Ok((n, peer)) => {
                    let text = String::from_utf8_lossy(&buf[..n]);
                    for packet in responses(&self.location, &self.uuid, &text) {
                        let _ = self.sock.send_to(packet.as_bytes(), peer);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
    }

    pub fn tick(&mut self, now: Instant) {
        if now.duration_since(self.last_alive) >= self.every {
            self.announce();
        }
    }

    pub fn next_deadline(&self) -> Instant {
        self.last_alive + self.every
    }

    /// Tests wait on a shorter interval.
    #[cfg(test)]
    pub fn with_every(mut self, every: Duration) -> Ssdp {
        self.every = every;
        self
    }
}

fn bind_reuse(port: u16) -> io::Result<UdpSocket> {
    // SAFETY: plain socket calls; the fd is closed on every error path.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let yes: libc::c_int = 1;
        let _ = libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR,
            (&yes as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
        let mut addr: libc::sockaddr_in = std::mem::zeroed();
        #[cfg(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        {
            addr.sin_len = std::mem::size_of::<libc::sockaddr_in>() as u8;
        }
        addr.sin_family = libc::AF_INET as _;
        addr.sin_port = port.to_be();
        addr.sin_addr = libc::in_addr { s_addr: 0 };
        if libc::bind(
            fd,
            (&addr as *const libc::sockaddr_in).cast(),
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        ) < 0
        {
            let err = io::Error::last_os_error();
            libc::close(fd);
            return Err(err);
        }
        let flags = libc::fcntl(fd, libc::F_GETFL, 0);
        if flags >= 0 {
            let _ = libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        Ok(UdpSocket::from_raw_fd(fd))
    }
}

fn join_multicast(sock: &UdpSocket) {
    let group = u32::from(MULTICAST).to_be();
    let mut joined = false;
    for ip in local_ipv4s() {
        let mreq = libc::ip_mreq {
            imr_multiaddr: libc::in_addr { s_addr: group },
            imr_interface: libc::in_addr {
                s_addr: u32::from(ip).to_be(),
            },
        };
        // SAFETY: mreq lives through the call.
        let ok = unsafe {
            libc::setsockopt(
                sock.as_raw_fd(),
                libc::IPPROTO_IP,
                libc::IP_ADD_MEMBERSHIP,
                (&mreq as *const libc::ip_mreq).cast(),
                std::mem::size_of::<libc::ip_mreq>() as libc::socklen_t,
            ) == 0
        };
        joined |= ok;
    }
    if !joined {
        let mreq = libc::ip_mreq {
            imr_multiaddr: libc::in_addr { s_addr: group },
            imr_interface: libc::in_addr { s_addr: 0 },
        };
        // SAFETY: mreq lives through the call.
        unsafe {
            let _ = libc::setsockopt(
                sock.as_raw_fd(),
                libc::IPPROTO_IP,
                libc::IP_ADD_MEMBERSHIP,
                (&mreq as *const libc::ip_mreq).cast(),
                std::mem::size_of::<libc::ip_mreq>() as libc::socklen_t,
            );
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub st: String,
}

/// Reads an M-SEARCH datagram, or None when it isn't one.
pub fn parse_msearch(text: &str) -> Option<Search> {
    let mut lines = text.lines();
    let first = lines.next()?.trim();
    if !first.to_ascii_uppercase().starts_with("M-SEARCH ") {
        return None;
    }
    let mut st = None;
    let mut man_ok = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "st" => st = Some(value.to_string()),
            "man" => man_ok = value.trim_matches('"').contains("ssdp:discover"),
            _ => {}
        }
    }
    man_ok.then_some(Search { st: st? })
}

fn usn_for(uuid: &str, nt: &str) -> String {
    let udn = format!("uuid:{uuid}");
    if nt.eq_ignore_ascii_case(&udn) {
        udn
    } else {
        format!("{udn}::{nt}")
    }
}

fn targets(uuid: &str) -> Vec<String> {
    vec![
        "upnp:rootdevice".into(),
        format!("uuid:{uuid}"),
        DEVICE_TYPE.into(),
        CONTENT_DIRECTORY.into(),
        CONNECTION_MANAGER.into(),
    ]
}

fn response_packet(location: &str, uuid: &str, st: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age={MAX_AGE}\r\nEXT:\r\nLOCATION: {location}\r\nSERVER: {}\r\nST: {st}\r\nUSN: {}\r\nContent-Length: 0\r\n\r\n",
        server_string(),
        usn_for(uuid, st)
    )
}

/// The M-SEARCH replies for one datagram; empty for anything else.
pub fn responses(location: &str, uuid: &str, text: &str) -> Vec<String> {
    let Some(search) = parse_msearch(text) else {
        return Vec::new();
    };
    if search.st.eq_ignore_ascii_case("ssdp:all") {
        return targets(uuid)
            .iter()
            .map(|st| response_packet(location, uuid, st))
            .collect();
    }
    if targets(uuid)
        .iter()
        .any(|t| t.eq_ignore_ascii_case(&search.st))
    {
        vec![response_packet(location, uuid, &search.st)]
    } else {
        Vec::new()
    }
}

fn notify_packet(location: &str, uuid: &str, nt: &str, byebye: bool) -> String {
    if byebye {
        format!(
            "NOTIFY * HTTP/1.1\r\nHOST: {MULTICAST}:{SSDP_PORT}\r\nNT: {nt}\r\nNTS: ssdp:byebye\r\nUSN: {}\r\nContent-Length: 0\r\n\r\n",
            usn_for(uuid, nt)
        )
    } else {
        format!(
            "NOTIFY * HTTP/1.1\r\nHOST: {MULTICAST}:{SSDP_PORT}\r\nCACHE-CONTROL: max-age={MAX_AGE}\r\nLOCATION: {location}\r\nNT: {nt}\r\nNTS: ssdp:alive\r\nSERVER: {}\r\nUSN: {}\r\nContent-Length: 0\r\n\r\n",
            server_string(),
            usn_for(uuid, nt)
        )
    }
}

pub fn alive_packets(location: &str, uuid: &str) -> Vec<String> {
    targets(uuid)
        .iter()
        .map(|nt| notify_packet(location, uuid, nt, false))
        .collect()
}

pub fn byebye_packets(uuid: &str) -> Vec<String> {
    targets(uuid)
        .iter()
        .map(|nt| notify_packet("", uuid, nt, true))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "00000000-0000-4000-8000-000000000001";
    const LOC: &str = "http://192.168.1.20:8500/description.xml";

    #[test]
    fn answers_an_msearch() {
        let req = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: upnp:rootdevice\r\n\r\n";
        assert_eq!(
            parse_msearch(req),
            Some(Search {
                st: "upnp:rootdevice".into()
            })
        );
        let packets = responses(LOC, UUID, req);
        assert_eq!(packets.len(), 1);
        assert!(packets[0].contains("ST: upnp:rootdevice"));
        assert!(packets[0].contains(&format!("USN: uuid:{UUID}::upnp:rootdevice")));
        assert!(packets[0].contains(&format!("LOCATION: {LOC}")));
        let all = responses(LOC, UUID, &req.replace("upnp:rootdevice", "ssdp:all"));
        assert_eq!(all.len(), 5);
        let none = responses(
            LOC,
            UUID,
            &req.replace("upnp:rootdevice", "urn:other:device:1"),
        );
        assert!(none.is_empty());
    }

    #[test]
    fn answers_uuid_and_device_searches() {
        let req =
            format!("M-SEARCH * HTTP/1.1\r\nMAN: \"ssdp:discover\"\r\nST: uuid:{UUID}\r\n\r\n");
        let packets = responses(LOC, UUID, &req);
        assert_eq!(packets.len(), 1);
        assert!(packets[0].contains(&format!("USN: uuid:{UUID}\r\n")));
        let req = "M-SEARCH * HTTP/1.1\r\nMAN: \"ssdp:discover\"\r\nST: urn:schemas-upnp-org:device:MediaServer:1\r\n\r\n";
        assert_eq!(responses(LOC, UUID, req).len(), 1);
    }

    #[test]
    fn ignores_other_traffic() {
        assert!(parse_msearch("NOTIFY * HTTP/1.1\r\nNT: x\r\n\r\n").is_none());
        assert!(
            parse_msearch(
                "M-SEARCH * HTTP/1.1\r\nMAN: \"upnp:discover\"\r\nST: upnp:rootdevice\r\n\r\n"
            )
            .is_none()
        );
        assert!(parse_msearch("M-SEARCH * HTTP/1.1\r\nMAN: \"ssdp:discover\"\r\n\r\n").is_none());
    }

    #[test]
    fn alive_and_byebye() {
        let alive = alive_packets(LOC, UUID);
        assert_eq!(alive.len(), 5);
        assert!(alive.iter().all(|p| p.contains("NTS: ssdp:alive")));
        assert!(alive[0].contains("CACHE-CONTROL: max-age=1800"));
        let bye = byebye_packets(UUID);
        assert_eq!(bye.len(), 5);
        assert!(bye.iter().all(|p| p.contains("NTS: ssdp:byebye")));
    }
}
