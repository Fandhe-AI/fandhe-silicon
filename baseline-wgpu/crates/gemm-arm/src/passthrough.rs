//! 実行時に受けた MSL から pipeline の作成まで進める腕の、device に触れない前半（spec TASK-1012 のポインタ）。
//!
//! device の前の検査（[`check_passthrough_request`]）、function constant の組（[`FunctionConstants`]）、
//! 環境変数から受ける MSL の読み込み（[`PassthroughMsl`]）、pipeline の作成結果の型（[`PipelineReport`]）を持つ。
//! どの失敗も別の経路で計算せず `Err` を返し、文言と `Debug` にパス・sha256・入口名・ソースの断片を出さない。

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use fandhe_silicon_core::hash::sha256_bytes;
use fandhe_silicon_core::parity::gemm_gate::{GateInputs, ValidationLayerSetting};
use fandhe_silicon_core::parity::gemm_inputs::GemmInputDtype;

use crate::device::ArmError;
pub use crate::external::{KERNEL_SHA256_ENV, KERNEL_SOURCE_ENV, MAX_SOURCE_BYTES};

/// 入口名を受ける環境変数の名前。
pub const KERNEL_ENTRY_ENV: &str = "FANDHE_SILICON_KERNEL_ENTRY";

/// 入口名の最大バイト数。
const MAX_ENTRY_BYTES: usize = 64;

/// function constant の組の個数。
pub const PASSTHROUGH_CONSTANT_COUNT: usize = 18;

/// この腕を呼ぶ口の識別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassthroughArm {
    /// wgpu の passthrough のシェーダーの口。
    G4,
    /// `wgpu::hal` の口。
    G8,
}

impl PassthroughArm {
    /// 結果の文言に出す固定の名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::G4 => "g4",
            Self::G8 => "g8",
        }
    }
}

/// device の前の検査。device にもソースにも触れない。
///
/// 順は、`arm` が `expected` と同じか（違えば `WrongArm`）、dtype と入力の種類が合うか
/// （f32 は f32、f16acc は binary16。違えば `InputMismatch`）、検証レイヤーが有効か
/// （無効なら `ValidationLayerRequired`）。
pub fn check_passthrough_request(
    expected: PassthroughArm,
    arm: PassthroughArm,
    dtype: GemmInputDtype,
    inputs: &GateInputs,
) -> Result<(), ArmError> {
    if arm != expected {
        return Err(ArmError::WrongArm);
    }
    match (dtype, inputs) {
        (GemmInputDtype::F32, GateInputs::F32(_))
        | (GemmInputDtype::F16Acc, GateInputs::Binary16(_)) => {}
        _ => return Err(ArmError::InputMismatch),
    }
    if !ValidationLayerSetting::from_env().is_enabled() {
        return Err(ArmError::ValidationLayerRequired);
    }
    Ok(())
}

/// function constant 1 つの値。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConstantValue {
    /// 符号なし整数。
    UInt(u32),
    /// 真偽値。
    Bool(bool),
}

/// 組の作成の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConstantsError {
    /// 個数が [`PASSTHROUGH_CONSTANT_COUNT`] でない。
    Count,
    /// index が 0 から個数未満を重複なく覆っていない。
    Index,
}

impl fmt::Display for ConstantsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Count => "the constant count does not match",
            Self::Index => "the constant indices do not cover the range exactly once",
        })
    }
}

impl std::error::Error for ConstantsError {}

/// 18 個の function constant の組。index は 0 から 17 を 1 つずつ覆う。
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionConstants {
    entries: Vec<(u32, ConstantValue)>,
}

impl FunctionConstants {
    /// 個数と index の覆いを照らして作る。値は呼び出し側が渡す。
    pub fn new(entries: &[(u32, ConstantValue)]) -> Result<Self, ConstantsError> {
        if entries.len() != PASSTHROUGH_CONSTANT_COUNT {
            return Err(ConstantsError::Count);
        }
        let mut seen = [false; PASSTHROUGH_CONSTANT_COUNT];
        for (index, _) in entries {
            let slot = usize::try_from(*index)
                .ok()
                .and_then(|i| seen.get_mut(i))
                .ok_or(ConstantsError::Index)?;
            if *slot {
                return Err(ConstantsError::Index);
            }
            *slot = true;
        }
        Ok(Self {
            entries: entries.to_vec(),
        })
    }

    /// 渡された順の組。
    pub fn entries(&self) -> &[(u32, ConstantValue)] {
        &self.entries
    }

    /// 上書きの組へ直す。名前は index の 10 進、値は整数がそのまま・真偽が 1.0 / 0.0。
    pub fn override_pairs(&self) -> Vec<(String, f64)> {
        self.entries
            .iter()
            .map(|(index, value)| {
                let v = match value {
                    ConstantValue::UInt(u) => f64::from(*u),
                    ConstantValue::Bool(true) => 1.0,
                    ConstantValue::Bool(false) => 0.0,
                };
                (index.to_string(), v)
            })
            .collect()
    }
}

