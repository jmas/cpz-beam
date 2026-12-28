//! Turns one HTTP request into a reply, without touching sockets.

use crate::dlna::{Catalog, ChildKind, MediaKind, mime_of};
use crate::format;
use crate::http::{self, Range, Request};
use std::fs::File;
use std::path::PathBuf;

const ICON: &[u8] = include_bytes!("../icon.png");

#[derive(Debug)]
pub enum Reply {
    Bytes {
        status: u16,
        content_type: &'static str,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        head_only: bool,
    },
    File {
        status: u16,
        content_type: &'static str,
        headers: Vec<(String, String)>,
        path: PathBuf,
        offset: u64,
        len: u64,
        head_only: bool,
    },
}

impl Reply {
    fn bytes(status: u16, content_type: &'static str, body: Vec<u8>) -> Reply {
        Reply::Bytes {
            status,
            content_type,
            headers: Vec::new(),
            body,
            head_only: false,
        }
    }

    fn text(status: u16, text: &str) -> Reply {
        Reply::bytes(
            status,
            "text/plain; charset=utf-8",
            text.as_bytes().to_vec(),
        )
    }

    fn xml(status: u16, xml: String) -> Reply {
        Reply::bytes(status, "text/xml; charset=utf-8", xml.into_bytes())
    }
}

pub fn route(catalog: &Catalog, req: &Request) -> Reply {
    let method = req.method.as_str();
    if method == "SUBSCRIBE" || method == "UNSUBSCRIBE" {
        return Reply::Bytes {
            status: 200,
            content_type: "text/plain",
            headers: vec![
                ("SID".into(), format!("uuid:{}", catalog.uuid)),
                ("TIMEOUT".into(), "Second-1800".into()),
            ],
            body: Vec::new(),
            head_only: false,
        };
    }
    match req.path.as_str() {
        "/" => match method {
            "GET" | "HEAD" => web_page(catalog, req, method == "HEAD"),
            _ => Reply::text(405, "Method not allowed.\n"),
        },
        "/description.xml" => match method {
            "GET" | "HEAD" => Reply::Bytes {
                status: 200,
                content_type: "text/xml; charset=utf-8",
                headers: Vec::new(),
                body: catalog.description_xml().into_bytes(),
                head_only: method == "HEAD",
            },
            _ => Reply::text(405, "Method not allowed.\n"),
        },
        "/icon.png" => match method {
            "GET" | "HEAD" => Reply::Bytes {
                status: 200,
                content_type: "image/png",
                headers: Vec::new(),
                body: ICON.to_vec(),
                head_only: method == "HEAD",
            },
            _ => Reply::text(405, "Method not allowed.\n"),
        },
        "/scpd/content_directory.xml" => match method {
            "GET" | "HEAD" => static_xml(catalog.content_directory_scpd(), method == "HEAD"),
            _ => Reply::text(405, "Method not allowed.\n"),
        },
        "/scpd/connection_manager.xml" => match method {
            "GET" | "HEAD" => static_xml(catalog.connection_manager_scpd(), method == "HEAD"),
            _ => Reply::text(405, "Method not allowed.\n"),
        },
        "/upnp/control/ContentDirectory" => control(catalog, req, "ContentDirectory"),
        "/upnp/control/ConnectionManager" => control(catalog, req, "ConnectionManager"),
        path if path.starts_with("/f/") => match method {
            "GET" | "HEAD" => file_reply(catalog, req, method == "HEAD"),
            _ => Reply::text(405, "Method not allowed.\n"),
        },
        _ => Reply::text(404, "Not found.\n"),
    }
}

fn static_xml(xml: &str, head_only: bool) -> Reply {
    Reply::Bytes {
        status: 200,
        content_type: "text/xml; charset=utf-8",
        headers: Vec::new(),
        body: xml.as_bytes().to_vec(),
        head_only,
    }
}

fn control(catalog: &Catalog, req: &Request, service: &str) -> Reply {
    if req.method != "POST" {
        return Reply::text(405, "Method not allowed.\n");
    }
    let action = req
        .header("soapaction")
        .unwrap_or("")
        .trim_matches('"')
        .rsplit('#')
        .next()
        .unwrap_or("")
        .trim();
    let body = String::from_utf8_lossy(&req.body);
    let (status, xml) = catalog.soap(service, action, &body);
    Reply::xml(status, xml)
}

