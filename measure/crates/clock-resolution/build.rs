//! ビルドの設定（プロファイルと有効な target feature）を、実行時に記録へ書けるようコンパイル時の環境変数に埋める。
//!
//! 値は検証せずそのまま渡す。意味づけと検証は `src/gpu.rs` の `profile_from`・`target_features_from` が行う
//! （TASK-2950・Issue #8400 のポインタ）。

fn main() {
    // cargo が build script に渡す値が変わったら、埋めた値を作り直す。
    println!("cargo:rerun-if-env-changed=PROFILE");
    println!("cargo:rerun-if-env-changed=OPT_LEVEL");
    println!("cargo:rerun-if-env-changed=CARGO_CFG_TARGET_FEATURE");
    println!("cargo:rerun-if-changed=build.rs");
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
