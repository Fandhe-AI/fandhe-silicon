//! ビルドの設定（プロファイルと有効な target feature）を、実行時に記録へ書けるようコンパイル時の環境変数に埋める。
//!
//! 環境由来の値は、許す文字（`[A-Za-z0-9_+.,-]`）に収まるときだけ埋め、収まらなければ空（または記録の形に合わない印）に
//! する（`src/bin/gpu-resolution/build_inputs.rs` の関数。bin の試験も同じ実装を呼ぶ）。`OUT_DIR` はそのまま出さず、
//! プロファイルのディレクトリ名を抜いて `debug`・`release` のときだけ出す。意味づけと検証は `src/bin/gpu-resolution/gpu.rs` の
//! `profile_from`・`target_features_from` が行う（TASK-2950・Issue #8400 のポインタ）。

#[path = "src/bin/gpu-resolution/build_inputs.rs"]
mod build_inputs;

use build_inputs::{
    embedded_profile_dir, only_allowed, pinned_commit_value, target_features_value,
};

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

/// コンパイル時の環境変数 `key` に `value` を埋める。`value` は呼び手が整えた値（改行を含まない）。
fn emit(key: &str, value: &str) {
    println!("cargo:rustc-env={key}={value}");
}

/// 環境変数 `name` の値。無い・UTF-8 でないときは空。
fn env_or_empty(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/bin/gpu-resolution/build_inputs.rs");
    // cargo が build script に渡す値が変わったら、埋めた値を作り直す。
    for name in [
        "PROFILE",
        "OPT_LEVEL",
        "CARGO_CFG_TARGET_FEATURE",
        "CARGO_ENCODED_RUSTFLAGS",
        "CLOCK_RESOLUTION_PINNED_BUILD",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }

    // ビルドのときに環境変数で付ける印（ビルド元の commit の 40 桁の SHA）。その形のときだけ埋め、それ以外は空。
    emit(
        "CLOCK_RESOLUTION_PINNED_BUILD",
        &pinned_commit_value(&env_or_empty("CLOCK_RESOLUTION_PINNED_BUILD")),
    );

    // rustc に渡る追加のフラグ（`RUSTFLAGS`・設定ファイルの `rustflags` を含む）が空でないかだけを埋める（値は埋めない）。
    // `cargo rustc -- <flags>` で最終のターゲットにだけ直に渡したフラグは `CARGO_ENCODED_RUSTFLAGS` に表れず、
    // ここでは検出できない（印を付けるビルドの手順の側で使わない）。
    let flags_set = std::env::var_os("CARGO_ENCODED_RUSTFLAGS").is_some_and(|v| !v.is_empty());
    emit(
        "CLOCK_RESOLUTION_RUSTFLAGS_SET",
        if flags_set { "1" } else { "" },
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
    emit("CLOCK_RESOLUTION_PROFILE_OVERRIDES", &present.join(","));

    emit(
        "CLOCK_RESOLUTION_PROFILE",
        &only_allowed(&env_or_empty("PROFILE")),
    );
    emit(
        "CLOCK_RESOLUTION_OPT_LEVEL",
        &only_allowed(&env_or_empty("OPT_LEVEL")),
    );
    // `OUT_DIR` はそのまま出さず、プロファイルのディレクトリ名を `debug`・`release` のときだけ出す。
    emit(
        "CLOCK_RESOLUTION_PROFILE_DIR",
        embedded_profile_dir(&env_or_empty("OUT_DIR")),
    );
    emit(
        "CLOCK_RESOLUTION_TARGET_FEATURES",
        &target_features_value(&env_or_empty("CARGO_CFG_TARGET_FEATURE")),
    );
}
