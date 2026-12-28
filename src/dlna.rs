//! DLNA / UPnP MediaServer: the catalog and the XML the protocol speaks.

use std::fs;
use std::path::{Path, PathBuf};

const DIDL_NS: &str = "urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const UPNP_NS: &str = "urn:schemas-upnp-org:metadata-1-0/upnp/";
const DLNA_NS: &str = "urn:schemas-dlna-org:metadata-1-0/";

pub const CONTENT_DIRECTORY: &str = "urn:schemas-upnp-org:service:ContentDirectory:1";
pub const CONNECTION_MANAGER: &str = "urn:schemas-upnp-org:service:ConnectionManager:1";
pub const DEVICE_TYPE: &str = "urn:schemas-upnp-org:device:MediaServer:1";

const DLNA_FLAGS: &str =
    "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
}

impl MediaKind {
    pub fn from_path(path: &Path) -> Option<MediaKind> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "mp4" | "m4v" | "mkv" | "webm" | "avi" | "mov" | "ts" | "m2ts" | "mpg" | "mpeg"
            | "flv" | "3gp" | "ogv" | "wmv" => Some(MediaKind::Video),
            "mp3" | "m4a" | "aac" | "flac" | "ogg" | "oga" | "wav" | "opus" | "wma" => {
                Some(MediaKind::Audio)
            }
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" => Some(MediaKind::Image),
            _ => None,
        }
    }

    pub fn from_mime(mime: &str) -> Option<MediaKind> {
        if mime.starts_with("video/") {
            Some(MediaKind::Video)
        } else if mime.starts_with("audio/") {
            Some(MediaKind::Audio)
        } else if mime.starts_with("image/") {
            Some(MediaKind::Image)
        } else {
            None
        }
    }

    pub fn upnp_class(self) -> &'static str {
        match self {
            MediaKind::Video => "object.item.videoItem",
            MediaKind::Audio => "object.item.audioItem.musicTrack",
            MediaKind::Image => "object.item.imageItem.photo",
        }
    }
}

