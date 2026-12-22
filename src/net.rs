//! Web requests made inside the app. Connections stay open between requests, so only the first
//! one to a host pays for the handshake, and nothing has to be started for it (on Windows,
//! launching `curl.exe` cost more than the request itself, and it garbled song names that the
//! system's code page doesn't have).

use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use ureq::http::Uri;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{config::Config, Agent};

pub const BROWSER: &str =
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36";
const APP: &str = "pear-music/1.7 (https://github.com/willssOne/itmp)";
/// Bigger answers than this are never expected from a web service.
const MAX_BODY: u64 = 32 * 1024 * 1024;

/// Which kind of address to try first.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Family {
    V4,
    V6,
}

/// The system's name lookup, with one address family first. Many home networks hand out IPv6
/// addresses that don't work, and trying those first means waiting for a timeout.
#[derive(Debug)]
struct Preferring(Family, DefaultResolver);

impl Resolver for Preferring {
    fn resolve(&self, uri: &Uri, config: &Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.1.resolve(uri, config, timeout)?;
        let mut sorted = self.empty();
        for first in [true, false] {
            for addr in found.iter().filter(|a| (a.is_ipv6() == (self.0 == Family::V6)) == first) {
                sorted.push(*addr);
            }
        }
        Ok(sorted)
    }
}

fn agent(family: Family) -> &'static Agent {
    static V4: OnceLock<Agent> = OnceLock::new();
    static V6: OnceLock<Agent> = OnceLock::new();
    let cell = if family == Family::V4 { &V4 } else { &V6 };
    cell.get_or_init(|| {
        static ROOTS: OnceLock<RootCerts> = OnceLock::new();
        // The system's own list, so virus scanners and company networks that inspect traffic work.
        let roots = ROOTS.get_or_init(|| {
            let found = rustls_native_certs::load_native_certs();
            RootCerts::Specific(Arc::new(found.certs.iter().map(|c| Certificate::from_der(c).to_owned()).collect()))
        });
        // Deprecated in favour of a C library that needs its own build tools on every system; ring
        // is what the rest of the app's dependencies use too.
        #[allow(deprecated)]
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .root_certs(roots.clone())
            .build();
        let config = Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(4)))
            .max_idle_connections(24)
            .max_idle_connections_per_host(6)
            .max_idle_age(Duration::from_secs(50))
            .input_buffer_size(64 * 1024)
            .build();
        Agent::with_parts(config, DefaultConnector::default(), Preferring(family, DefaultResolver::default()))
    })
}

pub struct Request {
    url: String,
    headers: Vec<(String, String)>,
    agent: String,
    body: Option<Vec<u8>>,
    timeout: Duration,
    limit: u64,
    tries: u32,
}

pub struct Reply {
    pub status: u16,
    pub body: Vec<u8>,
    headers: ureq::http::HeaderMap,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn json(&self) -> Option<serde_json::Value> {
        serde_json::from_slice(&self.body).ok()
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }
}

pub fn get(url: &str) -> Request {
    Request {
        url: url.into(),
        headers: Vec::new(),
        agent: APP.into(),
        body: None,
        timeout: Duration::from_secs(10),
        limit: MAX_BODY,
        tries: 1,
    }
}

pub fn post(url: &str, body: impl Into<Vec<u8>>) -> Request {
    Request { body: Some(body.into()), ..get(url) }
}

/// A form post, with its values percent-encoded.
pub fn form(url: &str, fields: &[(&str, &str)]) -> Request {
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish();
    post(url, body).header("Content-Type", "application/x-www-form-urlencoded")
}

impl Request {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
    /// Adds percent-encoded query parameters.
    pub fn query(mut self, params: &[(&str, &str)]) -> Self {
        let sep = if self.url.contains('?') { '&' } else { '?' };
        let q = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(params).finish();
        self.url = format!("{}{sep}{q}", self.url);
        self
    }
    pub fn agent(mut self, name: &str) -> Self {
        self.agent = name.into();
        self
    }
    /// Seconds the whole exchange may take.
    pub fn timeout(mut self, secs: u64) -> Self {
        self.timeout = Duration::from_secs(secs);
        self
    }
    /// Longest answer to accept, in bytes.
    pub fn limit(mut self, bytes: u64) -> Self {
        self.limit = bytes;
        self
    }
    /// How often to try before giving up on a connection that fails.
    pub fn tries(mut self, n: u32) -> Self {
        self.tries = n.max(1);
        self
    }

    fn call(&self) -> Result<ureq::http::Response<ureq::Body>, String> {
        // YouTube's audio links only work from the address they were made for.
        let v6 = self.url.split(['?', '&']).any(|p| {
            p.strip_prefix("ip=").is_some_and(|ip| ip.contains(':') || ip.contains("%3A") || ip.contains("%3a"))
        });
        let agent = agent(if v6 { Family::V6 } else { Family::V4 });
        let mut last = String::new();
        for attempt in 0..self.tries {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(400 * attempt as u64));
            }
            let sent = match &self.body {
                Some(body) => {
                    let mut r = agent.post(&self.url).header("User-Agent", &self.agent);
                    for (k, v) in &self.headers {
                        r = r.header(k, v);
                    }
                    r.config().timeout_global(Some(self.timeout)).build().send(&body[..])
                }
                None => {
                    let mut r = agent.get(&self.url).header("User-Agent", &self.agent);
                    for (k, v) in &self.headers {
                        r = r.header(k, v);
                    }
                    r.config().timeout_global(Some(self.timeout)).build().call()
                }
            };
            match sent {
                Ok(reply) => return Ok(reply),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }

