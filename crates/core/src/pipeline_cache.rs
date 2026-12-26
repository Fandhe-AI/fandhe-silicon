//! パイプラインのキャッシュの入れ物と操作、取り出したバイト列に付ける封筒、合わないバイト列を断る理由の型（TASK-506）。
//!
//! 入れ物（[`PipelineCacheHandle`]）は呼び出し側が [`PipelineCacheOps::create_cache`] で作って持ち、
//! `ComputeOps::create_pipeline_reported` に [`PipelineCreationOptions`] で渡す。渡さない作成は入れ物を使わない。
//!
//! 背後実装は、取り出したバイト列を [`__backend_seal`] で包んで利用側へ渡し、利用側から受けたバイト列を
//! [`__backend_open`] で照らしてから下位の API へ渡す。feature の条件なしで公開される。
//!
//! 封筒は頭部 88 バイトの直後にデータが続く。整数は符号なしのリトルエンディアンで、詰め物は無い。
//!
//! | 位置 | 長さ | 項目 |
//! | --- | --- | --- |
//! | 0 | 8 | 目印 `FSPCACHE` |
//! | 8 | 4 | 封筒の版 |
//! | 12 | 4 | 背後実装の種類（Metal は 1、Vulkan は 2） |
//! | 16 | 32 | device の識別 |
//! | 48 | 8 | データのバイト数 |
//! | 56 | 32 | データの SHA-256 |
//!
//! 封筒は壊れと取り違えを見つけるためのもので、作り手が本物かは確かめない。

use crate::capability::BackendKind;
use crate::error::ContractError;
use crate::hash::sha256_bytes;
use std::any::Any;
use std::fmt;

mod capability_key;
pub use capability_key::{
    PIPELINE_CACHE_CAPABILITY_KEYS, PIPELINE_CACHE_HIT_REQUIRED, PIPELINE_COMPILED_BYTES,
    PIPELINE_CREATION_REPORT, PIPELINE_FROM_IDENTIFIER,
};

/// 封筒の先頭に置く目印。
const MAGIC: [u8; 8] = *b"FSPCACHE";

/// 付ける封筒の版。照らす側が受けるのもこの版だけ。
const VERSION: u32 = 1;

/// 頭部のバイト数。
const HEADER_LEN: usize = 88;

/// パイプラインのキャッシュの入れ物の記述子。
///
/// ```
/// use fandhe_silicon_core::pipeline_cache::PipelineCacheDescriptor;
/// let mut desc = PipelineCacheDescriptor::new();
/// assert_eq!(desc.label, None);
/// desc.label = Some("shaders");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct PipelineCacheDescriptor<'a> {
    /// 診断に使う名前。
    pub label: Option<&'a str>,
}

impl PipelineCacheDescriptor<'_> {
    /// 名前の無い記述子を作る。
    pub fn new() -> Self {
        Self::default()
    }
}

/// パイプラインのキャッシュの入れ物。背後実装の物を持ち、呼び出し側が所有する。
///
/// `PipelineCacheOps::create_cache` が作る。値を落とすと、持っている背後実装の物も手放す。複製はできない。
///
/// ```compile_fail,E0599
/// fn copy(cache: fandhe_silicon_core::pipeline_cache::PipelineCacheHandle) {
///     let _second = cache.clone();
/// }
/// ```
///
/// 作ったスレッドの外へは渡せない。
///
/// ```compile_fail,E0277
/// fn send<T: Send>() {}
/// send::<fandhe_silicon_core::pipeline_cache::PipelineCacheHandle>();
/// ```
///
/// 参照もスレッドの間で共有できない。
///
/// ```compile_fail,E0277
/// fn sync<T: Sync>() {}
/// sync::<fandhe_silicon_core::pipeline_cache::PipelineCacheHandle>();
/// ```
pub struct PipelineCacheHandle {
    device_id: u64,
    inner: Box<dyn Any>,
}

impl PipelineCacheHandle {
    /// 背後実装が、作った device の識別子と自分の物から値を作る。
    #[doc(hidden)]
    pub fn __backend_new<T: Any>(device_id: u64, inner: T) -> Self {
        Self {
            device_id,
            inner: Box::new(inner),
        }
    }

    /// 作った device の識別子。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }

