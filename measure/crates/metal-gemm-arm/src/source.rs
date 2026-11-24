//! 外部のカーネルのソース 1 本を、固定の rev・パス・sha256 で照らす純粋な関数と定数。
//!
//! bin `fetch-kernel-source` が取得したバイト列を [`verify_source`] に通し、
//! 後続の腕が [`load_source`] で書き出し済みのファイルを読み直す。取得したソースは repo に置かない。

use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::Path;

use fandhe_silicon_core::hash::sha256_bytes;

/// 取得するカーネルのソースの rev（40 桁の 16 進）。
pub const SOURCE_REV: &str = "b3c935c7d5816766c272388bc90b4e02fd498d7a";

/// 取得するカーネルのソースの、clone の中のパス。
pub const GEMM_SOURCE_PATH: &str = "crates/backend-metal/src/shaders/gemm.metal";

/// 取得するカーネルのソースの sha256。
pub const GEMM_SOURCE_SHA256: [u8; 32] = [
    0x7c, 0x01, 0x27, 0xd7, 0x7e, 0x84, 0x8b, 0x82, 0x3d, 0xf2, 0x7c, 0x09, 0xbc, 0x6b, 0x2b, 0x6e,
    0xc6, 0xd8, 0x37, 0xb1, 0xd3, 0xee, 0x4d, 0x57, 0xfb, 0x19, 0x14, 0x95, 0x23, 0xd9, 0xd1, 0xa4,
];

/// 要素ごとの演算のカーネルのソースの、clone の中のパス（rev は [`SOURCE_REV`] と同じ）。
pub const ELEMENTWISE_SOURCE_PATH: &str = "crates/backend-metal/src/shaders/elementwise.metal";

/// 要素ごとの演算のカーネルのソースの sha256。
pub const ELEMENTWISE_SOURCE_SHA256: [u8; 32] = [
    0x3e, 0x20, 0x56, 0xa2, 0x84, 0x9f, 0xca, 0x0b, 0x4e, 0xcd, 0xe4, 0x63, 0xd1, 0x8a, 0x01, 0x09,
    0x25, 0x3a, 0x9e, 0xe9, 0xa1, 0xdb, 0xa0, 0x1c, 0x87, 0xed, 0xd0, 0xe8, 0x63, 0x55, 0x8b, 0xad,
];

/// 要素ごとの演算のカーネルのうち、f32 の加算の入口名。
pub const ELEMENTWISE_ADD_ENTRY: &str = "ew_add_f32";

/// 受け付けるソースの最大バイト数。超える入力はハッシュの前に拒否する。
pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;

/// ソースの照合・読み取りの失敗。文言は固定で、パスやハッシュの値を含まない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SourceError {
    /// ファイルを通常のファイルとして読めない。
    Unreadable,
    /// 長さが [`MAX_SOURCE_BYTES`] を超える。
    TooLarge,
    /// sha256 が期待の値と違う。
    DigestMismatch,
    /// UTF-8 として読めない。
    NotUtf8,
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unreadable => "cannot read the source file",
            Self::TooLarge => "source exceeds the size limit",
            Self::DigestMismatch => "source sha256 differs from the pinned value",
            Self::NotUtf8 => "source is not valid UTF-8",
        })
    }
}

impl std::error::Error for SourceError {}

/// `bytes` を長さ、sha256、UTF-8 の順に照らし、通ったときだけ文字列で返す。
pub fn verify_source_against<'a>(
    bytes: &'a [u8],
    expected: &[u8; 32],
) -> Result<&'a str, SourceError> {
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(SourceError::TooLarge);
    }
    if sha256_bytes(bytes) != *expected {
        return Err(SourceError::DigestMismatch);
    }
    std::str::from_utf8(bytes).map_err(|_| SourceError::NotUtf8)
}

/// `bytes` を [`GEMM_SOURCE_SHA256`] で照らす。
pub fn verify_source(bytes: &[u8]) -> Result<&str, SourceError> {
    verify_source_against(bytes, &GEMM_SOURCE_SHA256)
}

