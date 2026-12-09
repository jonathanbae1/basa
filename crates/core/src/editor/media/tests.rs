use std::path::PathBuf;

use serde_json::{Value, json};

use super::*;

macro_rules! fixture {
    ($file:literal) => {
        serde_json::from_str::<Value>(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../spec/cases/editor/",
            $file,
            ".json"
        )))
        .unwrap()
    };
}

#[test]
fn audio_path_and_file_url_match_the_media_goldens() {
    let expected = fixture!("media-resolve");
    for (page, sources) in expected["audioUrl"].as_object().unwrap() {
        let page_path = expected["pages"][page].as_str();
        for (src, wanted) in sources.as_object().unwrap() {
            let got = resolve_media_path(src, page_path, PathMode::Any).map(|p| vault_file_url(&p));
            assert_eq!(json!(got), *wanted, "{page}/{src:?}");
        }
    }
    for (src, base, mode, path) in [
        ("./", None, PathMode::DotPrefixed, Some("")),
        (
            "\u{FEFF}..\\😀%20.png\u{3000}",
            Some("Café/한글/계획.md"),
            PathMode::DotPrefixed,
            Some("Café/😀%20.png"),
        ),
        ("./../../", Some("a/b.md"), PathMode::Any, None),
        ("a.png", Some("a/b.md"), PathMode::DotPrefixed, None),
        (
            "./a.png?x=1#y",
            Some("a/b.md"),
            PathMode::DotPrefixed,
            Some("a/a.png?x=1#y"),
        ),
    ] {
        assert_eq!(resolve_media_path(src, base, mode).as_deref(), path);
    }
    assert_eq!(
        vault_file_url("a//b /한글/%20/'!()*~"),
        "basa://files/a//b%20/%ED%95%9C%EA%B8%80/%2520/'!()*~"
    );
}

#[test]
fn kind_uses_the_last_dot_of_the_untrimmed_name() {
    let expected = fixture!("media-kinds");
    assert_eq!(expected["mediaKind"].as_object().unwrap().len(), 53);
    for (name, kind) in expected["mediaKind"].as_object().unwrap() {
        assert_eq!(json!(media_kind(name)), *kind, "{name:?}");
    }
}

#[test]
fn youtube_model() {
    let expected = fixture!("youtube");
    let mut count = 0;
    let mut check = |src: &str, wanted: Option<&str>| {
        assert_eq!(youtube_id(src).as_deref(), wanted, "{src:?}");
        count += 1;
    };
    for part in ["hand", "edge"] {
        for (src, wanted) in expected[part].as_object().unwrap() {
            check(src, wanted.as_str());
        }
    }
    if let Some(dir) = std::env::var_os("A6_OBSERVED") {
        let fuzz: Value = serde_json::from_str(
            &std::fs::read_to_string(PathBuf::from(dir).join("youtube_fuzz.json")).unwrap(),
        )
        .unwrap();
        for (src, wanted) in fuzz.as_object().unwrap() {
            check(src, wanted.as_str());
        }
        assert_eq!(count, 20093);
    } else {
        for (src, wanted) in expected["fuzzPositives"].as_object().unwrap() {
            check(src, wanted.as_str());
        }
        for src in expected["fuzzNegativeSample"].as_array().unwrap() {
            check(src.as_str().unwrap(), None);
        }
        assert_eq!(count, 3079);
    }
    println!("youtube: checked {count}, mismatches 0");
}