    /// 背後実装が中身を型を指定して借りる。型が違えば `None`。
    #[doc(hidden)]
    pub fn __backend_contents<T: Any>(&self) -> Option<&T> {
        self.inner.downcast_ref::<T>()
    }
}

impl fmt::Debug for PipelineCacheHandle {
    /// 中身は出さない。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PipelineCacheHandle(..)")
    }
}

/// `ComputeOps::create_pipeline_reported` に添える指定。
///
/// ```
/// use fandhe_silicon_core::pipeline_cache::{PipelineCacheHandle, PipelineCreationOptions};
///
/// fn with_cache(cache: &PipelineCacheHandle) -> PipelineCreationOptions<'_> {
///     let mut options = PipelineCreationOptions::new();
///     options.cache = Some(cache);
///     options
/// }
/// assert!(PipelineCreationOptions::new().cache.is_none());
/// ```
#[derive(Debug, Clone, Copy, Default)]
#[non_exhaustive]
pub struct PipelineCreationOptions<'a> {
    /// 使う入れ物。`None` なら入れ物を使わずに作る。
    pub cache: Option<&'a PipelineCacheHandle>,
}

impl PipelineCreationOptions<'_> {
    /// 入れ物を使わない指定を作る。
    pub fn new() -> Self {
        Self::default()
    }
}

/// パイプラインの作成の報告。`ComputeOps::create_pipeline_reported` がハンドルと一緒に返す。
///
/// ```
/// let report = fandhe_silicon_core::pipeline_cache::CreationReport::new();
/// assert_eq!((report.duration_ns, report.cache_hit), (None, None));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CreationReport {
    /// 作成にかかった時間（ナノ秒）。背後実装が報告しなければ `None`。
    pub duration_ns: Option<u64>,
    /// 入れ物の中の物を使って作れたか。背後実装が報告しなければ `None`。
    pub cache_hit: Option<bool>,
}

impl CreationReport {
    /// 報告の無い値を作る。
    pub fn new() -> Self {
        Self::default()
    }
}

/// パイプラインのキャッシュの操作。`Device::pipeline_caches` が返す。
pub trait PipelineCacheOps {
    /// 空の入れ物を作る。
    ///
    /// 入れ物を作れない背後実装は `Unsupported` を返す。
    fn create_cache(
        &self,
        desc: &PipelineCacheDescriptor<'_>,
    ) -> Result<PipelineCacheHandle, ContractError>;

    /// 入れ物の中身を、封筒の付いたバイト列にして返す。
    ///
    /// - 別の device の入れ物は、下位の API を呼ばずに `DeviceMismatch`。
    /// - 取り出す間は入れ物を占有する。
    ///
    /// ```compile_fail,E0502
    /// use fandhe_silicon_core::pipeline_cache::{
    ///     PipelineCacheHandle, PipelineCacheOps, PipelineCreationOptions,
    /// };
    /// fn read(ops: &dyn PipelineCacheOps, cache: &mut PipelineCacheHandle) {
    ///     let mut options = PipelineCreationOptions::new();
    ///     options.cache = Some(cache);
    ///     let _ = ops.pipeline_cache_data(cache);
    ///     let _ = options.cache;
    /// }
    /// ```
    fn pipeline_cache_data(
        &self,
        cache: &mut PipelineCacheHandle,
    ) -> Result<Vec<u8>, ContractError>;
}

/// パイプラインのキャッシュのバイト列を断った理由。`ContractError::PipelineCacheRejected` が運ぶ。
///
/// 値は、封筒から読んだ中身（版・識別・長さ）を持たない。
///
/// 外の crate の `match` には `_` の腕が要る。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::pipeline_cache::PipelineCacheRejectReason as R;
/// fn name(r: R) -> &'static str {
///     match r {
///         R::NotAnEnvelope => "not an envelope",
///         R::UnknownVersion => "version",
///         R::OtherBackend => "backend",
///         R::OtherDevice => "device",
///         R::LengthMismatch => "length",
///         R::HashMismatch => "hash",
///     }
/// }
/// ```
///
/// ```
/// use fandhe_silicon_core::pipeline_cache::PipelineCacheRejectReason as R;
/// fn name(r: R) -> &'static str {
///     match r {
///         R::OtherDevice => "device",
///         _ => "other",
///     }
/// }
/// assert_eq!(name(R::OtherDevice), "device");
/// assert_eq!(name(R::HashMismatch), "other");
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PipelineCacheRejectReason {
    /// 先頭が目印でない。
    NotAnEnvelope,
    /// 封筒の版が、このビルドの読む版でない。
    UnknownVersion,
    /// 背後実装の番号が、読み込む device の背後実装のものでない。
    OtherBackend,
    /// device の識別が、読み込む device のものと等しくない。
    OtherDevice,
    /// 頭部の途中で列が終わるか、データのバイト数の欄が残りの長さと等しくないか 0。
    LengthMismatch,
    /// データから計算した SHA-256 が、頭部の値と等しくない。
    HashMismatch,
}