/// `bytes` を [`ELEMENTWISE_SOURCE_SHA256`] で照らす。要素ごとの演算の腕が device を作る前に呼ぶ。
pub fn verify_elementwise_source(bytes: &[u8]) -> Result<&str, SourceError> {
    verify_source_against(bytes, &ELEMENTWISE_SOURCE_SHA256)
}

/// Unix で、読みの前に開く操作が止まらないようにするフラグ `O_NONBLOCK`（値が確かめてある target だけ `Some`）。
///
/// 開く前の検査の後に、パスが FIFO に置き換わると、ブロックする `open` は書き手が現れるまで止まり続ける。
/// `O_NONBLOCK` を付けると FIFO の読み取り専用の `open` はすぐ返るので、開いた後の記述子の種別の検査（通常のファイルか）で拒める。
/// 通常のファイルでは読みの動作に影響しない。値は OS ごとの一次情報の定数で、`libc` に依存せずに置く。
/// - macOS: `<sys/fcntl.h>` の `#define O_NONBLOCK 0x00000004`
/// - Linux（x86・arm・aarch64・riscv・powerpc・s390x・loongarch の共通の定義）: `include/uapi/asm-generic/fcntl.h` の
///   `#define O_NONBLOCK 00004000`（8 進。16 進で `0x800`）
///
/// 上のどれでもない Unix の target では値を確かめていないので `None` にし、フラグを付けずに開く（ビルドは止めない）。
/// その target でも、開く前のパスの検査と開いた後の記述子の検査は変わらず行うので、通常のファイル以外は拒む。ただし、2 つの検査の間に
/// パスが FIFO に置き換わると、`open` が書き手が現れるまで止まりうる（フラグを付ける target との違いはここだけ）。
#[cfg(target_os = "macos")]
const O_NONBLOCK: Option<i32> = Some(0x0004);

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86",
        target_arch = "x86_64",
        target_arch = "arm",
        target_arch = "aarch64",
        target_arch = "riscv32",
        target_arch = "riscv64",
        target_arch = "powerpc",
        target_arch = "powerpc64",
        target_arch = "s390x",
        target_arch = "loongarch64",
    )
))]
const O_NONBLOCK: Option<i32> = Some(0o4000);

#[cfg(all(
    unix,
    not(any(
        target_os = "macos",
        all(
            target_os = "linux",
            any(
                target_arch = "x86",
                target_arch = "x86_64",
                target_arch = "arm",
                target_arch = "aarch64",
                target_arch = "riscv32",
                target_arch = "riscv64",
                target_arch = "powerpc",
                target_arch = "powerpc64",
                target_arch = "s390x",
                target_arch = "loongarch64",
            )
        )
    ))
))]
const O_NONBLOCK: Option<i32> = None;

/// `path` を読み取りで開き、**開いた記述子**が通常のファイルであることを確かめて返す。
///
/// 検査は 2 段。開く前に `fs::metadata(path)` が通常のファイルであることを確かめ（初めから FIFO などを指すパスでは `open` を呼ばない）、
/// 開いた後に記述子（`File::metadata`）でもう一度確かめる（2 つの間にパスが別の種別へ置き換わっても、誤読せずに拒む）。
/// macOS と値を確かめた Linux の arch では `O_NONBLOCK` で開くので、置き換わった FIFO でも `open` が止まらない。
/// それ以外の target ではフラグを付けずに開くので、開く前の検査と開く操作の間の置き換えだけは `open` が止まりうる。
fn open_regular_file(path: &Path) -> Result<File, SourceError> {
    let before = std::fs::metadata(path).map_err(|_| SourceError::Unreadable)?;
    if !before.is_file() {
        return Err(SourceError::Unreadable);
    }
    let file = open_for_read(path).map_err(|_| SourceError::Unreadable)?;
    ensure_regular_file(file)
}

/// `path` を読み取りで開く（検査はしない）。`O_NONBLOCK` を付ける target では、FIFO でも `open` が止まらない。
///
/// [`open_regular_file`] の開く部分。種別の再検査（[`ensure_regular_file`]）と分けて、試験が FIFO を直に渡せるようにする。
#[doc(hidden)]
pub fn open_for_read(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if let Some(flag) = O_NONBLOCK {
            options.custom_flags(flag);
        }
    }
    options.open(path)
}

