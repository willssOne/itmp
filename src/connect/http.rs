//! Just enough HTTP/1.1 for the Connect server: read one request (with size caps), write one
//! reply (JSON, bytes, or a file with Range support).

use serde_json::Value;
use std::fs::File;
use std::io::{self, BufRead, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Request line and headers together.
pub const MAX_HEAD: usize = 16 * 1024;
/// Largest request body. The biggest real body is a `/pair` JSON, a few hundred bytes.
pub const MAX_BODY: usize = 64 * 1024;
const MAX_HEADERS: usize = 100;

#[derive(Debug)]
pub struct Request {
    pub method: String,
    /// Raw request target as sent: path plus query. The signature covers this exact text.
    pub target: String,
    /// Path without the query string.
    pub path: String,
    /// Header names lowercased, values trimmed.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub keep_alive: bool,
}

impl Request {
    /// `name` must be lowercase.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
pub enum ReadError {
    /// The connection ended, timed out, or broke before a full request arrived. Nothing to send
    /// back, so the connection just closes.
    Closed,
    /// Send this status back, then close.
    Status(u16, &'static str),
}

/// Reads one `\n`-terminated line, charging its bytes to `budget`. None at end of stream.
fn read_line<R: BufRead>(r: &mut R, budget: &mut usize) -> Result<Option<String>, ReadError> {
    let mut buf = Vec::new();
    let limit = (*budget as u64).saturating_add(1);
    let n = r
        .by_ref()
        .take(limit)
        .read_until(b'\n', &mut buf)
        .map_err(|_| ReadError::Closed)?;
    if n == 0 {
        return Ok(None);
    }
    if n > *budget {
        return Err(ReadError::Status(431, "Request headers are too large"));
    }
    if buf.last() != Some(&b'\n') {
        // Stream ended in the middle of a line.
        return Err(ReadError::Closed);
    }
    *budget -= n;
    while matches!(buf.last(), Some(b'\n' | b'\r')) {
        buf.pop();
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| ReadError::Status(400, "Bad request"))
}

/// Reads one request. Bodies larger than `body_limit` are refused without being read.
pub fn read_request<R: BufRead>(r: &mut R, body_limit: usize) -> Result<Request, ReadError> {
    let mut budget = MAX_HEAD;
    let request_line = loop {
        match read_line(r, &mut budget)? {
            None => return Err(ReadError::Closed),
            Some(line) if line.is_empty() => continue,
            Some(line) => break line,
        }
    };

    let mut parts = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(ReadError::Status(400, "Bad request line"));
    };
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return Err(ReadError::Status(400, "Bad request line"));
    }

    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let line = read_line(r, &mut budget)?.ok_or(ReadError::Closed)?;
        if line.is_empty() {
            break;
        }
        if headers.len() >= MAX_HEADERS {
            return Err(ReadError::Status(431, "Too many headers"));
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(ReadError::Status(400, "Bad header"));
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
    }

    let find = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    if find("transfer-encoding").is_some() {
        return Err(ReadError::Status(501, "Chunked bodies aren't supported"));
    }
    let len: usize = match find("content-length") {
        Some(v) => v
            .parse()
            .map_err(|_| ReadError::Status(400, "Bad Content-Length"))?,
        None => 0,
    };
    if len > body_limit {
        return Err(ReadError::Status(413, "Body is too large"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body).map_err(|_| ReadError::Closed)?;

    let connection = find("connection").unwrap_or("").to_ascii_lowercase();
    let keep_alive = if version == "HTTP/1.0" {
        connection.contains("keep-alive")
    } else {
        !connection.contains("close")
    };
    let path = target.split_once('?').map_or(target, |(p, _)| p).to_string();
    Ok(Request {
        method: method.to_string(),
        target: target.to_string(),
        path,
        headers,
        body,
        keep_alive,
    })
}

/// Decodes `%XX` escapes. None for bad escapes or bytes that aren't UTF-8.
pub fn percent_decode(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = (*bytes.get(i + 1)? as char).to_digit(16)?;
            let lo = (*bytes.get(i + 2)? as char).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// What a `Range` header asks for, resolved against the file length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeSpec {
    /// No usable range: send the whole file with 200.
    Full,
    /// Inclusive byte positions, already clipped to the file: 206.
    Partial(u64, u64),
    /// Outside the file: 416.
    Unsatisfiable,
}

/// Parses a single `bytes=` range. Multiple ranges and malformed headers fall back to `Full`,
/// which RFC 9110 allows.
pub fn parse_range(header: &str, len: u64) -> RangeSpec {
    let h = header.trim();
    if !h.as_bytes().get(..6).is_some_and(|p| p.eq_ignore_ascii_case(b"bytes=")) {
        return RangeSpec::Full;
    }
    let spec = &h[6..];
    if spec.contains(',') {
        return RangeSpec::Full;
    }
    let Some((a, b)) = spec.trim().split_once('-') else {
        return RangeSpec::Full;
    };
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        // Suffix range: the last N bytes.
        let Ok(suffix) = b.parse::<u64>() else {
            return RangeSpec::Full;
        };
        if suffix == 0 || len == 0 {
            return RangeSpec::Unsatisfiable;
        }
        return RangeSpec::Partial(len.saturating_sub(suffix), len - 1);
    }
    let Ok(start) = a.parse::<u64>() else {
        return RangeSpec::Full;
    };
    if start >= len {
        return RangeSpec::Unsatisfiable;
    }
    let end = if b.is_empty() {
        len - 1
    } else {
        let Ok(end) = b.parse::<u64>() else {
            return RangeSpec::Full;
        };
        if end < start {
            return RangeSpec::Full;
        }
        end.min(len - 1)
    };
    RangeSpec::Partial(start, end)
}

/// One response, before it's written.
pub enum Reply {
    Json(u16, Value),
    Bytes {
        status: u16,
        content_type: &'static str,
        body: Vec<u8>,
    },
    /// A file on disk, streamed. Honors `Range`.
    File {
        path: PathBuf,
        content_type: &'static str,
    },
}

impl Reply {
    /// `{"error": msg}` with the given status.
    pub fn error(status: u16, msg: &str) -> Reply {
        Reply::Json(status, serde_json::json!({ "error": msg }))
    }
}

/// Writes a complete reply. `range` is the request's `Range` header, if any.
pub fn write_reply<W: Write>(
    w: &mut W,
    reply: Reply,
    range: Option<&str>,
    keep_alive: bool,
) -> io::Result<()> {
    match reply {
        Reply::Json(status, value) => {
            let body = serde_json::to_vec(&value).map_err(io::Error::other)?;
            write_body(w, status, "application/json", &body, keep_alive)
        }
        Reply::Bytes {
            status,
            content_type,
            body,
        } => write_body(w, status, content_type, &body, keep_alive),
        Reply::File { path, content_type } => {
            write_file(w, &path, content_type, range, keep_alive)
        }
    }
}

fn write_head<W: Write>(
    w: &mut W,
    status: u16,
    content_type: &str,
    len: u64,
    extra: &[(&str, String)],
    keep_alive: bool,
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {len}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: {}\r\n",
        reason(status),
        if keep_alive { "keep-alive" } else { "close" },
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    w.write_all(head.as_bytes())
}

fn write_body<W: Write>(
    w: &mut W,
    status: u16,
    content_type: &str,
    body: &[u8],
    keep_alive: bool,
) -> io::Result<()> {
    write_head(w, status, content_type, body.len() as u64, &[], keep_alive)?;
    w.write_all(body)?;
    w.flush()
}

fn write_file<W: Write>(
    w: &mut W,
    path: &Path,
    content_type: &str,
    range: Option<&str>,
    keep_alive: bool,
) -> io::Result<()> {
    let Ok(mut file) = File::open(path) else {
        return write_body(
            w,
            404,
            "application/json",
            br#"{"error":"Not found"}"#,
            keep_alive,
        );
    };
    let len = file.metadata()?.len();
    match range.map_or(RangeSpec::Full, |r| parse_range(r, len)) {
        RangeSpec::Full => {
            write_head(w, 200, content_type, len, &[], keep_alive)?;
            io::copy(&mut (&mut file).take(len), w)?;
        }
        RangeSpec::Partial(start, end) => {
            file.seek(SeekFrom::Start(start))?;
            let n = end - start + 1;
            let extra = [("Content-Range", format!("bytes {start}-{end}/{len}"))];
            write_head(w, 206, content_type, n, &extra, keep_alive)?;
            io::copy(&mut file.take(n), w)?;
        }
        RangeSpec::Unsatisfiable => {
            let extra = [("Content-Range", format!("bytes */{len}"))];
            write_head(w, 416, "application/json", 0, &extra, keep_alive)?;
        }
    }
    w.flush()
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        416 => "Range Not Satisfiable",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Error",
    }
}