fn file_reply(catalog: &Catalog, req: &Request, head_only: bool) -> Reply {
    let rest = &req.path["/f/".len()..];
    let Some((idx, encoded)) = rest.split_once('/') else {
        return Reply::text(404, "Not found.\n");
    };
    if idx.is_empty() || idx.contains('/') {
        return Reply::text(404, "Not found.\n");
    }
    let Some(rel) = http::url_decode(encoded) else {
        return Reply::text(404, "Not found.\n");
    };
    let id = format!("f{idx}/{rel}");
    if catalog.browse(&id, "BrowseMetadata", 0, 0).is_err() {
        return Reply::text(404, "Not found.\n");
    }
    let path = match resolve_file(catalog, &id) {
        Some(path) => path,
        None => return Reply::text(404, "Not found.\n"),
    };
    let Some(mime) = mime_of(&path) else {
        return Reply::text(404, "Not found.\n");
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return Reply::text(404, "Not found.\n");
    };
    if !meta.is_file() {
        return Reply::text(404, "Not found.\n");
    }
    let total = meta.len();
    let range = req
        .header("range")
        .map(|value| http::parse_range(value, total))
        .unwrap_or(Range::Full);
    let (status, offset, len, content_range) = match range {
        Range::Full => (200, 0, total, None),
        Range::Partial { start, end } => (
            206,
            start,
            end - start + 1,
            Some(format!("bytes {start}-{end}/{total}")),
        ),
        Range::Unsatisfiable => {
            return Reply::Bytes {
                status: 416,
                content_type: "text/plain; charset=utf-8",
                headers: vec![("Content-Range".into(), format!("bytes */{total}"))],
                body: b"Range not satisfiable.\n".to_vec(),
                head_only: false,
            };
        }
    };
    if std::fs::File::open(&path).is_err() {
        return Reply::text(500, "Couldn't open the file.\n");
    }
    let mut headers = vec![
        ("Accept-Ranges".into(), "bytes".into()),
        ("transferMode.dlna.org".into(), "Streaming".into()),
        (
            "contentFeatures.dlna.org".into(),
            "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000".into(),
        ),
    ];
    if let Some(cr) = content_range {
        headers.push(("Content-Range".into(), cr));
    }
    Reply::File {
        status,
        content_type: mime,
        headers,
        path,
        offset,
        len,
        head_only,
    }
}

fn resolve_file(catalog: &Catalog, id: &str) -> Option<PathBuf> {
    let rest = id.strip_prefix('f')?;
    let (idx, rel) = rest.split_once('/')?;
    let idx: usize = idx.parse().ok()?;
    let root = catalog.folders.get(idx)?;
    Some(root.join(rel))
}