/// 読み込みの失敗。どの段かだけを表し、値は含まない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PassthroughSourceError {
    /// 3 つの値のどれかが無い。
    Missing,
    /// sha256 が 64 桁の小文字の 16 進でない。
    InvalidDigest,
    /// 入口名が `[A-Za-z_][A-Za-z0-9_]{0,63}` でない。
    InvalidEntry,
    /// 通常のファイルとして読めない。
    Unreadable,
    /// 上限を超える。
    TooLarge,
    /// sha256 が一致しない。
    DigestMismatch,
    /// UTF-8 でない。
    NotUtf8,
}

impl fmt::Display for PassthroughSourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Missing => "kernel source, digest or entry value is missing",
            Self::InvalidDigest => "digest must be lowercase hex of the expected length",
            Self::InvalidEntry => "entry name is not accepted",
            Self::Unreadable => "source is not a readable regular file",
            Self::TooLarge => "source exceeds the size limit",
            Self::DigestMismatch => "source digest does not match",
            Self::NotUtf8 => "source is not valid text",
        })
    }
}

impl std::error::Error for PassthroughSourceError {}

/// 照らしを通った MSL のテキスト・入口名・計算した sha256。
///
/// 作れるのは [`PassthroughMsl::from_lookup`] と [`PassthroughMsl::from_env`] だけ。
#[derive(Clone, PartialEq, Eq)]
pub struct PassthroughMsl {
    text: String,
    entry: String,
    sha256: [u8; 32],
}

impl fmt::Debug for PassthroughMsl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PassthroughMsl").finish_non_exhaustive()
    }
}

impl PassthroughMsl {
    /// 環境変数から作る。
    pub fn from_env() -> Result<Self, PassthroughSourceError> {
        Self::from_lookup(|name| std::env::var_os(name))
    }

    /// 名前から値を引く関数から作る。検査の順は固定で、最初に当たった失敗を返す。
    pub fn from_lookup<F>(lookup: F) -> Result<Self, PassthroughSourceError>
    where
        F: Fn(&str) -> Option<OsString>,
    {
        let (path, digest, entry) = match (
            lookup(KERNEL_SOURCE_ENV),
            lookup(KERNEL_SHA256_ENV),
            lookup(KERNEL_ENTRY_ENV),
        ) {
            (Some(p), Some(d), Some(e)) => (p, d, e),
            _ => return Err(PassthroughSourceError::Missing),
        };
        let expected = parse_digest(&digest)?;
        let entry = parse_entry(&entry)?;
        let bytes = read_capped(Path::new(&path))?;
        if bytes.len() > MAX_SOURCE_BYTES {
            return Err(PassthroughSourceError::TooLarge);
        }
        let actual = sha256_bytes(&bytes);
        if actual != expected {
            return Err(PassthroughSourceError::DigestMismatch);
        }
        let text = String::from_utf8(bytes).map_err(|_| PassthroughSourceError::NotUtf8)?;
        Ok(Self {
            text,
            entry,
            sha256: actual,
        })
    }

    /// 照らしを通ったテキスト。
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 入口名。
    pub fn entry(&self) -> &str {
        &self.entry
    }

    /// テキストの sha256。
    pub fn sha256(&self) -> [u8; 32] {
        self.sha256
    }
}

/// 64 桁の小文字の 16 進を 32 バイトへ直す。
fn parse_digest(value: &OsString) -> Result<[u8; 32], PassthroughSourceError> {
    let text = value
        .to_str()
        .ok_or(PassthroughSourceError::InvalidDigest)?;
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return Err(PassthroughSourceError::InvalidDigest);
    }
    let nibble = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    };
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let hi = bytes.get(index * 2).copied().and_then(nibble);
        let lo = bytes.get(index * 2 + 1).copied().and_then(nibble);
        match (hi, lo) {
            (Some(hi), Some(lo)) => *slot = (hi << 4) | lo,
            _ => return Err(PassthroughSourceError::InvalidDigest),
        }
    }
    Ok(out)
}

/// 入口名を `[A-Za-z_][A-Za-z0-9_]{0,63}` で照らす。
fn parse_entry(value: &OsString) -> Result<String, PassthroughSourceError> {
    let text = value.to_str().ok_or(PassthroughSourceError::InvalidEntry)?;
    let bytes = text.as_bytes();
    let head_ok = bytes
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_');
    let rest_ok = bytes
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_');
    if !head_ok || !rest_ok || bytes.len() > MAX_ENTRY_BYTES {
        return Err(PassthroughSourceError::InvalidEntry);
    }
    Ok(text.to_owned())
}

