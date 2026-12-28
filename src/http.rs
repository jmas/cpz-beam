//! Just enough HTTP and text encoding for Beam's server.

pub const MAX_HEAD: usize = 16 * 1024;
pub const MAX_BODY: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadRequest;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    /// Path without the query string.
    pub path: String,
    pub query: String,
    /// Lowercase header names.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// The full request length once the headers and body are in `buf`.
/// None means wait for more bytes; Err means it will never be valid.
pub fn request_complete(buf: &[u8]) -> Result<Option<usize>, BadRequest> {
    let Some(end) = find_head_end(buf) else {
        return if buf.len() > MAX_HEAD {
            Err(BadRequest)
        } else {
            Ok(None)
        };
    };
    let head = std::str::from_utf8(&buf[..end]).map_err(|_| BadRequest)?;
    let mut length = 0usize;
    for line in head.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().map_err(|_| BadRequest)?;
            if length > MAX_BODY {
                return Err(BadRequest);
            }
        }
    }
    let total = end + 4 + length;
    Ok((buf.len() >= total).then_some(total))
}

fn find_head_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

pub fn parse_request(raw: &[u8]) -> Result<Request, BadRequest> {
    let end = find_head_end(raw).ok_or(BadRequest)?;
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| BadRequest)?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next().ok_or(BadRequest)?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or(BadRequest)?.to_ascii_uppercase();
    let mut target = parts.next().ok_or(BadRequest)?.to_string();
    if let Some(rest) = target.strip_prefix("http://")
        && let Some(slash) = rest.find('/')
    {
        target = rest[slash..].to_string();
    }
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q.to_string()),
        None => (target, String::new()),
    };
    let mut headers = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }
    let body_start = end + 4;
    let body = raw.get(body_start..).unwrap_or(&[]).to_vec();
    Ok(Request {
        method,
        path,
        query,
        headers,
        body,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Full,
    Partial { start: u64, end: u64 },
    Unsatisfiable,
}

/// Parses one `bytes=` range against a file of `total` bytes.
pub fn parse_range(value: &str, total: u64) -> Range {
    let Some(spec) = value.trim().strip_prefix("bytes=") else {
        return Range::Full;
    };
    let first = spec.split(',').next().unwrap_or("").trim();
    let Some((start_text, end_text)) = first.split_once('-') else {
        return Range::Full;
    };
    let start_text = start_text.trim();
    let end_text = end_text.trim();
    if total == 0 {
        return Range::Unsatisfiable;
    }
    if start_text.is_empty() {
        let Ok(suffix) = end_text.parse::<u64>() else {
            return Range::Full;
        };
        if suffix == 0 {
            return Range::Unsatisfiable;
        }
        let start = total.saturating_sub(suffix);
        return Range::Partial {
            start,
            end: total - 1,
        };
    }
    let Ok(start) = start_text.parse::<u64>() else {
        return Range::Full;
    };
    if start >= total {
        return Range::Unsatisfiable;
    }
    let end = if end_text.is_empty() {
        total - 1
    } else {
        let Ok(end) = end_text.parse::<u64>() else {
            return Range::Full;
        };
        if end < start {
            return Range::Full;
        }
        end.min(total - 1)
    };
    Range::Partial { start, end }
}

/// Percent-encodes a relative path, keeping `/` between its parts.
pub fn url_encode_path(path: &str) -> String {
    let mut out = String::new();
    for b in path.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(*b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Decodes percent escapes as UTF-8. Invalid escapes or bytes give None.
pub fn url_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = bytes.get(i + 1..i + 3)?;
                let hi = (hex[0] as char).to_digit(16)?;
                let lo = (hex[1] as char).to_digit(16)?;
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

pub fn percent_encode_query(text: &str) -> String {
    url_encode_path(text).replace('/', "%2F")
}

pub fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        _ => "OK",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(
            parse_range("bytes=0-99", 1000),
            Range::Partial { start: 0, end: 99 }
        );
        assert_eq!(
            parse_range("bytes=900-", 1000),
            Range::Partial {
                start: 900,
                end: 999
            }
        );
        assert_eq!(
            parse_range("bytes=-100", 1000),
            Range::Partial {
                start: 900,
                end: 999
            }
        );
        assert_eq!(
            parse_range("bytes=990-2000", 1000),
            Range::Partial {
                start: 990,
                end: 999
            }
        );
        assert_eq!(parse_range("bytes=1000-", 1000), Range::Unsatisfiable);
        assert_eq!(parse_range("bytes=-0", 1000), Range::Unsatisfiable);
        assert_eq!(parse_range("bytes=50-10", 1000), Range::Full);
        assert_eq!(parse_range("items=0-1", 1000), Range::Full);
        assert_eq!(
            parse_range("bytes=0-1, 5-9", 100),
            Range::Partial { start: 0, end: 1 }
        );
    }

    #[test]
    fn urls() {
        let p = "My Films/Amélie (2001) & co.mp4";
        let e = url_encode_path(p);
        assert_eq!(e, "My%20Films/Am%C3%A9lie%20%282001%29%20%26%20co.mp4");
        assert_eq!(url_decode(&e).unwrap(), p);
        assert_eq!(url_decode("%zz"), None);
        assert_eq!(html_escape("<a & \"b\">"), "&lt;a &amp; &quot;b&quot;&gt;");
    }

    #[test]
    fn requests() {
        let raw = b"GET /f/0/a.mp4 HTTP/1.1\r\nHost: x\r\nRange: bytes=0-1\r\n\r\n";
        assert_eq!(request_complete(raw).unwrap(), Some(raw.len()));
        let req = parse_request(raw).unwrap();
        assert_eq!(req.method, "GET");
        assert_eq!(req.path, "/f/0/a.mp4");
        assert_eq!(req.header("range"), Some("bytes=0-1"));
        assert!(request_complete(b"GET / HTTP/1.1\r\n").unwrap().is_none());
        let post = b"POST /x HTTP/1.1\r\nContent-Length: 4\r\n\r\nab";
        assert!(request_complete(post).unwrap().is_none());
        let post = b"POST /x HTTP/1.1\r\nContent-Length: 4\r\n\r\nabcd";
        assert_eq!(request_complete(post).unwrap(), Some(post.len()));
    }
}
