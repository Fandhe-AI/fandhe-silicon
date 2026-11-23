//! ビルドの設定（プロファイルと有効な target feature）を、実行時に記録へ書けるようコンパイル時の環境変数に埋める。
//!
//! 値は検証せずそのまま渡す（プロファイルの上書きは名前だけ）。意味づけと検証は `src/gpu.rs` の `profile_from`・`target_features_from` が行う
//! （TASK-2950・Issue #8400 のポインタ）。

/// コード生成に関わるプロファイルの設定の名前（`CARGO_PROFILE_{DEV,RELEASE}_<名前>` の環境変数で上書きできる）。
const CODEGEN_KEYS: [&str; 11] = [
    "OPT_LEVEL",
    "LTO",
    "CODEGEN_UNITS",
    "DEBUG_ASSERTIONS",
    "OVERFLOW_CHECKS",
    "PANIC",
    "DEBUG",
    "INCREMENTAL",
    "STRIP",
    "SPLIT_DEBUGINFO",
    "RPATH",
];

fn main() {
    // cargo が build script に渡す値が変わったら、埋めた値を作り直す。
    println!("cargo:rerun-if-env-changed=PROFILE");
    println!("cargo:rerun-if-env-changed=OPT_LEVEL");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_FEATURE");
    println!("cargo:rerun-if-changed=build.rs");
    // 確かめたビルドの入口が付ける印。値をそのまま埋める（判定は実行時）。
    println!("cargo:rerun-if-env-changed=CLOCK_RESOLUTION_PINNED_BUILD");
    // 値はそのまま埋めず、ちょうど `1` のときだけ `1`、それ以外は空（改行の注入や値の混入を無くす）。
    let pinned = std::env::var("CLOCK_RESOLUTION_PINNED_BUILD").is_ok_and(|v| v == "1");
    println!(
        "cargo:rustc-env=CLOCK_RESOLUTION_PINNED_BUILD={}",
        if pinned { "1" } else { "" }
    );
    // rustc に渡る追加のフラグ（`RUSTFLAGS`・設定ファイルの `rustflags` を含む）が空でないかだけを埋める（値は埋めない）。
    println!("cargo:rerun-if-env-changed=CARGO_ENCODED_RUSTFLAGS");
    let flags_set = std::env::var_os("CARGO_ENCODED_RUSTFLAGS").is_some_and(|v| !v.is_empty());
    println!(
        "cargo:rustc-env=CLOCK_RESOLUTION_RUSTFLAGS_SET={}",
        if flags_set { "1" } else { "" }
    );
    // 環境変数での上書きが在るかを埋める（値は埋めず、在った変数の名前だけ）。設定ファイルの上書きは見ない。
    let mut present = Vec::new();
    for profile in ["DEV", "RELEASE"] {
        for key in CODEGEN_KEYS {
            let name = format!("CARGO_PROFILE_{profile}_{key}");
            println!("cargo:rerun-if-env-changed={name}");
            if std::env::var_os(&name).is_some() {
                present.push(name);
            }
        }
    }
    println!(
        "cargo:rustc-env=CLOCK_RESOLUTION_PROFILE_OVERRIDES={}",
        present.join(",")
    );
    for (from, to) in [
        ("PROFILE", "CLOCK_RESOLUTION_PROFILE"),
        ("OPT_LEVEL", "CLOCK_RESOLUTION_OPT_LEVEL"),
        // プロファイルのディレクトリ名は、この値の末尾の形から実行時に取り出す。
        ("OUT_DIR", "CLOCK_RESOLUTION_OUT_DIR"),
        (
            "CARGO_CFG_TARGET_FEATURE",
            "CLOCK_RESOLUTION_TARGET_FEATURES",
        ),
    ] {
        // 無いときは空のまま埋める。実行時の検証が失敗にする。
        let value = std::env::var(from).unwrap_or_default();
        println!("cargo:rustc-env={to}={value}");
    }
}
