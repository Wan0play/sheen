//! New versions: what GitHub says about the newest one, and what is remembered from one run to the next.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;

/// Where releases come from.
pub const REPO: &str = "Wan0play/sheen";
/// The file of a release that is the program.
const FILE: &str = "sheen.exe";
/// Nothing this program has a reason to be bigger than.
pub const LARGEST: u64 = 64 << 20;
/// Optional build-time Ed25519 release signing public key (64 hex chars / 32 bytes).
pub const RELEASE_PUBKEY_HEX: Option<&str> = option_env!("SHEEN_RELEASE_PUBKEY");

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);
impl Version {
    /// `0.2.0`, also with a `v` in front. A beta has more after that and is not for everybody, so it is none.
    pub fn parse(s: &str) -> Option<Version> {
        let mut n = s.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok().filter(|_| p.bytes().all(|b| b.is_ascii_digit())));
        let v = Version(n.next()??, n.next()??, n.next()??);
        n.next().is_none().then_some(v)
    }
    /// The one that is running.
    pub fn own() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_default()
    }
}
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    Head(String),
    Item(String),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub notes: Vec<Note>,
    /// Where the program can be fetched, and the same for somebody who has signed in.
    pub url: String,
    pub api: String,
    pub size: u64,
    /// SHA-256 in small hexadecimal letters.
    pub sum: String,
    pub page: String,
    /// Optional `.sig` asset download URL (`sheen.exe.sig`).
    pub sig_url: Option<String>,
}

/// The answer of `/repos/…/releases/latest`. A release that lacks anything needed to check the file is none.
pub fn read(json: &str) -> Option<Release> {
    let v: Value = serde_json::from_str(json).ok()?;
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if ["draft", "prerelease"].iter().any(|k| v.get(k).and_then(Value::as_bool).unwrap_or(false)) {
        return None;
    }
    let assets = v.get("assets")?.as_array()?;
    let file = assets.iter().find(|a| text(a, "name") == FILE)?;
    let sig_name = format!("{FILE}.sig");
    let download_prefix = format!("https://github.com/{REPO}/releases/download/");
    let sig_url = assets.iter().find(|a| text(a, "name") == sig_name).map(|a| text(a, "browser_download_url")).filter(|u| u.starts_with(&download_prefix));
    let digest = text(file, "digest").to_lowercase();
    let r = Release {
        version: Version::parse(&text(&v, "tag_name"))?,
        notes: notes(&text(&v, "body")),
        url: text(file, "browser_download_url"),
        api: text(file, "url"),
        size: file.get("size")?.as_u64()?,
        sum: digest.strip_prefix("sha256:")?.into(),
        page: text(&v, "html_url"),
        sig_url,
    };
    let ours = r.url.starts_with(&download_prefix)
        && r.api.starts_with(&format!("https://api.github.com/repos/{REPO}/releases/assets/"))
        && r.page.starts_with(&format!("https://github.com/{REPO}/releases/"));
    let whole = r.sum.len() == 64 && r.sum.bytes().all(|b| b.is_ascii_hexdigit()) && (1..=LARGEST).contains(&r.size);
    (ours && whole).then_some(r)
}

/// The Markdown of a release as plain lines.
fn notes(md: &str) -> Vec<Note> {
    let mut v: Vec<Note> = vec![];
    // Whether the next line still belongs to the last one.
    let mut on = false;
    for l in md.lines().map(str::trim) {
        if l.is_empty() || l.starts_with("<!--") {
            on = false;
        } else if l.starts_with('#') {
            v.push(Note::Head(plain(l.trim_start_matches('#'))));
            on = false;
        } else if let Some(t) = l.strip_prefix("- ").or(l.strip_prefix("* ")) {
            v.push(Note::Item(plain(t)));
            on = true;
        } else if let (true, Some(Note::Item(t) | Note::Text(t))) = (on, v.last_mut()) {
            *t = format!("{t} {}", plain(l));
        } else {
            v.push(Note::Text(plain(l)));
            on = true;
        }
    }
    v.retain(|n| !matches!(n, Note::Head(t) | Note::Item(t) | Note::Text(t) if t.is_empty()));
    v.truncate(60);
    v
}
/// Without the signs that make words bold, and with links reduced to their words.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('[') {
        out += &rest[..a];
        let after = &rest[a + 1..];
        let Some(close_br) = after.find(']') else {
            out.push('[');
            rest = after;
            continue;
        };
        let label = &after[..close_br];
        if label.contains('[') || !after[close_br + 1..].starts_with('(') {
            out.push('[');
            rest = after;
            continue;
        }
        let url_start = &after[close_br + 2..];
        let mut depth = 1usize;
        let url_end = url_start.char_indices().find_map(|(i, c)| match c {
            '(' => {
                depth += 1;
                None
            }
            ')' => {
                depth -= 1;
                (depth == 0).then_some(i)
            }
            _ => None,
        });
        let Some(c) = url_end else {
            out.push('[');
            rest = after;
            continue;
        };
        out += label;
        rest = &url_start[c + 1..];
    }
    out += rest;
    out.replace("**", "").replace('`', "").trim().chars().take(400).collect()
}

