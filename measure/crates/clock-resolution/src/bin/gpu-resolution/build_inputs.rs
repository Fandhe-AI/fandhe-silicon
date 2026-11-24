//! `build.rs` が環境から読んだ値を、コンパイル時の環境変数へ埋める前に整える純粋な関数（TASK-2950・Issue #8400 のポインタ）。
//!
//! `build.rs` が `#[path]` で取り込み、bin の試験からも同じ実装を呼ぶ（実装を 2 つに分けない）。
//! 環境由来の値は、許す文字に収まるときだけ埋める。収まらないときは空（または記録の形に合わない印）にして、
//! 測定が拒まれる形にする。

use std::path::Path;

/// 埋めてよい文字か（`[A-Za-z0-9_+.,-]`）。
fn is_allowed(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '.' | ',' | '-')
}

/// 許す文字だけからなる非空の値ならそのまま、そうでなければ空。
pub(crate) fn only_allowed(value: &str) -> String {
    if !value.is_empty() && value.chars().all(is_allowed) {
        value.to_owned()
    } else {
        String::new()
    }
}

/// ビルドのときに環境変数で付ける印を埋める形にする。40 桁の小文字の 16 進（ビルド元の commit の SHA）のときだけ
/// そのまま、それ以外は空。
pub(crate) fn pinned_commit_value(value: &str) -> String {
    if value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        value.to_owned()
    } else {
        String::new()
    }
}

/// `CARGO_CFG_TARGET_FEATURE` の値を埋める形にする。
///
/// 空（feature なし）はそのまま空。許す文字だけならそのまま。収まらないときは、記録の形に合わない印（空白を含む）にして、
/// feature なしとして通らず、測定が拒まれるようにする。
pub(crate) fn target_features_value(value: &str) -> String {
    if value.is_empty() || value.chars().all(is_allowed) {
        value.to_owned()
    } else {
        "unsafe value".to_owned()
    }
}

/// build script の `OUT_DIR` から、プロファイルのディレクトリ名 `<dir>` を取り出す。
///
/// 受ける形は `<target>/[<triple>/]<dir>/build/<pkg>/out` と、cargo の新しい配置の
/// `<target>/[<triple>/]<dir>/build/<pkg>/<hash>/out` の 2 つで、どちらでもなければ `None`（通さない）。
pub(crate) fn profile_dir_from_out_dir(out_dir: &str) -> Option<&str> {
    let path = Path::new(out_dir);
    if path.file_name()?.to_str()? != "out" {
        return None;
    }
    let above = path.parent()?.parent()?;
    let build = if above.file_name()?.to_str()? == "build" {
        above
    } else {
        let build = above.parent()?;
        if build.file_name()?.to_str()? != "build" {
            return None;
        }
        build
    };
    build.parent()?.file_name()?.to_str()
}

/// 埋めるプロファイルのディレクトリ名。`debug`・`release` のときだけその名前、それ以外（形が想定と違う・
/// カスタムプロファイル）は空。
pub(crate) fn embedded_profile_dir(out_dir: &str) -> &'static str {
    match profile_dir_from_out_dir(out_dir) {
        Some("debug") => "debug",
        Some("release") => "release",
        _ => "",
    }
}