/// 開いた記述子（`File::metadata`）が通常のファイルであることを確かめ、そうでなければ [`SourceError::Unreadable`]。
///
/// [`open_regular_file`] の開いた後の部分。開く前のパスの検査の後でパスが別の種別へ置き換わっても、誤読せずに拒む。
#[doc(hidden)]
pub fn ensure_regular_file(file: File) -> Result<File, SourceError> {
    let opened = file.metadata().map_err(|_| SourceError::Unreadable)?;
    if !opened.is_file() {
        return Err(SourceError::Unreadable);
    }
    Ok(file)
}

/// `path` の通常のファイルを上限つきで読み、[`verify_source`] を通ったものだけを返す。
pub fn load_source(path: &Path) -> Result<String, SourceError> {
    let file = open_regular_file(path)?;
    let mut buf = Vec::new();
    file.take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| SourceError::Unreadable)?;
    verify_source(&buf).map(str::to_owned)
}

/// `path` の通常のファイルを上限つきで読み、`expected` に一致したものだけを返す。
///
/// 検査は [`load_source`] と同じで、期待の sha256 を引数で受ける。通常のファイルかは、開いた後の記述子で確かめる。
pub fn load_source_against(path: &Path, expected: &[u8; 32]) -> Result<String, SourceError> {
    let file = open_regular_file(path)?;
    let mut buf = Vec::new();
    file.take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| SourceError::Unreadable)?;
    verify_source_against(&buf, expected).map(str::to_owned)
}

/// コマンドの引数の検査の失敗。どの引数かだけを表し、値は含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArgError {
    /// rev が 40 桁の小文字の 16 進でない。
    Rev,
    /// パスが素直な相対パスでない。
    Path,
    /// sha256 が 64 桁の小文字の 16 進でない。
    Sha256,
}

impl fmt::Display for ArgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rev => "rev must be 40 lowercase hex digits",
            Self::Path => "path must be a plain relative path",
            Self::Sha256 => "sha256 must be 64 lowercase hex digits",
        })
    }
}

impl std::error::Error for ArgError {}

/// 実行時に受けるパスの最大バイト数。超える入力は git を起動する前に拒否する。
pub const MAX_SOURCE_PATH_BYTES: usize = 4096;

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// rev が 40 桁の小文字の 16 進だけであることを確かめる。bin が git に渡す前に呼ぶ。
pub fn check_rev(s: &str) -> Result<&str, ArgError> {
    if is_lower_hex(s, 40) {
        Ok(s)
    } else {
        Err(ArgError::Rev)
    }
}

/// パスを、`<rev>:<path>` の読みが一意で、オプションにも絶対パスにも読まれない形に限る。
///
/// 空・長すぎる・`-` か `/` で始まる・`\`・NUL・改行・`:` を含む・空か `.` か `..` の成分を持つものを拒否する。
pub fn check_source_path(s: &str) -> Result<&str, ArgError> {
    if s.is_empty()
        || s.len() > MAX_SOURCE_PATH_BYTES
        || s.starts_with('-')
        || s.starts_with('/')
        || s.chars()
            .any(|c| matches!(c, '\\' | '\0' | '\n' | '\r' | ':'))
        || s.split('/').any(|c| matches!(c, "" | "." | ".."))
    {
        return Err(ArgError::Path);
    }
    Ok(s)
}

/// 64 桁の小文字の 16 進を 32 バイトに解く。
pub fn parse_sha256_hex(s: &str) -> Result<[u8; 32], ArgError> {
    if !is_lower_hex(s, 64) {
        return Err(ArgError::Sha256);
    }
    let nib = |b: u8| if b <= b'9' { b - b'0' } else { b - b'a' + 10 };
    let b = s.as_bytes();
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (nib(b[2 * i]) << 4) | nib(b[2 * i + 1]);
    }
    Ok(out)
}
