//! `tests/*.rs` が共有する試験の部品（TASK-2960・TASK-2962 のポインタ）。
//!
//! 作業ディレクトリは `CARGO_TARGET_TMPDIR`（クレートの一時領域）の下に、`DirBuilder`（再帰なし・名前が既にあれば失敗・
//! 作成時から mode `0o700`）で新しく作る。名前が衝突したら通し番号を変えてやり直し、前からあったものは使わず・消さない。
//! 予測できる名前を再帰で消さないので、作ったディレクトリは消さずに残す（`cargo clean` が片づける）。
//! 偽の probe は作業ディレクトリの中にシェルのスクリプトとして書く（書いた後は開いたままにしない）。

#![allow(dead_code)]

use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

static SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// 試験ごとに新しい空のディレクトリを作って返す。
pub fn work_dir(tag: &str) -> PathBuf {
    let parent = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    std::fs::create_dir_all(&parent).unwrap();
    for _ in 0..1000 {
        let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let dir = parent.join(format!("cpu-ops-arm-{tag}-{}-{n}", std::process::id()));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return dir,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("cannot create a work directory: {e}"),
        }
    }
    panic!("no free work directory name");
}

/// 実行できるスクリプトを新しく作る（mode `0o700`。既にある名前は使わない）。書いた後は閉じる。
pub fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::io::Write;
    let path = dir.join(name);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&path)
        .unwrap();
    f.write_all(format!("#!/bin/sh\n{body}\n").as_bytes())
        .unwrap();
    path
}

/// 断面の欄が固定の値になる probe の JSON を、時刻だけ `date` で出すシェルの 1 行（測定を挟む時刻になる）。
pub const GOOD_PROBE_BODY: &str = r#"printf '{"utc":"%s","power_source":"ac","low_power_mode":false,"thermal_warning":false,"loadavg":[1.5,0.25,12.0],"reference":{"sleep_minutes":1,"display_sleep_minutes":2,"disk_sleep_minutes":3},"unavailable":[],"not_probed":["resident_process_stopped","gui_login_state"]}\n' "$(/bin/date -u +%Y-%m-%dT%H:%M:%SZ)""#;

/// 成功する偽の probe。
pub fn good_probe(dir: &Path) -> PathBuf {
    write_script(dir, "probe-good.sh", GOOD_PROBE_BODY)
}

/// 引数のリストを作る。
pub fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// ディレクトリの直下の `.json` の数。
pub fn json_count(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .path()
                .extension()
                .is_some_and(|x| x == "json")
        })
        .count()
}
