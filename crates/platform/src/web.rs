//! Fetching documents, and new versions of the program.
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG};
use windows::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> Result<Handle> {
        if p.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Handle(p))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

const LIMIT: usize = 8 << 20;

pub fn get(url: &str) -> Result<String> {
    fetch(url, LIMIT, |_| {}).map(|b| String::from_utf8_lossy(&b).into_owned())
}
/// The server has answered that there is no such thing.
pub fn missing(e: &Error) -> bool {
    e.code() == status(404)
}
fn status(code: u32) -> HRESULT {
    HRESULT(0x8019_0000u32 as i32 | code as i32)
}

fn crack(url: &str) -> Result<(HSTRING, HSTRING, u16)> {
    let clean = url.split('#').next().unwrap_or(url);
    if clean.is_empty() || clean.contains('\0') {
        return Err(E_INVALIDARG.into());
    }
    let wide: Vec<u16> = clean.encode_utf16().chain([0]).collect();
    let mut u = URL_COMPONENTS { dwStructSize: size_of::<URL_COMPONENTS>() as u32, dwHostNameLength: u32::MAX, dwUrlPathLength: u32::MAX, dwExtraInfoLength: u32::MAX, ..Default::default() };
    unsafe {
        WinHttpCrackUrl(&wide[..wide.len() - 1], 0, &mut u)?;
        // Nothing the shell fetches has a reason to travel unencrypted.
        if u.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS || u.lpszHostName.0.is_null() || u.dwHostNameLength == 0 {
            return Err(E_INVALIDARG.into());
        }
        let host = HSTRING::from_wide(std::slice::from_raw_parts(u.lpszHostName.0, u.dwHostNameLength as usize));
        let path_part = (!u.lpszUrlPath.0.is_null() && u.dwUrlPathLength > 0).then(|| std::slice::from_raw_parts(u.lpszUrlPath.0, u.dwUrlPathLength as usize));
        let extra_part = (!u.lpszExtraInfo.0.is_null() && u.dwExtraInfoLength > 0).then(|| std::slice::from_raw_parts(u.lpszExtraInfo.0, u.dwExtraInfoLength as usize));
        let mut req_path: Vec<u16> = Vec::new();
        if let Some(p) = path_part {
            req_path.extend_from_slice(p);
        } else {
            req_path.push(b'/' as u16);
        }
        if let Some(e) = extra_part {
            req_path.extend_from_slice(e);
        }
        if let Some(hash) = req_path.iter().position(|&c| c == b'#' as u16) {
            req_path.truncate(hash);
            if req_path.is_empty() {
                req_path.push(b'/' as u16);
            }
        }
        Ok((host, HSTRING::from_wide(&req_path), u.nPort))
    }
}

fn append_within_limit(out: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<()> {
    if out.len().checked_add(chunk.len()).is_none_or(|total| total > limit) {
        return Err(Error::new(E_FAIL, "response exceeds limit"));
    }
    out.extend_from_slice(chunk);
    Ok(())
}

fn query_header_text(req: *mut c_void, flag: u32) -> Option<String> {
    unsafe {
        let mut bytes = 0u32;
        let _ = WinHttpQueryHeaders(req, flag, None, None, &mut bytes, std::ptr::null_mut());
        if !(2..=4096).contains(&bytes) {
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
        WinHttpQueryHeaders(req, flag, None, Some(buf.as_mut_ptr() as _), &mut bytes, std::ptr::null_mut()).ok()?;
        let len = (bytes as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..len]).trim_end_matches('\0').trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

fn fetch_inner(url: &str, limit: usize, extra_headers: &str, timeouts: (i32, i32, i32, i32), verify_content_length: bool, mut so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    let (host, path, port) = crack(url)?;
    unsafe {
        let agent = HSTRING::from(concat!("Sheen/", env!("CARGO_PKG_VERSION")));
        let s = Handle::new(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(s.0, timeouts.0, timeouts.1, timeouts.2, timeouts.3)?;
        // No compression: with it, reading fails on some machines; request identity explicitly so proxies do not compress.
        let c = Handle::new(WinHttpConnect(s.0, &host, port, 0))?;
        let r = Handle::new(WinHttpOpenRequest(c.0, w!("GET"), &path, None, None, std::ptr::null(), WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH))?;
        let hdr_wide: Vec<u16> = extra_headers.encode_utf16().collect();
        let hdr_slice = (!hdr_wide.is_empty()).then_some(hdr_wide.as_slice());
        WinHttpSendRequest(r.0, hdr_slice, None, 0, 0, 0)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
        if code != 200 {
            return Err(Error::new(status(code), format!("HTTP {code}")));
        }
        let expected_len = verify_content_length.then(|| query_header_text(r.0, WINHTTP_QUERY_CONTENT_LENGTH).and_then(|s| s.parse::<u64>().ok())).flatten();
        let mut out = if let Some(exp) = expected_len.filter(|&l| l <= limit as u64) { Vec::with_capacity(exp as usize) } else { Vec::new() };
        let mut b = [0u8; 32768];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
            if n == 0 {
                break;
            }
            append_within_limit(&mut out, &b[..n as usize], limit)?;
            so_far(out.len());
        }
        if let Some(exp) = expected_len {
            if out.len() as u64 != exp {
                return Err(Error::new(E_FAIL, format!("truncated download: got {} of {exp} bytes", out.len())));
            }
        }
        Ok(out)
    }
}

/// Not more than about `limit` bytes. `so_far` hears how many there are.
pub fn fetch(url: &str, limit: usize, so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    fetch_inner(url, limit, "Accept-Encoding: identity\r\nCache-Control: no-cache\r\n", (5000, 5000, 5000, 10000), false, so_far)
}

/// Fetch a large binary asset (such as an updater executable) with generous timeouts,
/// explicit `Accept-Encoding: identity` / `Cache-Control: no-cache`, optional `Accept` header,
/// and strict `Content-Length` truncation checking.
pub fn fetch_binary(url: &str, limit: usize, accept: Option<&str>, so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    let mut headers = String::from("Accept-Encoding: identity\r\nCache-Control: no-cache\r\nPragma: no-cache\r\n");
    if let Some(a) = accept.filter(|s| !s.is_empty()) {
        headers.push_str("Accept: ");
        headers.push_str(a);
        headers.push_str("\r\n");
    }
    fetch_inner(url, limit, &headers, (10_000, 15_000, 15_000, 30_000), true, so_far)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_cracking_handles_missing_path_and_strips_fragment() {
        let (host, path, port) = crack("https://example.com").unwrap();
        assert_eq!((host.to_string(), path.to_string(), port), ("example.com".into(), "/".into(), 443));

        let (host, path, port) = crack("https://example.com:8443/v1/items?a=1&b=2#section").unwrap();
        assert_eq!((host.to_string(), path.to_string(), port), ("example.com".into(), "/v1/items?a=1&b=2".into(), 8443));

        let (host, path, _) = crack("https://example.com#only-frag").unwrap();
        assert_eq!((host.to_string(), path.to_string()), ("example.com".into(), "/".into()));

        assert!(crack("http://example.com/insecure").is_err());
        assert!(crack("").is_err());
        assert!(crack("#only-frag").is_err());
    }

    #[test]
    fn limit_rejects_oversized_chunks_without_truncating() {
        let mut out = vec![1, 2, 3];
        assert!(append_within_limit(&mut out, &[4, 5], 5).is_ok());
        assert_eq!(out, [1, 2, 3, 4, 5]);
        assert!(append_within_limit(&mut out, &[6], 5).is_err());
        assert_eq!(out, [1, 2, 3, 4, 5]);
    }
}