    /// Any answer from the server counts, errors included: check `status`.
    pub fn send(&self) -> Result<Reply, String> {
        let mut reply = self.call()?;
        let status = reply.status().as_u16();
        let headers = std::mem::take(reply.headers_mut());
        let body = reply.body_mut().with_config().limit(self.limit).read_to_vec().map_err(|e| e.to_string())?;
        Ok(Reply { status, body, headers })
    }

    /// The JSON of a successful answer.
    pub fn json(&self) -> Option<serde_json::Value> {
        self.send().ok().filter(Reply::ok)?.json()
    }

    /// Writes a successful answer to `dest`, which only appears once it is complete.
    pub fn save(&self, dest: &Path) -> Result<u64, String> {
        let t0 = Instant::now();
        let reply = self.call()?;
        if !reply.status().is_success() {
            return Err(format!("the server answered {}", reply.status().as_u16()));
        }
        let expected = reply.headers().get("content-length").and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
        let encoded = reply.headers().contains_key("content-encoding");
        let part = dest.with_extension(format!("{}.part", std::process::id()));
        let write = || -> io::Result<u64> {
            let mut from = reply.into_body().into_with_config().limit(u64::MAX).reader();
            let mut to = io::BufWriter::with_capacity(256 * 1024, fs::File::create(&part)?);
            let mut buf = vec![0; 64 * 1024];
            let mut total = 0;
            loop {
                let n = from.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                to.write_all(&buf[..n])?;
                total += n as u64;
            }
            to.flush()?;
            Ok(total)
        };
        let done = write().map_err(|e| e.to_string()).and_then(|n| match expected {
            Some(want) if want != n && !encoded => Err("the download stopped early".into()),
            _ => fs::rename(&part, dest).map(|_| n).map_err(|e| e.to_string()),
        });
        if done.is_err() {
            let _ = fs::remove_file(&part);
        } else if t0.elapsed() > Duration::from_secs(5) {
            crate::devstats::event(format!("downloaded {} in {:.1}s", dest.display(), t0.elapsed().as_secs_f64()));
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// Answers `answers` requests on one connection and returns the request lines and bodies.
    fn serve(answers: Vec<&'static str>) -> (String, std::thread::JoinHandle<(usize, Vec<String>)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let job = std::thread::spawn(move || {
            let (mut seen, mut connections, mut left) = (Vec::new(), 0, answers.into_iter());
            let mut next = left.next();
            while next.is_some() {
                let (socket, _) = listener.accept().unwrap();
                connections += 1;
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                while let Some(answer) = next {
                    let (mut head, mut length) = (String::new(), 0);
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            break;
                        }
                        if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = n.trim().parse().unwrap();
                        }
                        if line == "\r\n" {
                            break;
                        }
                        head.push_str(&line);
                    }
                    if head.is_empty() {
                        break;
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    seen.push(head + &String::from_utf8(body).unwrap());
                    (&socket).write_all(answer.as_bytes()).unwrap();
                    next = left.next();
                }
            }
            (connections, seen)
        });
        (base, job)
    }

    #[test]
    fn requests_share_a_connection_and_keep_accents() {
        let ok = "HTTP/1.1 200 OK\r\nContent-Length: 11\r\n\r\n{\"a\": \"ë\"}";
        let (base, job) = serve(vec![ok, "HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\nno"]);
        let v = get(&base).query(&[("q", "Monëy & so big")]).json().unwrap();
        assert_eq!(v["a"], "ë");
        let miss = form(&base, &[("name", "Yeat ツ")]).send().unwrap();
        assert_eq!((miss.status, miss.ok(), miss.text().as_str()), (404, false, "no"));
        let (connections, seen) = job.join().unwrap();
        assert_eq!(connections, 1);
        assert!(seen[0].starts_with("GET /?q=Mon%C3%ABy+%26+so+big HTTP/1.1"));
        assert!(seen[1].ends_with("name=Yeat+%E3%83%84"));
    }

    #[test]
    fn a_cut_off_download_leaves_no_file() {
        let (base, job) = serve(vec!["HTTP/1.1 200 OK\r\nContent-Length: 50\r\nConnection: close\r\n\r\nshort"]);
        let dest = std::env::temp_dir().join(format!("pear-net-{}.bin", std::process::id()));
        assert!(get(&base).save(&dest).is_err());
        assert!(!dest.exists() && !dest.with_extension(format!("{}.part", std::process::id())).exists());
        job.join().unwrap();
    }
}
