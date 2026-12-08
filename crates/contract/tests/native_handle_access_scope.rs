//! `NativeDeviceHandle` の中身を背後実装の外が読まないことの試験（TASK-170）。
//!
//! `crates/*/src` の `.rs` を走査し、読む口の語を含むファイルが定義と背後実装の module だけであること、
//! 読む口が `#[doc(hidden)]` であること、構造体に公開の欄が無いこと、`Debug` が中身を出さないことを確かめる。
//! device には触れない。
#![cfg(not(target_arch = "wasm32"))]

#[allow(dead_code)]
mod common;

use common::strip_comments_and_literals;
use fandhe_silicon_core::device::{DeviceOwnership, NativeDeviceHandle};
use std::fs;
use std::path::Path;

const WORD: &str = "__backend_downcast_ref";
const DEVICE_RS: &str = "crates/core/src/device.rs";

/// 各エントリのパスを集める。読めないエントリは `errors` へ。
fn entry_paths(rd: fs::ReadDir, errors: &mut Vec<String>) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    for e in rd {
        match e {
            Ok(e) => paths.push(e.path()),
            Err(err) => errors.push(format!("read_dir entry: {err}")),
        }
    }
    paths
}

/// `dir` の下の `.rs` を名前順に集める。読めないものは `errors` へ。
fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, String)>, errors: &mut Vec<String>) {
    let mut entries: Vec<_> = match fs::read_dir(dir) {
        Ok(rd) => entry_paths(rd, &mut *errors),
        Err(e) => {
            errors.push(format!("{}: {e}", dir.display()));
            return;
        }
    };
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, base, out, errors);
        } else if p.extension().is_some_and(|x| x == "rs") {
            match fs::read_to_string(&p) {
                Ok(text) => {
                    let rel = p.strip_prefix(base).unwrap();
                    let parts: Vec<_> = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    out.push((format!("crates/{}", parts.join("/")), text));
                }
                Err(e) => errors.push(format!("{}: {e}", p.display())),
            }
        }
    }
}

/// `crates/*/src` の `.rs` を集める。
fn collect_src_files(crates_dir: &Path) -> (Vec<(String, String)>, Vec<String>) {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    let mut crates: Vec<_> = match fs::read_dir(crates_dir) {
        Ok(rd) => entry_paths(rd, &mut errors),
        Err(e) => {
            errors.push(format!("{}: {e}", crates_dir.display()));
            return (out, errors);
        }
    };
    crates.sort();
    for c in crates {
        let src = c.join("src");
        if src.is_dir() {
            walk(&src, crates_dir, &mut out, &mut errors);
        }
    }
    (out, errors)
}

fn is_allowed_location(rel: &str) -> bool {
    if rel == DEVICE_RS {
        return true;
    }
    match rel.strip_prefix("crates/contract/src/") {
        Some(rest) => !rest.contains('/') && rest.starts_with("backend_") && rest.ends_with(".rs"),
        None => false,
    }
}

fn downcast_location_violations(files: &[(String, String)]) -> Vec<String> {
    files
        .iter()
        .filter(|(rel, text)| text.contains(WORD) && !is_allowed_location(rel))
        .map(|(rel, _)| rel.clone())
        .collect()
}

fn doc_hidden_violations(device_rs: &str) -> Vec<String> {
    let stripped = strip_comments_and_literals(device_rs);
    let lines: Vec<&str> = stripped.lines().collect();
    let needle = format!("fn {WORD}");
    let defs: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains(&needle))
        .map(|(i, _)| i)
        .collect();
    if defs.len() != 1 {
        return vec![format!(
            "expected exactly one definition, found {}",
            defs.len()
        )];
    }
    let mut i = defs[0];
    while i > 0 {
        let prev = lines[i - 1].trim();
        if prev.is_empty() || prev.starts_with("#[") {
            if prev == "#[doc(hidden)]" {
                return Vec::new();
            }
            i -= 1;
        } else {
            break;
        }
    }
    vec!["definition is not preceded by #[doc(hidden)]".to_string()]
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn pub_field_violations(device_rs: &str) -> Vec<String> {
    let stripped = strip_comments_and_literals(device_rs);
    let key = "struct NativeDeviceHandle";
    let hits: Vec<usize> = stripped.match_indices(key).map(|(i, _)| i).collect();
    if hits.len() != 1 {
        return vec![format!("expected exactly one struct, found {}", hits.len())];
    }
    let rest = stripped[hits[0] + key.len()..].trim_start();
    if !rest.starts_with('{') {
        return vec!["struct is not a braced struct".to_string()];
    }
    let mut depth = 0usize;
    let mut end = None;
    for (i, c) in rest.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(end) = end else {
        return vec!["struct body is not closed".to_string()];
    };
    let body = &rest[1..end];
    let mut v = Vec::new();
    if !body.contains(':') {
        v.push("struct body has no field".to_string());
    }
    for (i, _) in body.match_indices("pub") {
        let before = body[..i].chars().next_back();
        let after = body[i + 3..].chars().next();
        if !before.is_some_and(is_ident) && !after.is_some_and(is_ident) {
            v.push("struct has a pub field".to_string());
            break;
        }
    }
    v
}

