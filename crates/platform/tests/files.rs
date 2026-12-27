use sheen_platform::files::{elsewhere, search};

#[test]
fn empty_and_zero_limit_queries_return_empty_without_error() {
    assert_eq!(search("", 10).unwrap(), vec![]);
    assert_eq!(search("   \t  ", 10).unwrap(), vec![]);
    assert_eq!(search("\"*():", 10).unwrap(), vec![]);
    assert_eq!(search("readme", 0).unwrap(), vec![]);

    assert_eq!(elsewhere("", 10), vec![]);
    assert_eq!(elsewhere("readme", 0), vec![]);
}

#[test]
fn indexed_search_respects_filter_and_limit_when_available() {
    match search("exe", 5) {
        Ok(hits) => {
            assert!(hits.len() <= 5);
            for h in hits {
                assert!(!h.name.is_empty());
                assert!(!h.path.is_empty());
                let low = h.path.to_lowercase();
                assert!(!low.contains(r"\appdata\"));
                assert!(!low.contains(r"\start menu\"));
            }
        }
        Err(_) => {
            // Windows Search service may be disabled in headless/CI environments.
        }
    }
}