/// 封筒に書く背後実装の番号。封筒を作らない背後実装は `None`。
///
/// 値は保存したバイト列に残る。`BackendKind` の判別値を使わず、ここに書いた数だけを使う。
fn backend_number(backend: BackendKind) -> Option<u32> {
    match backend {
        BackendKind::Metal => Some(1),
        BackendKind::Vulkan => Some(2),
        _ => None,
    }
}

/// `bytes` の `at` から 4 バイトの整数を読む。足りなければ `None`。
fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..)?.first_chunk::<4>()?;
    Some(u32::from_le_bytes(*field))
}

/// 背後実装が返したバイト列に封筒を付ける。`device` は背後実装が作る device の識別。
///
/// 番号の無い背後実装・空のデータ・長さの計算のあふれは `None`。
#[doc(hidden)]
pub fn __backend_seal(backend: BackendKind, device: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    let number = backend_number(backend)?;
    if data.is_empty() {
        return None;
    }
    let len = u64::try_from(data.len()).ok()?;
    let mut sealed = Vec::with_capacity(HEADER_LEN.checked_add(data.len())?);
    sealed.extend_from_slice(&MAGIC);
    sealed.extend_from_slice(&VERSION.to_le_bytes());
    sealed.extend_from_slice(&number.to_le_bytes());
    sealed.extend_from_slice(device);
    sealed.extend_from_slice(&len.to_le_bytes());
    sealed.extend_from_slice(&sha256_bytes(data));
    sealed.extend_from_slice(data);
    Some(sealed)
}

/// 封筒を照らし、全部合ったときだけデータを返す。
///
/// 順は、目印・版・背後実装の種類・頭部の長さ・device の識別・データのバイト数・SHA-256 で、
/// 最初に合わなかった理由を `PipelineCacheRejected` で返す。封筒に書かれた長さで確保しない。
#[doc(hidden)]
pub fn __backend_open<'a>(
    backend: BackendKind,
    device: &[u8; 32],
    bytes: &'a [u8],
) -> Result<&'a [u8], ContractError> {
    open(backend, device, bytes).map_err(|reason| ContractError::PipelineCacheRejected { reason })
}

fn open<'a>(
    backend: BackendKind,
    device: &[u8; 32],
    bytes: &'a [u8],
) -> Result<&'a [u8], PipelineCacheRejectReason> {
    use PipelineCacheRejectReason as Reason;

    if !bytes.starts_with(&MAGIC) {
        return Err(Reason::NotAnEnvelope);
    }
    if read_u32(bytes, 8).ok_or(Reason::LengthMismatch)? != VERSION {
        return Err(Reason::UnknownVersion);
    }
    let number = read_u32(bytes, 12).ok_or(Reason::LengthMismatch)?;
    if backend_number(backend) != Some(number) {
        return Err(Reason::OtherBackend);
    }
    let (header, data) = bytes
        .split_first_chunk::<HEADER_LEN>()
        .ok_or(Reason::LengthMismatch)?;
    if header[16..48] != device[..] {
        return Err(Reason::OtherDevice);
    }
    let len = header[48..56]
        .first_chunk::<8>()
        .and_then(|field| usize::try_from(u64::from_le_bytes(*field)).ok())
        .ok_or(Reason::LengthMismatch)?;
    if len == 0 || len != data.len() {
        return Err(Reason::LengthMismatch);
    }
    if header[56..88] != sha256_bytes(data)[..] {
        return Err(Reason::HashMismatch);
    }
    Ok(data)
}