fn web_page(catalog: &Catalog, req: &Request, head_only: bool) -> Reply {
    let folder_id = query_folder(req);
    let (current_id, children) = match folder_id.as_deref() {
        None | Some("") => ("0".to_string(), catalog.children("0")),
        Some(id) => (id.to_string(), catalog.children(id)),
    };
    let children = match children {
        Ok(children) => children,
        Err(_) => return Reply::text(404, "Folder not found.\n"),
    };
    let title = if current_id == "0" {
        catalog.name.clone()
    } else {
        catalog
            .children(&current_id)
            .ok()
            .map(|_| folder_title(catalog, &current_id))
            .unwrap_or_else(|| catalog.name.clone())
    };
    let mut html = String::new();
    html.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    html.push_str(&format!(
        "<title>{}</title>",
        http::html_escape(&format!("{title} - {}", catalog.name))
    ));
    html.push_str(
        "<style>body{font-family:system-ui,sans-serif;margin:0 auto;padding:16px;max-width:760px;background:#fff;color:#111}header{display:flex;justify-content:space-between;align-items:baseline;gap:12px}h1{font-size:1.3rem;margin:0 0 4px}h2{font-size:1.1rem;margin:14px 0 6px;font-weight:600}.crumbs{font-size:.9rem;color:#555;margin:0 0 12px}.crumbs a{color:#111}ul{list-style:none;padding:0;margin:0}li{display:flex;justify-content:space-between;gap:12px;padding:9px 0;border-bottom:1px solid #e4e4e4}li a{color:#111;text-decoration:none;overflow-wrap:anywhere}li a:hover{text-decoration:underline}li span{color:#666;font-size:.85rem;white-space:nowrap}</style>",
    );
    html.push_str("</head><body><header><h1>");
    html.push_str(&http::html_escape(&catalog.name));
    html.push_str("</h1></header><p class=\"crumbs\">");
    html.push_str(&crumbs(catalog, &current_id));
    html.push_str("</p><ul>");
    if current_id != "0" && children.is_empty() {
        html.push_str("<li>No media files in this folder.</li>");
    }
    for child in &children {
        let (href, name, meta) = match child.kind {
            ChildKind::Folder => {
                let href = format!("/?d={}", http::url_encode_path(&child.id));
                (href, format!("{}/", child.title), String::new())
            }
            ChildKind::Media(kind) => {
                let href = file_href(&child.id);
                let word = match kind {
                    MediaKind::Video => "video",
                    MediaKind::Audio => "audio",
                    MediaKind::Image => "image",
                };
                (
                    href,
                    child.title.clone(),
                    format!("{} · {}", word, format::bytes(child.size)),
                )
            }
        };
        html.push_str(&format!(
            "<li><a href=\"{}\">{}</a><span>{}</span></li>",
            http::html_escape(&href),
            http::html_escape(&name),
            http::html_escape(&meta)
        ));
    }
    html.push_str("</ul></body></html>\n");
    Reply::Bytes {
        status: 200,
        content_type: "text/html; charset=utf-8",
        headers: Vec::new(),
        body: html.into_bytes(),
        head_only,
    }
}

fn query_folder(req: &Request) -> Option<String> {
    for pair in req.query.split('&') {
        if let Some(value) = pair.strip_prefix("d=") {
            return http::url_decode(value);
        }
    }
    None
}

fn file_href(id: &str) -> String {
    let Some((folder, rel)) = id.split_once('/') else {
        return "/".into();
    };
    let idx = folder.strip_prefix('f').unwrap_or(folder);
    format!("/f/{}/{}", idx, http::url_encode_path(rel))
}

fn folder_title(catalog: &Catalog, id: &str) -> String {
    if id == "0" {
        return catalog.name.clone();
    }
    let rest = id.strip_prefix('f').unwrap_or(id);
    let (idx_text, rel) = match rest.split_once('/') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    if let Some(rel) = rel
        && let Some(name) = rel.rsplit('/').next()
    {
        return name.to_string();
    }
    idx_text
        .parse::<usize>()
        .ok()
        .and_then(|i| catalog.folders.get(i))
        .map(|p| format::folder_name(p))
        .unwrap_or_else(|| catalog.name.clone())
}

fn crumbs(catalog: &Catalog, id: &str) -> String {
    if id == "0" {
        return "Shared folders".into();
    }
    let rest = id.strip_prefix('f').unwrap_or(id);
    let (idx_text, rel) = match rest.split_once('/') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let mut parts: Vec<(String, String)> = Vec::new();
    parts.push((
        format!("f{idx_text}"),
        idx_text
            .parse::<usize>()
            .ok()
            .and_then(|i| catalog.folders.get(i))
            .map(|p| format::folder_name(p))
            .unwrap_or_else(|| catalog.name.clone()),
    ));
    if let Some(rel) = rel {
        let mut acc = format!("f{idx_text}");
        for segment in rel.split('/') {
            acc.push('/');
            acc.push_str(segment);
            parts.push((acc.clone(), segment.to_string()));
        }
        parts.pop();
    }
    let mut out = String::from("<a href=\"/\">Shared folders</a>");
    for (prefix, label) in parts {
        out.push_str(" / ");
        out.push_str(&format!(
            "<a href=\"/?d={}\">{}</a>",
            http::url_encode_path(&prefix),
            http::html_escape(&label)
        ));
    }
    out
}

/// The Range header of a file reply, if any.
pub fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