/// 通常のファイルを上限 + 1 バイトまで読む。リンクと通常でないものは開く前に拒み、開いた後にも確かめ直す。
fn read_capped(path: &Path) -> Result<Vec<u8>, PassthroughSourceError> {
    let meta = fs::symlink_metadata(path).map_err(|_| PassthroughSourceError::Unreadable)?;
    if !meta.is_file() {
        return Err(PassthroughSourceError::Unreadable);
    }
    let file = File::open(path).map_err(|_| PassthroughSourceError::Unreadable)?;
    let opened = file
        .metadata()
        .map_err(|_| PassthroughSourceError::Unreadable)?;
    if !opened.is_file() {
        return Err(PassthroughSourceError::Unreadable);
    }
    let mut buf = Vec::new();
    file.take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|_| PassthroughSourceError::Unreadable)?;
    Ok(buf)
}

/// pipeline を作れなかったときの失敗の種類。値は持たない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineFailure {
    /// シェーダーの作成が拒まれた。
    ShaderModule,
    /// pipeline の作成が拒まれた。
    Pipeline,
    /// 下位の口を取り出せなかった。
    HalUnavailable,
}

impl PipelineFailure {
    /// 固定の名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::ShaderModule => "shader-module",
            Self::Pipeline => "pipeline",
            Self::HalUnavailable => "hal-unavailable",
        }
    }
}

/// pipeline を作れたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineOutcome {
    /// 作れた。
    Created,
    /// 作れなかった。
    NotCreated(PipelineFailure),
}

/// 渡せたかを問う項目。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassthroughItem {
    /// function constant の組。
    FunctionConstants,
    /// threadgroup のメモリ長。
    ThreadgroupMemory,
    /// 数学モード。
    MathMode,
    /// 関数の精度。
    FunctionPrecision,
}

impl PassthroughItem {
    /// 4 項目を固定の順に並べたもの。
    pub const ALL: [PassthroughItem; 4] = [
        Self::FunctionConstants,
        Self::ThreadgroupMemory,
        Self::MathMode,
        Self::FunctionPrecision,
    ];

    /// 固定の名前。
    pub fn name(self) -> &'static str {
        match self {
            Self::FunctionConstants => "function-constants",
            Self::ThreadgroupMemory => "threadgroup-memory",
            Self::MathMode => "math-mode",
            Self::FunctionPrecision => "function-precision",
        }
    }

    fn slot(self) -> usize {
        match self {
            Self::FunctionConstants => 0,
            Self::ThreadgroupMemory => 1,
            Self::MathMode => 2,
            Self::FunctionPrecision => 3,
        }
    }
}

/// 項目が渡せたか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemDelivery {
    /// 渡せた。
    Passed,
    /// 渡せなかった。
    NotPassed,
}

/// pipeline の作成の結果と、項目ごとの渡せた・渡せなかった。値は名前と列挙値だけを持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipelineReport {
    arm: PassthroughArm,
    outcome: PipelineOutcome,
    items: [ItemDelivery; 4],
}

impl PipelineReport {
    /// 4 項目とも渡せなかったものとして作る。
    pub fn new(arm: PassthroughArm, outcome: PipelineOutcome) -> Self {
        Self {
            arm,
            outcome,
            items: [ItemDelivery::NotPassed; 4],
        }
    }

    /// 項目の結果を置き換えた値を返す。
    pub fn with_item(mut self, item: PassthroughItem, delivery: ItemDelivery) -> Self {
        self.items[item.slot()] = delivery;
        self
    }

    /// 腕。
    pub fn arm(&self) -> PassthroughArm {
        self.arm
    }

    /// pipeline の作成の結果。
    pub fn outcome(&self) -> PipelineOutcome {
        self.outcome
    }

    /// 項目の結果。
    pub fn item(&self, item: PassthroughItem) -> ItemDelivery {
        self.items[item.slot()]
    }

    /// 渡せた項目を固定の順で返す。
    pub fn passed_items(&self) -> Vec<PassthroughItem> {
        self.collect(ItemDelivery::Passed)
    }

    /// 渡せなかった項目を固定の順で返す。
    pub fn not_passed_items(&self) -> Vec<PassthroughItem> {
        self.collect(ItemDelivery::NotPassed)
    }

    fn collect(&self, want: ItemDelivery) -> Vec<PassthroughItem> {
        PassthroughItem::ALL
            .into_iter()
            .filter(|i| self.item(*i) == want)
            .collect()
    }
}

fn join_names(items: &[PassthroughItem]) -> String {
    if items.is_empty() {
        return "none".to_owned();
    }
    items.iter().map(|i| i.name()).collect::<Vec<_>>().join(",")
}

impl fmt::Display for PipelineReport {
    /// 例: `arm=g4 pipeline=created passed=function-constants not-passed=math-mode`。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.outcome {
            PipelineOutcome::Created => write!(f, "arm={} pipeline=created", self.arm.name())?,
            PipelineOutcome::NotCreated(why) => write!(
                f,
                "arm={} pipeline=not-created({})",
                self.arm.name(),
                why.name()
            )?,
        }
        write!(
            f,
            " passed={} not-passed={}",
            join_names(&self.passed_items()),
            join_names(&self.not_passed_items())
        )
    }
}