pub fn mime_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => Some("video/mp4"),
        "mkv" => Some("video/x-matroska"),
        "webm" => Some("video/webm"),
        "avi" => Some("video/x-msvideo"),
        "mov" => Some("video/quicktime"),
        "ts" | "m2ts" => Some("video/mp2t"),
        "mpg" | "mpeg" => Some("video/mpeg"),
        "flv" => Some("video/x-flv"),
        "3gp" => Some("video/3gpp"),
        "ogv" => Some("video/ogg"),
        "wmv" => Some("video/x-ms-wmv"),
        "mp3" => Some("audio/mpeg"),
        "m4a" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "flac" => Some("audio/flac"),
        "ogg" | "oga" => Some("audio/ogg"),
        "wav" => Some("audio/wav"),
        "opus" => Some("audio/opus"),
        "wma" => Some("audio/x-ms-wma"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

pub fn protocol_info() -> String {
    let mimes = [
        "video/mp4",
        "video/x-matroska",
        "video/webm",
        "video/quicktime",
        "video/x-msvideo",
        "video/mpeg",
        "video/mp2t",
        "audio/mpeg",
        "audio/mp4",
        "audio/flac",
        "audio/ogg",
        "audio/wav",
        "image/jpeg",
        "image/png",
        "image/gif",
        "image/webp",
    ];
    let list: Vec<String> = mimes
        .iter()
        .map(|m| format!("http-get:*:{m}:{DLNA_FLAGS}"))
        .collect();
    list.join(",")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceError {
    pub code: u16,
    pub description: &'static str,
}

const NO_SUCH_OBJECT: ServiceError = ServiceError {
    code: 701,
    description: "No such object",
};
const INVALID_ARGS: ServiceError = ServiceError {
    code: 402,
    description: "Invalid Args",
};
const BAD_SEARCH: ServiceError = ServiceError {
    code: 709,
    description: "Unsupported or illegal search criteria",
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildKind {
    Folder,
    Media(MediaKind),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Child {
    pub id: String,
    pub title: String,
    pub kind: ChildKind,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct Catalog {
    pub name: String,
    pub uuid: String,
    pub ip: String,
    pub port: u16,
    pub folders: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Object {
    Root,
    Folder {
        idx: usize,
        rel: PathBuf,
    },
    Item {
        idx: usize,
        rel: PathBuf,
        kind: MediaKind,
        size: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowseReply {
    pub didl: String,
    pub returned: usize,
    pub total: usize,
}

impl Catalog {
    pub fn new(name: &str, uuid: &str, ip: &str, port: u16, folders: Vec<PathBuf>) -> Catalog {
        Catalog {
            name: name.to_string(),
            uuid: uuid.to_string(),
            ip: ip.to_string(),
            port,
            folders,
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}:{}/", self.ip, self.port)
    }

    pub fn location(&self) -> String {
        format!("http://{}:{}/description.xml", self.ip, self.port)
    }

    pub fn udn(&self) -> String {
        format!("uuid:{}", self.uuid)
    }

    pub fn description_xml(&self) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
<root xmlns=\"urn:schemas-upnp-org:device-1-0\">\n\
<specVersion><major>1</major><minor>0</minor></specVersion>\n\
<URLBase>{base}</URLBase>\n\
<device>\n\
<deviceType>{device}</deviceType>\n\
<friendlyName>{name}</friendlyName>\n\
<manufacturer>CardputerZero</manufacturer>\n\
<manufacturerURL>https://cardputer.cc</manufacturerURL>\n\
<modelDescription>Beam media server</modelDescription>\n\
<modelName>Beam</modelName>\n\
<modelNumber>{version}</modelNumber>\n\
<UDN>{udn}</UDN>\n\
<iconList><icon><mimetype>image/png</mimetype><width>256</width><height>256</height><depth>24</depth><url>/icon.png</url></icon></iconList>\n\
<serviceList>\n\
<service><serviceType>{cd}</serviceType><serviceId>urn:upnp-org:serviceId:ContentDirectory</serviceId><SCPDURL>/scpd/content_directory.xml</SCPDURL><controlURL>/upnp/control/ContentDirectory</controlURL><eventSubURL>/upnp/event/ContentDirectory</eventSubURL></service>\n\
<service><serviceType>{cm}</serviceType><serviceId>urn:upnp-org:serviceId:ConnectionManager</serviceId><SCPDURL>/scpd/connection_manager.xml</SCPDURL><controlURL>/upnp/control/ConnectionManager</controlURL><eventSubURL>/upnp/event/ConnectionManager</eventSubURL></service>\n\
</serviceList>\n\
</device>\n\
</root>\n",
            base = xml_escape(&self.base_url()),
            device = DEVICE_TYPE,
            name = xml_escape(&self.name),
            version = env!("CARGO_PKG_VERSION"),
            udn = xml_escape(&self.udn()),
            cd = CONTENT_DIRECTORY,
            cm = CONNECTION_MANAGER,
        )
    }

    pub fn content_directory_scpd(&self) -> &'static str {
        CONTENT_DIRECTORY_SCPD
    }

    pub fn connection_manager_scpd(&self) -> &'static str {
        CONNECTION_MANAGER_SCPD
    }

    /// The children of a container object, in the order clients show them.
    pub fn children(&self, parent_id: &str) -> Result<Vec<Child>, ServiceError> {
        match self.object(parent_id)? {
            Object::Root => Ok(self
                .folders
                .iter()
                .enumerate()
                .filter(|(_, path)| path.is_dir())
                .map(|(idx, path)| Child {
                    id: format!("f{idx}"),
                    title: crate::format::folder_name(path),
                    kind: ChildKind::Folder,
                    size: 0,
                })
                .collect()),
            Object::Folder { idx, rel } => {
                let root = self.folders.get(idx).ok_or(NO_SUCH_OBJECT)?;
                let dir = if rel.as_os_str().is_empty() {
                    root.clone()
                } else {
                    root.join(&rel)
                };
                let Ok(entries) = fs::read_dir(&dir) else {
                    return Ok(Vec::new());
                };
                let mut dirs = Vec::new();
                let mut files = Vec::new();
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.starts_with('.') {
                        continue;
                    }
                    let Ok(file_type) = entry.file_type() else {
                        continue;
                    };
                    if file_type.is_symlink() {
                        continue;
                    }
                    let child_rel = if rel.as_os_str().is_empty() {
                        PathBuf::from(&name)
                    } else {
                        rel.join(&name)
                    };
                    let id = format!("f{idx}/{}", child_rel.to_string_lossy());
                    if file_type.is_dir() {
                        dirs.push(Child {
                            id,
                            title: name,
                            kind: ChildKind::Folder,
                            size: 0,
                        });
                    } else if file_type.is_file()
                        && let Some(kind) = MediaKind::from_path(Path::new(&name))
                    {
                        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                        files.push(Child {
                            id,
                            title: name,
                            kind: ChildKind::Media(kind),
                            size,
                        });
                    }
                }
                let key = |c: &Child| c.title.to_lowercase();
                dirs.sort_by_key(key);
                files.sort_by_key(key);
                dirs.extend(files);
                Ok(dirs)
            }
            Object::Item { .. } => Err(NO_SUCH_OBJECT),
        }
    }

    pub fn browse(
        &self,
        object_id: &str,
        flag: &str,
        starting: usize,
        requested: usize,
    ) -> Result<BrowseReply, ServiceError> {
        let object = self.object(object_id)?;
        match flag {
            "BrowseMetadata" => {
                let didl = self.didl(|out| self.write_object(out, object_id, &object));
                Ok(BrowseReply {
                    didl,
                    returned: 1,
                    total: 1,
                })
            }
            "BrowseDirectChildren" => {
                let children = self.children(object_id)?;
                let total = children.len();
                let take = if requested == 0 {
                    usize::MAX
                } else {
                    requested
                };
                let shown: Vec<&Child> = children.iter().skip(starting).take(take).collect();
                let returned = shown.len();
                let didl = self.didl(|out| {
                    for child in &shown {
                        self.write_child(out, child, object_id);
                    }
                });
                Ok(BrowseReply {
                    didl,
                    returned,
                    total,
                })
            }
            _ => Err(INVALID_ARGS),
        }
    }

    fn didl(&self, fill: impl FnOnce(&mut String)) -> String {
        let mut out = format!(
            "<DIDL-Lite xmlns=\"{DIDL_NS}\" xmlns:dc=\"{DC_NS}\" xmlns:upnp=\"{UPNP_NS}\" xmlns:dlna=\"{DLNA_NS}\">"
        );
        fill(&mut out);
        out.push_str("</DIDL-Lite>");
        out
    }

    fn write_object(&self, out: &mut String, id: &str, object: &Object) {
        match object {
            Object::Root => {
                out.push_str(&format!(
                    "<container id=\"0\" parentID=\"-1\" restricted=\"1\" searchable=\"1\"><dc:title>{}</dc:title><upnp:class>object.container.storageFolder</upnp:class></container>",
                    xml_escape(&self.name)
                ));
            }
            Object::Folder { idx, rel } => {
                let parent = self.parent_of(object);
                let title = if rel.as_os_str().is_empty() {
                    self.folders
                        .get(*idx)
                        .map(|p| crate::format::folder_name(p))
                        .unwrap_or_default()
                } else {
                    rel.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                };
                write_container(out, id, &parent, &title);
            }
            Object::Item {
                idx,
                rel,
                kind,
                size,
            } => {
                let parent = self.parent_of(object);
                let title = rel
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                write_item(out, id, &parent, &title, *idx, rel, *kind, *size, self);
            }
        }
    }

    fn write_child(&self, out: &mut String, child: &Child, parent: &str) {
        match &child.kind {
            ChildKind::Folder => write_container(out, &child.id, parent, &child.title),
            ChildKind::Media(kind) => {
                let rel = child
                    .id
                    .split_once('/')
                    .map(|(_, tail)| PathBuf::from(tail))
                    .unwrap_or_default();
                let idx = child
                    .id
                    .strip_prefix('f')
                    .and_then(|rest| rest.split('/').next())
                    .and_then(|n| n.parse::<usize>().ok())
                    .unwrap_or(0);
                write_item(
                    out,
                    &child.id,
                    parent,
                    &child.title,
                    idx,
                    &rel,
                    *kind,
                    child.size,
                    self,
                );
            }
        }
    }

    fn parent_of(&self, object: &Object) -> String {
        match object {
            Object::Root => "-1".into(),
            Object::Folder { idx, rel } => match rel.parent() {
                Some(p) if !p.as_os_str().is_empty() => {
                    format!("f{idx}/{}", p.to_string_lossy())
                }
                _ => format!("f{idx}"),
            },
            Object::Item { idx, rel, .. } => match rel.parent() {
                Some(p) if !p.as_os_str().is_empty() => {
                    format!("f{idx}/{}", p.to_string_lossy())
                }
                _ => format!("f{idx}"),
            },
        }
    }

    fn object(&self, id: &str) -> Result<Object, ServiceError> {
        if id == "0" {
            return Ok(Object::Root);
        }
        let rest = id.strip_prefix('f').ok_or(NO_SUCH_OBJECT)?;
        let (idx_text, tail) = match rest.split_once('/') {
            Some((a, b)) => (a, Some(b)),
            None => (rest, None),
        };
        let idx: usize = idx_text.parse().map_err(|_| NO_SUCH_OBJECT)?;
        let root = self.folders.get(idx).ok_or(NO_SUCH_OBJECT)?;
        let rel = match tail {
            Some(t) => safe_rel(t)?,
            None => PathBuf::new(),
        };
        let path = if rel.as_os_str().is_empty() {
            root.clone()
        } else {
            root.join(&rel)
        };
        let meta = fs::symlink_metadata(&path).map_err(|_| NO_SUCH_OBJECT)?;
        if meta.file_type().is_symlink() {
            return Err(NO_SUCH_OBJECT);
        }
        if meta.is_dir() {
            Ok(Object::Folder { idx, rel })
        } else if meta.is_file()
            && let Some(kind) = MediaKind::from_path(&path)
        {
            Ok(Object::Item {
                idx,
                rel,
                kind,
                size: meta.len(),
            })
        } else {
            Err(NO_SUCH_OBJECT)
        }
    }

    fn file_url(&self, idx: usize, rel: &Path) -> String {
        let encoded = crate::http::url_encode_path(&rel.to_string_lossy());
        format!("http://{}:{}/f/{}/{}", self.ip, self.port, idx, encoded)
    }

    /// Handles one SOAP request for the named service. Returns the HTTP
    /// status and the XML body.
    pub fn soap(&self, service: &str, action: &str, body: &str) -> (u16, String) {
        let result = match service {
            "ContentDirectory" => self.content_directory(action, body),
            "ConnectionManager" => self.connection_manager(action),
            _ => Err(BAD_SEARCH),
        };
        match result {
            Ok((action, args)) => (
                200,
                soap_envelope(&format!(
                    "<u:{action}Response xmlns:u=\"{}\">{args}</u:{action}Response>",
                    service_urn(service)
                )),
            ),
            Err(e) => (500, soap_fault(e)),
        }
    }

    fn content_directory(
        &self,
        action: &str,
        body: &str,
    ) -> Result<(String, String), ServiceError> {
        match action {
            "Browse" => {
                let object_id = xml_value(body, "ObjectID").ok_or(INVALID_ARGS)?;
                let flag = xml_value(body, "BrowseFlag").ok_or(INVALID_ARGS)?;
                let starting = xml_value(body, "StartingIndex")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                let requested = xml_value(body, "RequestedCount")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                let reply = self.browse(&object_id, &flag, starting, requested)?;
                let args = format!(
                    "<Result>{}</Result><NumberReturned>{}</NumberReturned><TotalMatches>{}</TotalMatches><UpdateID>1</UpdateID>",
                    xml_escape(&reply.didl),
                    reply.returned,
                    reply.total
                );
                Ok(("Browse".into(), args))
            }
            "GetSearchCapabilities" => Ok((
                "GetSearchCapabilities".into(),
                "<SearchCaps></SearchCaps>".into(),
            )),
            "GetSortCapabilities" => Ok((
                "GetSortCapabilities".into(),
                "<SortCaps>dc:title</SortCaps>".into(),
            )),
            "GetSystemUpdateID" => Ok(("GetSystemUpdateID".into(), "<Id>1</Id>".into())),
            "Search" => Err(BAD_SEARCH),
            _ => Err(ServiceError {
                code: 401,
                description: "Invalid Action",
            }),
        }
    }

    fn connection_manager(&self, action: &str) -> Result<(String, String), ServiceError> {
        match action {
            "GetProtocolInfo" => Ok((
                "GetProtocolInfo".into(),
                format!(
                    "<Source>{}</Source><Sink></Sink>",
                    xml_escape(&protocol_info())
                ),
            )),
            "GetCurrentConnectionIDs" => Ok((
                "GetCurrentConnectionIDs".into(),
                "<ConnectionIDs>0</ConnectionIDs>".into(),
            )),
            "GetCurrentConnectionInfo" => Ok((
                "GetCurrentConnectionInfo".into(),
                "<RcsID>0</RcsID><AVTransportID>0</AVTransportID><ProtocolInfo></ProtocolInfo><PeerConnectionManager></PeerConnectionManager><PeerConnectionID>-1</PeerConnectionID><Direction>Output</Direction><Status>OK</Status>".into(),
            )),
            _ => Err(ServiceError {
                code: 401,
                description: "Invalid Action",
            }),
        }
    }
}

fn service_urn(service: &str) -> &'static str {
    if service == "ContentDirectory" {
        CONTENT_DIRECTORY
    } else {
        CONNECTION_MANAGER
    }
}

fn write_container(out: &mut String, id: &str, parent: &str, title: &str) {
    out.push_str(&format!(
        "<container id=\"{}\" parentID=\"{}\" restricted=\"1\" searchable=\"1\"><dc:title>{}</dc:title><upnp:class>object.container.storageFolder</upnp:class></container>",
        xml_escape(id),
        xml_escape(parent),
        xml_escape(title)
    ));
}

#[allow(clippy::too_many_arguments)]
fn write_item(
    out: &mut String,
    id: &str,
    parent: &str,
    title: &str,
    idx: usize,
    rel: &Path,
    kind: MediaKind,
    size: u64,
    catalog: &Catalog,
) {
    let mime = mime_of(rel).unwrap_or("application/octet-stream");
    let url = catalog.file_url(idx, rel);
    let protocol = format!("http-get:*:{mime}:{DLNA_FLAGS}");
    out.push_str(&format!(
        "<item id=\"{}\" parentID=\"{}\" restricted=\"1\"><dc:title>{}</dc:title><upnp:class>{}</upnp:class><res size=\"{}\" protocolInfo=\"{}\">{}</res></item>",
        xml_escape(id),
        xml_escape(parent),
        xml_escape(title),
        kind.upnp_class(),
        size,
        xml_escape(&protocol),
        xml_escape(&url)
    ));
}

pub fn soap_envelope(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body>{body}</s:Body></s:Envelope>"
    )
}

pub fn soap_fault(error: ServiceError) -> String {
    soap_envelope(&format!(
        "<s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>{}</errorCode><errorDescription>{}</errorDescription></UPnPError></detail></s:Fault>",
        error.code,
        xml_escape(error.description)
    ))
}

pub fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\n' && c != '\r' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn xml_unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp + 1..];
        let Some((entity, after)) = tail.split_once(';') else {
            out.push('&');
            rest = tail;
            continue;
        };
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = after;
            }
            None => {
                out.push('&');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The text inside the first element whose local name is `name`.
pub fn xml_value(body: &str, name: &str) -> Option<String> {
    let mut i = 0;
    while let Some(rel) = body[i..].find('<') {
        let start = i + rel;
        let gt = body[start..].find('>')? + start;
        let inner = &body[start + 1..gt];
        i = gt + 1;
        if inner.starts_with('/') || inner.starts_with('?') || inner.starts_with('!') {
            continue;
        }
        let tag = inner.trim_end_matches('/').trim();
        let first = tag.split_whitespace().next().unwrap_or("");
        let local = first.rsplit(':').next().unwrap_or(first);
        if local != name {
            continue;
        }
        let mut j = i;
        while let Some(close_rel) = body[j..].find("</") {
            let close = j + close_rel;
            let end = body[close..].find('>')? + close;
            let close_tag = body[close + 2..end].trim();
            let close_local = close_tag.rsplit(':').next().unwrap_or(close_tag);
            if close_local == name {
                return Some(xml_unescape(body[i..close].trim()));
            }
            j = end + 1;
        }
        return None;
    }
    None
}

fn safe_rel(text: &str) -> Result<PathBuf, ServiceError> {
    if text.is_empty() {
        return Err(NO_SUCH_OBJECT);
    }
    let mut rel = PathBuf::new();
    for part in text.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains('\0') {
            return Err(NO_SUCH_OBJECT);
        }
        rel.push(part);
    }
    Ok(rel)
}

