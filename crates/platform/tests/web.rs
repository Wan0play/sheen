use sheen_platform::web::{fetch, get, missing};
use windows::core::{Error, HRESULT};

#[test]
fn rejects_insecure_and_invalid_urls_without_network() {
    for bad in ["", "not a url", "http://example.com/file", "ftp://example.com/file"] {
        assert!(get(bad).is_err(), "expected failure for {bad:?}");
        assert!(fetch(bad, 1024, |_| {}).is_err(), "expected failure for {bad:?}");
    }
}

#[test]
fn missing_matches_only_http_404_hresult() {
    let e404 = Error::new(HRESULT(0x8019_0000u32 as i32 | 404), "HTTP 404");
    let e500 = Error::new(HRESULT(0x8019_0000u32 as i32 | 500), "HTTP 500");
    assert!(missing(&e404));
    assert!(!missing(&e500));
}