/// Opens the file of a file reply for reading.
pub fn open_reply_file(path: &std::path::Path) -> std::io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_request;
    use std::fs;

    fn catalog(name: &str) -> (Catalog, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("cpz-beam-router-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let videos = dir.join("Videos");
        fs::create_dir_all(videos.join("Shows")).unwrap();
        fs::write(videos.join("Film.mp4"), b"0123456789").unwrap();
        fs::write(videos.join("secret.txt"), b"no").unwrap();
        fs::write(videos.join("Shows").join("E.mkv"), b"episode").unwrap();
        let cat = Catalog::new(
            "Beam",
            "00000000-0000-4000-8000-000000000001",
            "192.168.1.20",
            8500,
            vec![videos],
        );
        (cat, dir)
    }

    fn req(raw: &str) -> Request {
        parse_request(raw.as_bytes()).unwrap()
    }

    #[test]
    fn serves_the_browser_page() {
        let (cat, dir) = catalog("page");
        let reply = route(&cat, &req("GET / HTTP/1.1\r\nHost: x\r\n\r\n"));
        let Reply::Bytes { status, body, .. } = reply else {
            panic!("expected bytes");
        };
        assert_eq!(status, 200);
        let html = String::from_utf8(body).unwrap();
        assert!(html.contains("Videos/"));
        assert!(html.contains("href=\"/?d=f0\""));
        let reply = route(&cat, &req("GET /?d=f0 HTTP/1.1\r\nHost: x\r\n\r\n"));
        let Reply::Bytes { body, .. } = reply else {
            panic!("expected bytes");
        };
        let html = String::from_utf8(body).unwrap();
        assert!(html.contains("Film.mp4"));
        assert!(html.contains("href=\"/f/0/Film.mp4\""));
        assert!(!html.contains("secret.txt"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn serves_files_with_ranges() {
        let (cat, dir) = catalog("files");
        let reply = route(&cat, &req("GET /f/0/Film.mp4 HTTP/1.1\r\nHost: x\r\n\r\n"));
        match reply {
            Reply::File {
                status,
                content_type,
                offset,
                len,
                path,
                ..
            } => {
                assert_eq!(status, 200);
                assert_eq!(content_type, "video/mp4");
                assert_eq!(offset, 0);
                assert_eq!(len, 10);
                assert_eq!(fs::read(path).unwrap(), b"0123456789");
            }
            _ => panic!("expected a file"),
        }
        let reply = route(
            &cat,
            &req("GET /f/0/Film.mp4 HTTP/1.1\r\nRange: bytes=2-5\r\n\r\n"),
        );
        match reply {
            Reply::File {
                status,
                offset,
                len,
                headers,
                ..
            } => {
                assert_eq!(status, 206);
                assert_eq!(offset, 2);
                assert_eq!(len, 4);
                assert_eq!(
                    header_value(&headers, "Content-Range"),
                    Some("bytes 2-5/10")
                );
            }
            _ => panic!("expected a file"),
        }
        let reply = route(
            &cat,
            &req("GET /f/0/Film.mp4 HTTP/1.1\r\nRange: bytes=20-\r\n\r\n"),
        );
        assert!(matches!(reply, Reply::Bytes { status: 416, .. }));
        let reply = route(&cat, &req("GET /f/0/secret.txt HTTP/1.1\r\n\r\n"));
        assert!(matches!(reply, Reply::Bytes { status: 404, .. }));
        let reply = route(&cat, &req("GET /f/0/..%2Fsecret%2Etxt HTTP/1.1\r\n\r\n"));
        assert!(matches!(reply, Reply::Bytes { status: 404, .. }));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn serves_description_and_soap() {
        let (cat, dir) = catalog("soap");
        let reply = route(
            &cat,
            &req("GET /description.xml HTTP/1.1\r\nHost: x\r\n\r\n"),
        );
        assert!(matches!(reply, Reply::Bytes { status: 200, .. }));
        let body = "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:Browse xmlns:u=\"urn:schemas-upnp-org:service:ContentDirectory:1\"><ObjectID>0</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag><StartingIndex>0</StartingIndex><RequestedCount>0</RequestedCount></u:Browse></s:Body></s:Envelope>";
        let raw = format!(
            "POST /upnp/control/ContentDirectory HTTP/1.1\r\nSoapAction: \"urn:schemas-upnp-org:service:ContentDirectory:1#Browse\"\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let reply = route(&cat, &req(&raw));
        let Reply::Bytes { status, body, .. } = reply else {
            panic!("expected bytes");
        };
        assert_eq!(status, 200);
        assert!(String::from_utf8(body).unwrap().contains("Videos"));
        let _ = fs::remove_dir_all(dir);
    }
}