const CONTENT_DIRECTORY_SCPD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<scpd xmlns="urn:schemas-upnp-org:service-1-0">
<specVersion><major>1</major><minor>0</minor></specVersion>
<actionList>
<action><name>Browse</name><argumentList>
<argument><name>ObjectID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_ObjectID</relatedStateVariable></argument>
<argument><name>BrowseFlag</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_BrowseFlag</relatedStateVariable></argument>
<argument><name>Filter</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Filter</relatedStateVariable></argument>
<argument><name>StartingIndex</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Index</relatedStateVariable></argument>
<argument><name>RequestedCount</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>SortCriteria</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_SortCriteria</relatedStateVariable></argument>
<argument><name>Result</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Result</relatedStateVariable></argument>
<argument><name>NumberReturned</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>TotalMatches</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>UpdateID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_UpdateID</relatedStateVariable></argument>
</argumentList></action>
<action><name>Search</name><argumentList>
<argument><name>ContainerID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_ObjectID</relatedStateVariable></argument>
<argument><name>SearchCriteria</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_SearchCriteria</relatedStateVariable></argument>
<argument><name>Filter</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Filter</relatedStateVariable></argument>
<argument><name>StartingIndex</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Index</relatedStateVariable></argument>
<argument><name>RequestedCount</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>SortCriteria</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_SortCriteria</relatedStateVariable></argument>
<argument><name>Result</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Result</relatedStateVariable></argument>
<argument><name>NumberReturned</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>TotalMatches</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Count</relatedStateVariable></argument>
<argument><name>UpdateID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_UpdateID</relatedStateVariable></argument>
</argumentList></action>
<action><name>GetSearchCapabilities</name><argumentList><argument><name>SearchCaps</name><direction>out</direction><relatedStateVariable>SearchCapabilities</relatedStateVariable></argument></argumentList></action>
<action><name>GetSortCapabilities</name><argumentList><argument name="SortCaps" /></argumentList></action>
<action><name>GetSystemUpdateID</name><argumentList><argument><name>Id</name><direction>out</direction><relatedStateVariable>SystemUpdateID</relatedStateVariable></argument></argumentList></action>
</actionList>
<serviceStateTable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ObjectID</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Result</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_SearchCriteria</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_BrowseFlag</name><dataType>string</dataType><allowedValueList><allowedValue>BrowseMetadata</allowedValue><allowedValue>BrowseDirectChildren</allowedValue></allowedValueList></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Filter</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_SortCriteria</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Index</name><dataType>ui4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Count</name><dataType>ui4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_UpdateID</name><dataType>ui4</dataType></stateVariable>
<stateVariable sendEvents="yes"><name>SystemUpdateID</name><dataType>ui4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>SearchCapabilities</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>SortCapabilities</name><dataType>string</dataType></stateVariable>
</serviceStateTable>
</scpd>
"#;