/// Kept in `update.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// The version that ran last.
    pub ran: String,
    /// The newest one the user was told about.
    pub told: String,
    /// One that did not start and was taken back.
    pub failed: String,
    /// The same, for longer: it is not installed by itself again.
    pub skip: String,
}
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Updated,
    Failed(String),
}
impl Memory {
    /// Called once at every start: is there something to say about the version now running?
    pub fn begin(&mut self, own: Version) -> Option<News> {
        let was = Version::parse(&std::mem::replace(&mut self.ran, own.to_string()));
        match std::mem::take(&mut self.failed) {
            f if !f.is_empty() => {
                self.skip.clone_from(&f);
                Some(News::Failed(f))
            }
            _ => was.filter(|w| *w < own).map(|_| News::Updated),
        }
    }
    /// Whether this version may be put in place without asking. Not if it has been tried and did not start.
    pub fn may_install(&self, v: Version) -> bool {
        Version::parse(&self.skip) != Some(v)
    }
    /// Whether this version is still news. It is only once.
    pub fn tell(&mut self, v: Version) -> bool {
        let new = Version::parse(&self.told).is_none_or(|t| t < v);
        if new {
            self.told = v.to_string();
        }
        new
    }
}

pub fn parse_ed25519_pubkey(hex_str: &str) -> Option<[u8; 32]> {
    let s = hex_str.trim();
    if s.len() != 64 {
        return None;
    }
    let hex_val = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut out = [0u8; 32];
    let bytes = s.as_bytes();
    for i in 0..32 {
        let hi = hex_val(bytes[i * 2])?;
        let lo = hex_val(bytes[i * 2 + 1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

/// Pure-Rust FIPS 180-4 SHA-256.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize()
}

/// Pure-Rust FIPS 180-4 SHA-256 encoded as 64 lowercase hexadecimal characters.
pub fn sha256_hex(data: &[u8]) -> String {
    let sum = sha256(data);
    let mut out = String::with_capacity(64);
    for b in sum {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    fn new() -> Self {
        Self { state: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19], buf: [0; 64], buf_len: 0, total_bytes: 0 }
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (dst, chunk) in w[..16].iter_mut().zip(block.as_chunks::<4>().0) {
            *dst = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (&k, &wi) in Self::K.iter().zip(&w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(k).wrapping_add(wi);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: &[u8; 64] = data[..64].try_into().unwrap();
            Self::compress(&mut self.state, block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_bytes.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

/// Pure-Rust FIPS 180-4 SHA-512.
pub fn sha512(data: &[u8]) -> [u8; 64] {
    let mut h = Sha512::new();
    h.update(data);
    h.finalize()
}

struct Sha512 {
    state: [u64; 8],
    buf: [u8; 128],
    buf_len: usize,
    total_bytes: u128,
}

impl Sha512 {
    const K: [u64; 80] = [
        0x428a2f98d728ae22,
        0x7137449123ef65cd,
        0xb5c0fbcfec4d3b2f,
        0xe9b5dba58189dbbc,
        0x3956c25bf348b538,
        0x59f111f1b605d019,
        0x923f82a4af194f9b,
        0xab1c5ed5da6d8118,
        0xd807aa98a3030242,
        0x12835b0145706fbe,
        0x243185be4ee4b28c,
        0x550c7dc3d5ffb4e2,
        0x72be5d74f27b896f,
        0x80deb1fe3b1696b1,
        0x9bdc06a725c71235,
        0xc19bf174cf692694,
        0xe49b69c19ef14ad2,
        0xefbe4786384f25e3,
        0x0fc19dc68b8cd5b5,
        0x240ca1cc77ac9c65,
        0x2de92c6f592b0275,
        0x4a7484aa6ea6e483,
        0x5cb0a9dcbd41fbd4,
        0x76f988da831153b5,
        0x983e5152ee66dfab,
        0xa831c66d2db43210,
        0xb00327c898fb213f,
        0xbf597fc7beef0ee4,
        0xc6e00bf33da88fc2,
        0xd5a79147930aa725,
        0x06ca6351e003826f,
        0x142929670a0e6e70,
        0x27b70a8546d22ffc,
        0x2e1b21385c26c926,
        0x4d2c6dfc5ac42aed,
        0x53380d139d95b3df,
        0x650a73548baf63de,
        0x766a0abb3c77b2a8,
        0x81c2c92e47edaee6,
        0x92722c851482353b,
        0xa2bfe8a14cf10364,
        0xa81a664bbc423001,
        0xc24b8b70d0f89791,
        0xc76c51a30654be30,
        0xd192e819d6ef5218,
        0xd69906245565a910,
        0xf40e35855771202a,
        0x106aa07032bbd1b8,
        0x19a4c116b8d2d0c8,
        0x1e376c085141ab53,
        0x2748774cdf8eeb99,
        0x34b0bcb5e19b48a8,
        0x391c0cb3c5c95a63,
        0x4ed8aa4ae3418acb,
        0x5b9cca4f7763e373,
        0x682e6ff3d6b2b8a3,
        0x748f82ee5defb2fc,
        0x78a5636f43172f60,
        0x84c87814a1f0ab72,
        0x8cc702081a6439ec,
        0x90befffa23631e28,
        0xa4506cebde82bde9,
        0xbef9a3f7b2c67915,
        0xc67178f2e372532b,
        0xca273eceea26619c,
        0xd186b8c721c0c207,
        0xeada7dd6cde0eb1e,
        0xf57d4f7fee6ed178,
        0x06f067aa72176fba,
        0x0a637dc5a2c898a6,
        0x113f9804bef90dae,
        0x1b710b35131c471b,
        0x28db77f523047d84,
        0x32caab7b40c72493,
        0x3c9ebe0a15c9bebc,
        0x431d67c49c100d4c,
        0x4cc5d4becb3e42b6,
        0x597f299cfc657e2a,
        0x5fcb6fab3ad6faec,
        0x6c44198c4a475817,
    ];

    fn new() -> Self {
        Self {
            state: [0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179],
            buf: [0; 128],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    fn compress(state: &mut [u64; 8], block: &[u8; 128]) {
        let mut w = [0u64; 80];
        for (dst, chunk) in w[..16].iter_mut().zip(block.as_chunks::<8>().0) {
            *dst = u64::from_be_bytes(*chunk);
        }
        for i in 16..80 {
            let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
            let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for (&k, &wi) in Self::K.iter().zip(&w) {
            let s1 = e.rotate_right(14) ^ e.rotate_right(18) ^ e.rotate_right(41);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(k).wrapping_add(wi);
            let s0 = a.rotate_right(28) ^ a.rotate_right(34) ^ a.rotate_right(39);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bytes = self.total_bytes.wrapping_add(data.len() as u128);
        if self.buf_len > 0 {
            let take = (128 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 128 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 128 {
            let block: &[u8; 128] = data[..128].try_into().unwrap();
            Self::compress(&mut self.state, block);
            data = &data[128..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 64] {
        let bit_len = self.total_bytes.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 112 {
            self.buf[self.buf_len..128].fill(0);
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..112].fill(0);
        self.buf[112..128].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut out = [0u8; 64];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 8..i * 8 + 8].copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

// --- Pure-Rust RFC 8032 Ed25519 ---
mod ed25519 {
    use super::Sha512;

    type Fe = [u64; 5];

    const MASK51: u64 = (1u64 << 51) - 1;
    const MASK51_128: u128 = (1u128 << 51) - 1;
    const P0: u64 = 0x7ffffffffffed;
    const P1: u64 = 0x7ffffffffffff;

    const FE_ZERO: Fe = [0, 0, 0, 0, 0];
    const FE_ONE: Fe = [1, 0, 0, 0, 0];

    const D: Fe = [0x00034dca135978a3, 0x0001a8283b156ebd, 0x0005e7a26001c029, 0x000739c663a03cbb, 0x00052036cee2b6ff];
    const D2: Fe = [0x00069b9426b2f159, 0x00035050762add7a, 0x0003cf44c0038052, 0x0006738cc7407977, 0x0002406d9dc56dff];
    const SQRT_M1: Fe = [0x00061b274a0ea0b0, 0x0000d5a5fc8f189d, 0x0007ef5e9cbd0c60, 0x00078595a6804c9e, 0x0002b8324804fc1d];
    const BX: Fe = [0x00062d608f25d51a, 0x000412a4b4f6592a, 0x00075b7171a4b31d, 0x0001ff60527118fe, 0x000216936d3cd6e5];
    const BY: Fe = [0x0006666666666658, 0x0004cccccccccccc, 0x0001999999999999, 0x0003333333333333, 0x0006666666666666];

    // Group order L in little-endian bytes and 4x u64 little-endian limbs.
    const L_BYTES: [u8; 32] = [
        0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10,
    ];
    const L_U64: [u64; 4] = [0x5812631a5cf5d3ed, 0x14def9dea2f79cd6, 0x0000000000000000, 0x1000000000000000];

    #[inline]
    fn fe_carry(mut h: Fe) -> Fe {
        let c0 = h[0] >> 51;
        h[0] &= MASK51;
        h[1] += c0;
        let c1 = h[1] >> 51;
        h[1] &= MASK51;
        h[2] += c1;
        let c2 = h[2] >> 51;
        h[2] &= MASK51;
        h[3] += c2;
        let c3 = h[3] >> 51;
        h[3] &= MASK51;
        h[4] += c3;
        let c4 = h[4] >> 51;
        h[4] &= MASK51;
        h[0] += c4 * 19;
        let c0 = h[0] >> 51;
        h[0] &= MASK51;
        h[1] += c0;
        h
    }

    #[inline]
    fn fe_add(a: Fe, b: Fe) -> Fe {
        fe_carry([a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3], a[4] + b[4]])
    }

    #[inline]
    fn fe_sub(a: Fe, b: Fe) -> Fe {
        let b = fe_carry(b);
        fe_carry([a[0] + (P0 * 4) - b[0], a[1] + (P1 * 4) - b[1], a[2] + (P1 * 4) - b[2], a[3] + (P1 * 4) - b[3], a[4] + (P1 * 4) - b[4]])
    }

    #[inline]
    fn fe_neg(a: Fe) -> Fe {
        fe_sub(FE_ZERO, a)
    }

    fn fe_mul(a: Fe, b: Fe) -> Fe {
        let (a0, a1, a2, a3, a4) = (a[0] as u128, a[1] as u128, a[2] as u128, a[3] as u128, a[4] as u128);
        let (b0, b1, b2, b3, b4) = (b[0] as u128, b[1] as u128, b[2] as u128, b[3] as u128, b[4] as u128);
        let (b1_19, b2_19, b3_19, b4_19) = (b1 * 19, b2 * 19, b3 * 19, b4 * 19);

        let mut t0 = a0 * b0 + a1 * b4_19 + a2 * b3_19 + a3 * b2_19 + a4 * b1_19;
        let mut t1 = a0 * b1 + a1 * b0 + a2 * b4_19 + a3 * b3_19 + a4 * b2_19;
        let mut t2 = a0 * b2 + a1 * b1 + a2 * b0 + a3 * b4_19 + a4 * b3_19;
        let mut t3 = a0 * b3 + a1 * b2 + a2 * b1 + a3 * b0 + a4 * b4_19;
        let mut t4 = a0 * b4 + a1 * b3 + a2 * b2 + a3 * b1 + a4 * b0;

        let c = t0 >> 51;
        t0 &= MASK51_128;
        t1 += c;
        let c = t1 >> 51;
        t1 &= MASK51_128;
        t2 += c;
        let c = t2 >> 51;
        t2 &= MASK51_128;
        t3 += c;
        let c = t3 >> 51;
        t3 &= MASK51_128;
        t4 += c;
        let c = t4 >> 51;
        t4 &= MASK51_128;
        t0 += c * 19;
        let c = t0 >> 51;
        t0 &= MASK51_128;
        t1 += c;

        [t0 as u64, t1 as u64, t2 as u64, t3 as u64, t4 as u64]
    }

    #[inline]
    fn fe_sq(a: Fe) -> Fe {
        fe_mul(a, a)
    }

    fn fe_pow_sq(mut a: Fe, n: usize) -> Fe {
        for _ in 0..n {
            a = fe_sq(a);
        }
        a
    }

    fn fe_pow_common(z: Fe) -> (Fe, Fe) {
        let t0 = fe_sq(z);
        let t1 = fe_mul(fe_pow_sq(t0, 2), z);
        let t_11 = fe_mul(t0, t1);
        let t_5 = fe_mul(fe_sq(t_11), t1);
        let t_10 = fe_mul(fe_pow_sq(t_5, 5), t_5);
        let t_20 = fe_mul(fe_pow_sq(t_10, 10), t_10);
        let t_40 = fe_mul(fe_pow_sq(t_20, 20), t_20);
        let t_50 = fe_mul(fe_pow_sq(t_40, 10), t_10);
        let t_100 = fe_mul(fe_pow_sq(t_50, 50), t_50);
        let t_200 = fe_mul(fe_pow_sq(t_100, 100), t_100);
        let t_250 = fe_mul(fe_pow_sq(t_200, 50), t_50);
        (t_250, t_11)
    }

    fn fe_inv(z: Fe) -> Fe {
        let (t_250, t_11) = fe_pow_common(z);
        fe_mul(fe_pow_sq(t_250, 5), t_11)
    }

    fn fe_pow22523(z: Fe) -> Fe {
        let (t_250, _) = fe_pow_common(z);
        fe_mul(fe_pow_sq(t_250, 2), z)
    }

    fn fe_to_bytes(h: Fe) -> [u8; 32] {
        let mut h = fe_carry(fe_carry(h));
        let mut q = (h[0] + 19) >> 51;
        q = (h[1] + q) >> 51;
        q = (h[2] + q) >> 51;
        q = (h[3] + q) >> 51;
        q = (h[4] + q) >> 51;

        h[0] += 19 * q;
        let c = h[0] >> 51;
        h[0] &= MASK51;
        h[1] += c;
        let c = h[1] >> 51;
        h[1] &= MASK51;
        h[2] += c;
        let c = h[2] >> 51;
        h[2] &= MASK51;
        h[3] += c;
        let c = h[3] >> 51;
        h[3] &= MASK51;
        h[4] += c;
        h[4] &= MASK51;

        let [h0, h1, h2, h3, h4] = h;
        [
            h0 as u8,
            (h0 >> 8) as u8,
            (h0 >> 16) as u8,
            (h0 >> 24) as u8,
            (h0 >> 32) as u8,
            (h0 >> 40) as u8,
            ((h0 >> 48) | (h1 << 3)) as u8,
            (h1 >> 5) as u8,
            (h1 >> 13) as u8,
            (h1 >> 21) as u8,
            (h1 >> 29) as u8,
            (h1 >> 37) as u8,
            ((h1 >> 45) | (h2 << 6)) as u8,
            (h2 >> 2) as u8,
            (h2 >> 10) as u8,
            (h2 >> 18) as u8,
            (h2 >> 26) as u8,
            (h2 >> 34) as u8,
            (h2 >> 42) as u8,
            ((h2 >> 50) | (h3 << 1)) as u8,
            (h3 >> 7) as u8,
            (h3 >> 15) as u8,
            (h3 >> 23) as u8,
            (h3 >> 31) as u8,
            (h3 >> 39) as u8,
            ((h3 >> 47) | (h4 << 4)) as u8,
            (h4 >> 4) as u8,
            (h4 >> 12) as u8,
            (h4 >> 20) as u8,
            (h4 >> 28) as u8,
            (h4 >> 36) as u8,
            (h4 >> 44) as u8,
        ]
    }

    fn fe_from_bytes_strict(b: &[u8; 32]) -> Option<Fe> {
        let h0 = u64::from_le_bytes(b[0..8].try_into().unwrap()) & MASK51;
        let h1 = (u64::from_le_bytes(b[6..14].try_into().unwrap()) >> 3) & MASK51;
        let h2 = (u64::from_le_bytes(b[12..20].try_into().unwrap()) >> 6) & MASK51;
        let h3 = (u64::from_le_bytes(b[19..27].try_into().unwrap()) >> 1) & MASK51;
        let h4 = (u64::from_le_bytes(b[24..32].try_into().unwrap()) >> 12) & MASK51;
        if h4 == P1 && h3 == P1 && h2 == P1 && h1 == P1 && h0 >= P0 {
            return None;
        }
        Some([h0, h1, h2, h3, h4])
    }

    #[inline]
    fn fe_is_zero(a: Fe) -> bool {
        fe_to_bytes(a) == [0u8; 32]
    }

    #[derive(Clone, Copy)]
    struct ExtPoint {
        x: Fe,
        y: Fe,
        z: Fe,
        t: Fe,
    }

    impl ExtPoint {
        fn identity() -> Self {
            Self { x: FE_ZERO, y: FE_ONE, z: FE_ONE, t: FE_ZERO }
        }
        fn basepoint() -> Self {
            Self { x: BX, y: BY, z: FE_ONE, t: fe_mul(BX, BY) }
        }
    }

    fn point_add(p: &ExtPoint, q: &ExtPoint) -> ExtPoint {
        let a = fe_mul(fe_sub(p.y, p.x), fe_sub(q.y, q.x));
        let b = fe_mul(fe_add(p.y, p.x), fe_add(q.y, q.x));
        let c = fe_mul(fe_mul(p.t, D2), q.t);
        let d = fe_mul(fe_add(p.z, p.z), q.z);
        let e = fe_sub(b, a);
        let f = fe_sub(d, c);
        let g = fe_add(d, c);
        let h = fe_add(b, a);
        ExtPoint { x: fe_mul(e, f), y: fe_mul(g, h), z: fe_mul(f, g), t: fe_mul(e, h) }
    }

    fn point_double(p: &ExtPoint) -> ExtPoint {
        let a = fe_sq(p.x);
        let b = fe_sq(p.y);
        let c = fe_add(fe_sq(p.z), fe_sq(p.z));
        let h = fe_add(a, b);
        let e = fe_sub(h, fe_sq(fe_add(p.x, p.y)));
        let g = fe_sub(a, b);
        let f = fe_add(c, g);
        ExtPoint { x: fe_mul(e, f), y: fe_mul(g, h), z: fe_mul(f, g), t: fe_mul(e, h) }
    }

    fn scalar_mul(point: &ExtPoint, scalar: &[u8; 32]) -> ExtPoint {
        let mut r0 = ExtPoint::identity();
        let mut r1 = *point;
        for bit_idx in (0..256).rev() {
            let bit = (scalar[bit_idx >> 3] >> (bit_idx & 7)) & 1;
            if bit == 0 {
                r1 = point_add(&r0, &r1);
                r0 = point_double(&r0);
            } else {
                r0 = point_add(&r0, &r1);
                r1 = point_double(&r1);
            }
        }
        r0
    }

    fn encode_point(p: &ExtPoint) -> [u8; 32] {
        let z_inv = fe_inv(p.z);
        let x = fe_mul(p.x, z_inv);
        let y = fe_mul(p.y, z_inv);
        let mut out = fe_to_bytes(y);
        out[31] |= (fe_to_bytes(x)[0] & 1) << 7;
        out
    }

    fn decode_point(bytes: &[u8; 32]) -> Option<ExtPoint> {
        let y = fe_from_bytes_strict(bytes)?;
        let x_sign = bytes[31] >> 7;
        let y2 = fe_sq(y);
        let u = fe_sub(y2, FE_ONE);
        let v = fe_add(fe_mul(D, y2), FE_ONE);
        let v3 = fe_mul(fe_sq(v), v);
        let v7 = fe_mul(fe_sq(v3), v);
        let mut x = fe_mul(fe_mul(u, v3), fe_pow22523(fe_mul(u, v7)));

        let vx2 = fe_mul(v, fe_sq(x));
        let check_u = fe_sub(vx2, u);
        if !fe_is_zero(check_u) {
            let check_neg_u = fe_add(vx2, u);
            if !fe_is_zero(check_neg_u) {
                return None;
            }
            x = fe_mul(x, SQRT_M1);
        }

        let x_bytes = fe_to_bytes(x);
        if x_bytes == [0u8; 32] && x_sign == 1 {
            return None;
        }
        if (x_bytes[0] & 1) != x_sign {
            x = fe_neg(x);
        }
        Some(ExtPoint { x, y, z: FE_ONE, t: fe_mul(x, y) })
    }

    fn is_canonical_scalar(s: &[u8; 32]) -> bool {
        for i in (0..32).rev() {
            if s[i] < L_BYTES[i] {
                return true;
            }
            if s[i] > L_BYTES[i] {
                return false;
            }
        }
        false // equal to L is non-canonical
    }

    fn ge_l(a: &[u64; 4]) -> bool {
        for i in (0..4).rev() {
            if a[i] > L_U64[i] {
                return true;
            }
            if a[i] < L_U64[i] {
                return false;
            }
        }
        true
    }

    fn sub_l(a: &mut [u64; 4]) {
        let mut borrow = 0u128;
        for i in 0..4 {
            let ai = a[i] as u128;
            let li = L_U64[i] as u128 + borrow;
            if ai >= li {
                a[i] = (ai - li) as u64;
                borrow = 0;
            } else {
                a[i] = ((1u128 << 64) + ai - li) as u64;
                borrow = 1;
            }
        }
    }

    fn reduce_u512_mod_l(limbs: &[u64; 8]) -> [u8; 32] {
        let mut rem = [0u64; 4];
        for bit in (0..512).rev() {
            let b = (limbs[bit >> 6] >> (bit & 63)) & 1;
            let mut carry = b;
            for r in &mut rem {
                let next_carry = *r >> 63;
                *r = (*r << 1) | carry;
                carry = next_carry;
            }
            if ge_l(&rem) {
                sub_l(&mut rem);
            }
        }
        let mut out = [0u8; 32];
        for (i, w) in rem.iter().enumerate() {
            out[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        out
    }

    fn sc_reduce(h: &[u8; 64]) -> [u8; 32] {
        let mut limbs = [0u64; 8];
        for i in 0..8 {
            limbs[i] = u64::from_le_bytes(h[i * 8..i * 8 + 8].try_into().unwrap());
        }
        reduce_u512_mod_l(&limbs)
    }

    fn sc_muladd(a: &[u8; 32], b: &[u8; 32], c: &[u8; 32]) -> [u8; 32] {
        let mut al = [0u64; 4];
        let mut bl = [0u64; 4];
        let mut cl = [0u64; 4];
        for i in 0..4 {
            al[i] = u64::from_le_bytes(a[i * 8..i * 8 + 8].try_into().unwrap());
            bl[i] = u64::from_le_bytes(b[i * 8..i * 8 + 8].try_into().unwrap());
            cl[i] = u64::from_le_bytes(c[i * 8..i * 8 + 8].try_into().unwrap());
        }
        let mut prod = [0u64; 8];
        for i in 0..4 {
            let mut carry = 0u128;
            for j in 0..4 {
                let cur = prod[i + j] as u128 + (al[i] as u128) * (bl[j] as u128) + carry;
                prod[i + j] = cur as u64;
                carry = cur >> 64;
            }
            prod[i + 4] = carry as u64;
        }
        let mut carry = 0u128;
        for i in 0..4 {
            let cur = prod[i] as u128 + cl[i] as u128 + carry;
            prod[i] = cur as u64;
            carry = cur >> 64;
        }
        for p in &mut prod[4..8] {
            let cur = *p as u128 + carry;
            *p = cur as u64;
            carry = cur >> 64;
        }
        reduce_u512_mod_l(&prod)
    }

    pub fn verify(pubkey: &[u8; 32], message: &[u8], sig: &[u8; 64]) -> bool {
        let Some(a) = decode_point(pubkey) else {
            return false;
        };
        let r_bytes: [u8; 32] = sig[0..32].try_into().unwrap();
        let s_bytes: [u8; 32] = sig[32..64].try_into().unwrap();
        if !is_canonical_scalar(&s_bytes) {
            return false;
        }
        let Some(r) = decode_point(&r_bytes) else {
            return false;
        };

        let mut h = Sha512::new();
        h.update(&r_bytes);
        h.update(pubkey);
        h.update(message);
        let k = sc_reduce(&h.finalize());

        let lhs = scalar_mul(&ExtPoint::basepoint(), &s_bytes);
        let rhs = point_add(&r, &scalar_mul(&a, &k));

        // Check projective equality: lhs.X * rhs.Z == rhs.X * lhs.Z and lhs.Y * rhs.Z == rhs.Y * lhs.Z
        fe_is_zero(fe_sub(fe_mul(lhs.x, rhs.z), fe_mul(rhs.x, lhs.z))) && fe_is_zero(fe_sub(fe_mul(lhs.y, rhs.z), fe_mul(rhs.y, lhs.z)))
    }

    pub fn sign(seed: &[u8; 32], message: &[u8]) -> ([u8; 32], [u8; 64]) {
        let h = super::sha512(seed);
        let mut a_scalar: [u8; 32] = h[0..32].try_into().unwrap();
        a_scalar[0] &= 248;
        a_scalar[31] &= 127;
        a_scalar[31] |= 64;

        let base = ExtPoint::basepoint();
        let pubkey = encode_point(&scalar_mul(&base, &a_scalar));

        let mut r_hash = Sha512::new();
        r_hash.update(&h[32..64]);
        r_hash.update(message);
        let r = sc_reduce(&r_hash.finalize());

        let r_bytes = encode_point(&scalar_mul(&base, &r));

        let mut k_hash = Sha512::new();
        k_hash.update(&r_bytes);
        k_hash.update(&pubkey);
        k_hash.update(message);
        let k = sc_reduce(&k_hash.finalize());

        let s = sc_muladd(&k, &a_scalar, &r);
        let mut sig = [0u8; 64];
        sig[0..32].copy_from_slice(&r_bytes);
        sig[32..64].copy_from_slice(&s);
        (pubkey, sig)
    }

    #[cfg(test)]
    pub(super) fn check_constants() -> bool {
        let lhs_d = fe_mul(D, [121666, 0, 0, 0, 0]);
        let rhs_d = fe_neg([121665, 0, 0, 0, 0]);
        let d_ok = fe_is_zero(fe_sub(lhs_d, rhs_d));
        let d2_ok = fe_is_zero(fe_sub(fe_add(D, D), D2));
        let sqrt_ok = fe_is_zero(fe_add(fe_sq(SQRT_M1), FE_ONE));
        let by_ok = fe_is_zero(fe_sub(fe_mul(BY, [5, 0, 0, 0, 0]), [4, 0, 0, 0, 0]));
        let bx2 = fe_sq(BX);
        let by2 = fe_sq(BY);
        let curve_lhs = fe_sub(by2, bx2);
        let curve_rhs = fe_add(FE_ONE, fe_mul(D, fe_mul(bx2, by2)));
        let curve_ok = fe_is_zero(fe_sub(curve_lhs, curve_rhs));
        d_ok && d2_ok && sqrt_ok && by_ok && curve_ok
    }
}

/// Strictly verifies an RFC 8032 §5.1.7 Ed25519 signature (canonical `S < L` and point decoding).
pub fn verify_ed25519(pubkey: &[u8; 32], message: &[u8], sig: &[u8; 64]) -> bool {
    ed25519::verify(pubkey, message, sig)
}

/// Signs `message` with a 32-byte Ed25519 seed, returning `(pubkey, signature)`.
pub fn sign_ed25519(seed: &[u8; 32], message: &[u8]) -> ([u8; 32], [u8; 64]) {
    ed25519::sign(seed, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(change: impl Fn(&mut Value)) -> Option<Release> {
        let mut v = serde_json::json!({
            "tag_name": "v0.3.0", "draft": false, "prerelease": false, "html_url": "https://github.com/Wan0play/sheen/releases/tag/v0.3.0",
            "body": "## New\r\n\r\n- **Updates** from the [program](https://x.y/z) itself,\r\n  with `notes`\r\n* Second\r\n\r\nThanks!\r\n",
            "assets": [{
                "name": "sheen.exe", "size": 3000000, "digest": "sha256:BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD",
                "url": "https://api.github.com/repos/Wan0play/sheen/releases/assets/1",
                "browser_download_url": "https://github.com/Wan0play/sheen/releases/download/v0.3.0/sheen.exe",
            }],
        });
        change(&mut v);
        read(&v.to_string())
    }

    #[test]
    fn versions() {
        let v = |s| Version::parse(s);
        assert_eq!(v("v0.2.10"), Some(Version(0, 2, 10)));
        assert!(v("0.2.10") > v("0.2.9") && v("1.0.0") > v("0.99.99"));
        for bad in ["", "v", "1.2", "1.2.3.4", "0.3.0-beta", "1.+2.3", "1.2.99999999999"] {
            assert_eq!(v(bad), None, "{bad}");
        }
        assert_eq!(Version::own().to_string(), env!("CARGO_PKG_VERSION"));
    }
    #[test]
    fn a_release() {
        let r = answer(|_| {}).unwrap();
        assert_eq!((r.version, r.size), (Version(0, 3, 0), 3_000_000));
        assert!(r.sum.starts_with("ba7816bf"));
        assert_eq!(r.notes, [Note::Head("New".into()), Note::Item("Updates from the program itself, with notes".into()), Note::Item("Second".into()), Note::Text("Thanks!".into())]);
    }
    /// Whatever cannot be checked, or comes from somewhere else, is not offered.
    #[test]
    fn not_a_release() {
        assert_eq!(answer(|v| v["prerelease"] = true.into()), None);
        assert_eq!(answer(|v| v["assets"][0]["name"] = "sheen-arm64.exe".into()), None);
        assert_eq!(answer(|v| v["assets"][0]["digest"] = Value::Null), None);
        assert_eq!(answer(|v| v["assets"][0]["digest"] = "sha256:12".into()), None);
        assert_eq!(answer(|v| v["assets"][0]["size"] = (1u64 << 40).into()), None);
        assert_eq!(answer(|v| v["assets"][0]["browser_download_url"] = "https://github.com/Wan0play/sheen-shell/releases/download/v0.3.0/sheen.exe".into()), None);
        assert_eq!(answer(|v| v["assets"][0]["browser_download_url"] = "http://github.com/Wan0play/sheen/releases/download/v0.3.0/sheen.exe".into()), None);
        assert_eq!(read(r#"{"message": "Not Found"}"#), None);
    }
    #[test]
    fn told_once() {
        let mut m = Memory::default();
        assert!(m.tell(Version(0, 3, 0)) && !m.tell(Version(0, 3, 0)) && !m.tell(Version(0, 2, 9)) && m.tell(Version(0, 3, 1)));
    }
    #[test]
    fn after_an_update() {
        let mut m = Memory::default();
        // The very first start is no update.
        assert_eq!(m.begin(Version(0, 2, 0)), None);
        assert_eq!(m.begin(Version(0, 3, 0)), Some(News::Updated));
        assert_eq!(m.begin(Version(0, 3, 0)), None);
        // Back to an old one by hand.
        assert_eq!(m.begin(Version(0, 2, 0)), None);
        m.failed = "0.3.1".into();
        assert_eq!(m.begin(Version(0, 2, 0)), Some(News::Failed("0.3.1".into())));
        assert_eq!(m.begin(Version(0, 2, 0)), None);
    }

    #[test]
    fn a_version_that_did_not_start_is_not_installed_again() {
        let mut m = Memory { ran: "1.0.0".into(), failed: "1.1.0".into(), ..Default::default() };
        assert_eq!(m.begin(Version(1, 0, 0)), Some(News::Failed("1.1.0".into())));
        assert_eq!(m.begin(Version(1, 0, 0)), None);
        assert!(!m.may_install(Version(1, 1, 0)));
        assert!(m.may_install(Version(1, 1, 1)));
        assert!(Memory::default().may_install(Version(1, 0, 1)));
    }
    #[test]
    fn plain_preserves_brackets_and_balanced_urls() {
        assert_eq!(plain("[tip] see [docs](https://x)"), "[tip] see docs");
        assert_eq!(plain("[wiki](https://en.wikipedia.org/wiki/Foo_(bar))"), "wiki");
    }

    #[test]
    fn parses_sig_url_and_ed25519_pubkey_hex() {
        let r = answer(|v| {
            v["assets"].as_array_mut().unwrap().push(serde_json::json!({
                "name": "sheen.exe.sig",
                "size": 64,
                "browser_download_url": "https://github.com/Wan0play/sheen/releases/download/v0.3.0/sheen.exe.sig"
            }));
        })
        .unwrap();
        assert_eq!(r.sig_url.as_deref(), Some("https://github.com/Wan0play/sheen/releases/download/v0.3.0/sheen.exe.sig"));

        let untrusted = answer(|v| {
            v["assets"].as_array_mut().unwrap().push(serde_json::json!({
                "name": "sheen.exe.sig",
                "size": 64,
                "browser_download_url": "https://evil.example/sheen.exe.sig"
            }));
        })
        .unwrap();
        assert_eq!(untrusted.sig_url, None);

        let pk = parse_ed25519_pubkey("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a").unwrap();
        assert_eq!(pk[0], 0xd7);
        assert_eq!(pk[31], 0x1a);
        assert_eq!(parse_ed25519_pubkey("short"), None);
        assert_eq!(parse_ed25519_pubkey(&"zz".repeat(32)), None);
    }

    fn decode_hex<const N: usize>(s: &str) -> [u8; N] {
        assert_eq!(s.len(), N * 2);
        let mut out = [0u8; N];
        let b = s.as_bytes();
        for i in 0..N {
            out[i] = u8::from_str_radix(std::str::from_utf8(&b[i * 2..i * 2 + 2]).unwrap(), 16).unwrap();
        }
        out
    }

    #[test]
    fn sha256_nist_vectors() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        let million_a = vec![b'a'; 1_000_000];
        assert_eq!(sha256_hex(&million_a), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn sha512_nist_vectors() {
        let abc = sha512(b"abc");
        let expected_abc: [u8; 64] = decode_hex(
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
        );
        assert_eq!(abc, expected_abc);

        let empty = sha512(b"");
        let expected_empty: [u8; 64] = decode_hex(
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce\
             47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
        );
        assert_eq!(empty, expected_empty);
    }

    #[test]
    fn rfc8032_ed25519_vectors_and_negative_checks() {
        assert!(ed25519::check_constants());

        let vectors: [(&str, &str, &[u8], &str); 3] = [
            // RFC 8032 §7.1 Vector 1 (empty message)
            (
                "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
                "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
                b"",
                "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
                 5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
            ),
            // RFC 8032 §7.1 Vector 2 (1-byte message 0x72)
            (
                "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
                "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
                b"\x72",
                "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da\
                 085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
            ),
            // RFC 8032 §7.1 Vector 3 (2-byte message 0xaf82)
            (
                "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
                "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
                b"\xaf\x82",
                "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac\
                 18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
            ),
        ];

        for (seed_hex, pk_hex, msg, sig_hex) in vectors {
            let seed: [u8; 32] = decode_hex(seed_hex);
            let expected_pk: [u8; 32] = decode_hex(pk_hex);
            let expected_sig: [u8; 64] = decode_hex(sig_hex);

            let (pk, sig) = sign_ed25519(&seed, msg);
            assert_eq!(pk, expected_pk);
            assert_eq!(sig, expected_sig);
            assert!(verify_ed25519(&pk, msg, &sig));

            // Negative: tampered message
            let mut bad_msg = msg.to_vec();
            bad_msg.push(0x01);
            assert!(!verify_ed25519(&pk, &bad_msg, &sig));

            // Negative: tampered R / S
            let mut bad_r = sig;
            bad_r[0] ^= 1;
            assert!(!verify_ed25519(&pk, msg, &bad_r));
            let mut bad_s = sig;
            bad_s[32] ^= 1;
            assert!(!verify_ed25519(&pk, msg, &bad_s));
        }

        // Negative: malleable S = S + L (>= L) must be rejected per RFC 8032 §5.1.7.
        let pk: [u8; 32] = decode_hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a");
        let sig: [u8; 64] = decode_hex(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155\
             5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        );
        let l_bytes: [u8; 32] = [
            0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x10,
        ];
        let mut malleable = sig;
        let mut carry = 0u16;
        for i in 0..32 {
            let sum = malleable[32 + i] as u16 + l_bytes[i] as u16 + carry;
            malleable[32 + i] = sum as u8;
            carry = sum >> 8;
        }
        assert!(!verify_ed25519(&pk, b"", &malleable));

        // Negative: S == L must be rejected.
        let mut s_eq_l = sig;
        s_eq_l[32..64].copy_from_slice(&l_bytes);
        assert!(!verify_ed25519(&pk, b"", &s_eq_l));

        // Negative: non-canonical pubkey y >= p (2^255 - 19).
        let mut non_canon_pk = [0xffu8; 32];
        non_canon_pk[31] = 0x7f;
        non_canon_pk[0] = 0xed;
        assert!(!verify_ed25519(&non_canon_pk, b"", &sig));
    }
}
