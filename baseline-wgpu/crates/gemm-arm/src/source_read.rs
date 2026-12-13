//! 環境変数で受けるソースの読み込みに共通の部品（照合の値の読み取りと上限つきの読み込み）。
//!
//! `external` と `passthrough` の両方が呼ぶ。失敗の種類は呼び出し側が自分の型へ写す。

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use crate::external::MAX_SOURCE_BYTES;

/// 64 桁の小文字の 16 進を 32 バイトへ直す。直せなければ `None`。
pub(crate) fn parse_digest(value: &OsString) -> Option<[u8; 32]> {
    let bytes = value.to_str()?.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let hi = bytes.get(index * 2).copied().and_then(nibble)?;
        let lo = bytes.get(index * 2 + 1).copied().and_then(nibble)?;
        *slot = (hi << 4) | lo;
    }
    Some(out)
}

/// 通常のファイルを上限 + 1 バイトまで読む。リンクと通常でないものは開く前に拒み、開いた後にも確かめ直す。読めなければ `None`。
pub(crate) fn read_capped(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut buf = Vec::new();
    file.take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .ok()?;
    Some(buf)
}