fn real_files() -> Vec<(String, String)> {
    let crates_dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let (files, errors) = collect_src_files(crates_dir);
    assert!(errors.is_empty(), "unreadable sources: {errors:?}");
    files
}

fn real_device_rs() -> String {
    real_files()
        .into_iter()
        .find(|(rel, _)| rel == DEVICE_RS)
        .map(|(_, t)| t)
        .expect("device.rs must be scanned")
}

// DEV-217
#[test]
fn backend_downcast_is_called_only_by_its_definition_and_backend_modules() {
    let files = real_files();
    let v = downcast_location_violations(&files);
    assert!(
        v.is_empty(),
        "files outside the allowed locations use the reader: {v:?}"
    );
    assert!(
        files
            .iter()
            .any(|(rel, t)| rel == DEVICE_RS && t.contains(WORD))
    );
}

// DEV-217
#[test]
fn the_scan_is_not_empty() {
    let files = real_files();
    assert!(!files.is_empty(), "no source file was scanned");
    assert!(files.iter().any(|(r, _)| r == DEVICE_RS));
    assert!(
        files
            .iter()
            .any(|(r, _)| r.starts_with("crates/contract/src/backend_"))
    );
    let needle = format!("fn {WORD}");
    let defs: Vec<_> = files
        .iter()
        .filter(|(_, t)| strip_comments_and_literals(t).contains(&needle))
        .map(|(r, _)| r.as_str())
        .collect();
    assert_eq!(defs, vec![DEVICE_RS]);
}

// DEV-217
#[test]
fn backend_downcast_definition_is_doc_hidden() {
    let v = doc_hidden_violations(&real_device_rs());
    assert!(v.is_empty(), "{v:?}");
}

// DEV-217
#[test]
fn native_device_handle_has_no_public_field() {
    let v = pub_field_violations(&real_device_rs());
    assert!(v.is_empty(), "{v:?}");
}

// DEV-217
#[test]
fn native_device_handle_debug_hides_the_payload() {
    let marker = "payload-marker-0123";
    let h = NativeDeviceHandle::new(String::from(marker));
    for s in [format!("{h:?}"), format!("{h:#?}")] {
        assert_eq!(s, "NativeDeviceHandle(..)");
        assert!(!s.contains(marker));
    }
    let own = DeviceOwnership::Imported {
        native: NativeDeviceHandle::new(String::from(marker)),
    };
    let s = format!("{own:?}");
    assert!(s.contains("NativeDeviceHandle(..)"), "{s}");
    assert!(!s.contains(marker), "{s}");
}

// DEV-217
#[test]
fn the_checks_flag_synthetic_violations() {
    let with_word = |p: &str| vec![(p.to_string(), format!("x.{WORD}()"))];
    for p in [
        "crates/exec/src/lib.rs",
        "crates/upper/src/lib.rs",
        "crates/contract/src/cpu_ops.rs",
        "crates/contract/src/backend_metal/sub.rs",
        "crates/core/src/other.rs",
    ] {
        assert_eq!(downcast_location_violations(&with_word(p)).len(), 1, "{p}");
    }
    assert!(
        downcast_location_violations(&with_word("crates/contract/src/backend_vulkan.rs"))
            .is_empty()
    );

    let dev = real_device_rs();
    assert!(doc_hidden_violations(&dev).is_empty());
    assert!(!doc_hidden_violations(&dev.replace("#[doc(hidden)]", "#[inline]")).is_empty());
    assert!(!doc_hidden_violations("fn other() {}").is_empty());
    let twice = format!("{dev}\n#[doc(hidden)]\nfn {WORD}() {{}}\n");
    assert!(!doc_hidden_violations(&twice).is_empty());

    assert!(pub_field_violations(&dev).is_empty());
    assert!(!pub_field_violations(&dev.replace("    inner:", "    pub inner:")).is_empty());
    assert!(!pub_field_violations(&dev.replace("    inner:", "    pub(crate) inner:")).is_empty());
    assert!(!pub_field_violations("pub struct NativeDeviceHandle(Box<u8>);").is_empty());
    assert!(!pub_field_violations("pub struct NativeDeviceHandle {}").is_empty());
}
