//! Pairing codes, pairing keys and request signatures (protocol sections "Pairing" and
//! "Signed requests").

use base64::Engine as _;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

/// How long a pairing code works.
pub const PAIR_TTL: Duration = Duration::from_secs(120);
/// Wrong guesses before the code is cancelled.
pub const MAX_WRONG: u32 = 5;
/// Largest difference allowed between a signed request's time and this PC's clock. Also the
/// largest amount a signed request's time may be in the future, for every request.
pub const MAX_SKEW_SECS: u64 = 120;
/// How old a signed media request may be. AVPlayer signs `/audio/...` (or `/cover/...`) once and
/// reuses those headers for every later Range request while a song plays, so they can be hours
/// old. Future times still get the `MAX_SKEW_SECS` limit.
pub const MAX_MEDIA_AGE_SECS: u64 = 6 * 60 * 60;

/// The oldest signed time accepted for this request: 6 hours for GET `/audio/` and `/cover/`,
/// 120 seconds for everything else.
pub fn max_age_secs(method: &str, target: &str) -> u64 {
    let path = target.split_once('?').map_or(target, |(p, _)| p);
    let media = method == "GET" && (path.starts_with("/audio/") || path.starts_with("/cover/"));
    if media {
        MAX_MEDIA_AGE_SECS
    } else {
        MAX_SKEW_SECS
    }
}

/// The code on screen while pairing is open.
pub struct Pairing {
    code: String,
    expires: Instant,
    wrong: u32,
}

/// Outcome of one `/pair` attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    /// Right code. Pairing closes and the phone is stored.
    Accepted,
    /// Wrong code (403). The code is cancelled after `MAX_WRONG` wrong guesses.
    Wrong,
    /// Pairing isn't open (409).
    Closed,
}

impl Pairing {
    /// Opens pairing with a new random code.
    pub fn open(now: Instant) -> Pairing {
        Pairing::with_code(random_code(), now)
    }

    pub fn with_code(code: String, now: Instant) -> Pairing {
        Pairing {
            code,
            expires: now + PAIR_TTL,
            wrong: 0,
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn expired(&self, now: Instant) -> bool {
        now >= self.expires
    }

    /// Whole seconds left, rounded up.
    pub fn secs_left(&self, now: Instant) -> u64 {
        let left = self.expires.saturating_duration_since(now);
        left.as_secs() + u64::from(left.subsec_nanos() > 0)
    }
}

/// Checks a pairing attempt against the open code. `slot` becomes None once the code is used
/// up, expired, or cancelled after too many wrong guesses.
pub fn check_code(slot: &mut Option<Pairing>, guess: &str, now: Instant) -> Check {
    let (expired, matched) = match slot.as_ref() {
        Some(p) => (p.expired(now), ct_eq(guess.as_bytes(), p.code.as_bytes())),
        None => return Check::Closed,
    };
    if expired {
        *slot = None;
        return Check::Closed;
    }
    if matched {
        *slot = None;
        return Check::Accepted;
    }
    let Some(p) = slot.as_mut() else {
        return Check::Closed;
    };
    p.wrong += 1;
    if p.wrong >= MAX_WRONG {
        *slot = None;
    }
    Check::Wrong
}

/// Six random digits, uniform: values past the last multiple of 1,000,000 are drawn again.
fn random_code() -> String {
    const LIMIT: u32 = (u32::MAX / 1_000_000) * 1_000_000;
    loop {
        let v = u32::from_le_bytes(random_bytes::<4>());
        if v < LIMIT {
            return format!("{:06}", v % 1_000_000);
        }
    }
}

/// Random bytes from the OS. Failure here means no secure key can be made, so it panics.
pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    getrandom::getrandom(&mut out).expect("OS random source failed");
    out
}

/// A new pairing key: 32 random bytes, base64.
pub fn new_key() -> String {
    base64::engine::general_purpose::STANDARD.encode(random_bytes::<32>())
}

fn body_hash(body: &[u8]) -> String {
    hex(&Sha256::digest(body))
}

/// The text that gets signed: METHOD, path with query, time, and the body's SHA-256 hex,
/// joined by newlines.
pub fn signing_input(method: &str, target: &str, time: &str, body: &[u8]) -> String {
    format!("{method}\n{target}\n{time}\n{}", body_hash(body))
}

/// Hex HMAC-SHA256 of a request: the value a phone sends in `X-Pear-Sig`. The phone does this
/// on its side; the desktop only needs it for tests.
#[cfg(test)]
pub fn sign(key: &[u8], method: &str, target: &str, time: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(signing_input(method, target, time, body).as_bytes());
    hex(&mac.finalize().into_bytes())
}

/// Checks a signed request. `Err` carries the 401 message. `now` is this PC's unix time.
pub fn verify(
    key_b64: &str,
    method: &str,
    target: &str,
    time: &str,
    sig_hex: &str,
    body: &[u8],
    now: u64,
) -> Result<(), &'static str> {
    let t: u64 = time.parse().map_err(|_| "Bad time")?;
    let too_old = now.saturating_sub(t) > max_age_secs(method, target);
    let too_new = t > now.saturating_add(MAX_SKEW_SECS);
    if too_old || too_new {
        return Err("Stale request");
    }
    let key = base64::engine::general_purpose::STANDARD
        .decode(key_b64)
        .map_err(|_| "Bad key")?;
    let sig = unhex(sig_hex).ok_or("Bad signature")?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).map_err(|_| "Bad key")?;
    mac.update(signing_input(method, target, time, body).as_bytes());
    // verify_slice compares in constant time.
    mac.verify_slice(&sig).map_err(|_| "Bad signature")
}

/// Lowercase hex.
pub fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Parses hex (either case). None when it isn't valid hex.
pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    if bytes.len() % 2 != 0 {
        return None;
    }
    bytes
        .chunks(2)
        .map(|pair| {
            let hi = (pair[0] as char).to_digit(16)?;
            let lo = (pair[1] as char).to_digit(16)?;
            Some((hi * 16 + lo) as u8)
        })
        .collect()
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