const CONNECTION_MANAGER_SCPD: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<scpd xmlns="urn:schemas-upnp-org:service-1-0">
<specVersion><major>1</major><minor>0</minor></specVersion>
<actionList>
<action><name>GetProtocolInfo</name><argumentList>
<argument><name>Source</name><direction>out</direction><relatedStateVariable>SourceProtocolInfo</relatedStateVariable></argument>
<argument><name>Sink</name><direction>out</direction><relatedStateVariable>SinkProtocolInfo</relatedStateVariable></argument>
</argumentList></action>
<action><name>GetCurrentConnectionIDs</name><argumentList>
<argument><name>ConnectionIDs</name><direction>out</direction><relatedStateVariable>CurrentConnectionIDs</relatedStateVariable></argument>
</argumentList></action>
<action><name>GetCurrentConnectionInfo</name><argumentList>
<argument><name>ConnectionID</name><direction>in</direction><relatedStateVariable>A_ARG_TYPE_ConnectionID</relatedStateVariable></argument>
<argument><name>RcsID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_RcsID</relatedStateVariable></argument>
<argument><name>AVTransportID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_AVTransportID</relatedStateVariable></argument>
<argument><name>ProtocolInfo</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ProtocolInfo</relatedStateVariable></argument>
<argument><name>PeerConnectionManager</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionManager</relatedStateVariable></argument>
<argument><name>PeerConnectionID</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionID</relatedStateVariable></argument>
<argument><name>Direction</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_Direction</relatedStateVariable></argument>
<argument><name>Status</name><direction>out</direction><relatedStateVariable>A_ARG_TYPE_ConnectionStatus</relatedStateVariable></argument>
</argumentList></action>
</actionList>
<serviceStateTable>
<stateVariable sendEvents="yes"><name>SourceProtocolInfo</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="yes"><name>SinkProtocolInfo</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="yes"><name>CurrentConnectionIDs</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionStatus</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionManager</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_Direction</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ProtocolInfo</name><dataType>string</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_ConnectionID</name><dataType>i4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_AVTransportID</name><dataType>i4</dataType></stateVariable>
<stateVariable sendEvents="no"><name>A_ARG_TYPE_RcsID</name><dataType>i4</dataType></stateVariable>
</serviceStateTable>
</scpd>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_catalog(name: &str) -> (Catalog, PathBuf) {
        let dir = std::env::temp_dir().join(format!("cpz-beam-dlna-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let videos = dir.join("Videos");
        let sub = videos.join("Shows");
        fs::create_dir_all(&sub).unwrap();
        fs::write(videos.join("Film.mp4"), b"1234567890").unwrap();
        fs::write(videos.join("notes.txt"), b"hidden from media").unwrap();
        fs::write(sub.join("Episode.mkv"), b"abcdef").unwrap();
        fs::write(videos.join(".hidden.mp4"), b"no").unwrap();
        let cat = Catalog::new(
            "Beam",
            "00000000-0000-4000-8000-000000000001",
            "192.168.1.20",
            8500,
            vec![videos],
        );
        (cat, dir)
    }

    #[test]
    fn media_kinds_and_mimes() {
        assert_eq!(
            MediaKind::from_path(Path::new("a.MP4")),
            Some(MediaKind::Video)
        );
        assert_eq!(
            MediaKind::from_path(Path::new("a.flac")),
            Some(MediaKind::Audio)
        );
        assert_eq!(
            MediaKind::from_path(Path::new("a.jpeg")),
            Some(MediaKind::Image)
        );
        assert_eq!(MediaKind::from_path(Path::new("a.txt")), None);
        assert_eq!(mime_of(Path::new("a.mp4")), Some("video/mp4"));
        assert_eq!(mime_of(Path::new("a.MKV")), Some("video/x-matroska"));
        assert!(protocol_info().contains("http-get:*:video/mp4:"));
    }

    #[test]
    fn description_is_well_formed() {
        let (cat, dir) = temp_catalog("desc");
        let xml = cat.description_xml();
        assert!(xml.contains("<friendlyName>Beam</friendlyName>"));
        assert!(xml.contains(&format!("<UDN>uuid:{}</UDN>", cat.uuid)));
        assert!(xml.contains("<URLBase>http://192.168.1.20:8500/</URLBase>"));
        assert!(xml.contains(CONTENT_DIRECTORY));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn children_lists_folders_then_media() {
        let (cat, dir) = temp_catalog("children");
        let root = cat.children("0").unwrap();
        assert_eq!(root.len(), 1);
        assert_eq!(root[0].id, "f0");
        assert_eq!(root[0].title, "Videos");
        let kids = cat.children("f0").unwrap();
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[0].title, "Shows");
        assert_eq!(kids[1].title, "Film.mp4");
        assert_eq!(kids[1].size, 10);
        let sub = cat.children("f0/Shows").unwrap();
        assert_eq!(sub[0].title, "Episode.mkv");
        assert!(cat.children("f0/../etc").is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn browse_makes_didl() {
        let (cat, dir) = temp_catalog("browse");
        let reply = cat.browse("f0", "BrowseDirectChildren", 0, 0).unwrap();
        assert_eq!(reply.returned, 2);
        assert_eq!(reply.total, 2);
        assert!(reply.didl.contains("<dc:title>Film.mp4</dc:title>"));
        assert!(reply.didl.contains("http://192.168.1.20:8500/f/0/Film.mp4"));
        assert!(reply.didl.contains("object.item.videoItem"));
        assert!(reply.didl.contains("video/mp4"));
        let meta = cat.browse("f0/Film.mp4", "BrowseMetadata", 0, 0).unwrap();
        assert_eq!(meta.returned, 1);
        assert!(meta.didl.contains("parentID=\"f0\""));
        let page = cat.browse("f0", "BrowseDirectChildren", 1, 1).unwrap();
        assert_eq!(page.returned, 1);
        assert_eq!(page.total, 2);
        assert!(page.didl.contains("Film.mp4"));
        assert!(cat.browse("nope", "BrowseDirectChildren", 0, 0).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn soap_browse_and_faults() {
        let (cat, dir) = temp_catalog("soap");
        let body = "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:Browse xmlns:u=\"urn:schemas-upnp-org:service:ContentDirectory:1\"><ObjectID>f0</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag><Filter>*</Filter><StartingIndex>0</StartingIndex><RequestedCount>0</RequestedCount><SortCriteria></SortCriteria></u:Browse></s:Body></s:Envelope>";
        let (status, xml) = cat.soap("ContentDirectory", "Browse", body);
        assert_eq!(status, 200);
        assert!(xml.contains("BrowseResponse"));
        assert!(xml.contains("Film.mp4"));
        assert!(xml.contains("<NumberReturned>2</NumberReturned>"));
        let (status, xml) = cat.soap(
            "ContentDirectory",
            "Browse",
            "<ObjectID>missing</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag>",
        );
        assert_eq!(status, 500);
        assert!(xml.contains("<errorCode>701</errorCode>"));
        let (status, xml) = cat.soap("ContentDirectory", "GetSortCapabilities", "");
        assert_eq!(status, 200);
        assert!(xml.contains("<SortCaps>dc:title</SortCaps>"));
        let (status, xml) = cat.soap("ConnectionManager", "GetProtocolInfo", "");
        assert_eq!(status, 200);
        assert!(xml.contains("video/mp4"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn xml_helpers() {
        assert_eq!(xml_escape("a&<b>\"c\""), "a&amp;&lt;b&gt;&quot;c&quot;");
        assert_eq!(xml_unescape("a&amp;&lt;b&gt;&#65;"), "a&<b>A");
        let body = "<u:ObjectID>f0/x</u:ObjectID><RequestedCount>5</RequestedCount>";
        assert_eq!(xml_value(body, "ObjectID").as_deref(), Some("f0/x"));
        assert_eq!(xml_value(body, "RequestedCount").as_deref(), Some("5"));
        assert_eq!(xml_value(body, "Missing"), None);
    }
}
