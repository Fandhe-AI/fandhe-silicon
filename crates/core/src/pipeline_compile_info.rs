//! パイプラインのコンパイル結果の情報の値の型と、能力の問合せの鍵（TASK-1688）。
//!
//! 外部依存を持たず、feature の条件なしで公開する。取得の口は
//! [`ComputeOps::pipeline_compile_info`](crate::execution::ComputeOps::pipeline_compile_info) と
//! [`ComputeOps::pipeline_occupancy`](crate::execution::ComputeOps::pipeline_occupancy)。
//! 鍵があることは、その項目を返せることを意味しない。値は問合せの結果で決まる。

use crate::capability::FeatureId;

/// コンパイル結果の情報を返す操作があるかを問う鍵。
pub const PIPELINE_COMPILE_INFO: FeatureId = FeatureId("cap:PIPELINE_COMPILE_INFO");

/// 実行単位ごとのスレッドあたりのレジスタ数を返せるかを問う鍵。
pub const PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD: FeatureId =
    FeatureId("cap:PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD");

/// 名前つきの統計を返せるかを問う鍵。
pub const PIPELINE_COMPILE_INFO_STATISTICS: FeatureId =
    FeatureId("cap:PIPELINE_COMPILE_INFO_STATISTICS");

/// 内部表現を返せるかを問う鍵。
pub const PIPELINE_COMPILE_INFO_REPRESENTATIONS: FeatureId =
    FeatureId("cap:PIPELINE_COMPILE_INFO_REPRESENTATIONS");

/// occupancy を返す操作があるかを問う鍵。
pub const PIPELINE_OCCUPANCY: FeatureId = FeatureId("cap:PIPELINE_OCCUPANCY");

/// このモジュールの鍵の一覧。順は定義の順。
pub const PIPELINE_COMPILE_INFO_KEYS: &[FeatureId] = &[
    PIPELINE_COMPILE_INFO,
    PIPELINE_COMPILE_INFO_REGISTERS_PER_THREAD,
    PIPELINE_COMPILE_INFO_STATISTICS,
    PIPELINE_COMPILE_INFO_REPRESENTATIONS,
    PIPELINE_OCCUPANCY,
];

/// パイプライン 1 つのコンパイル結果の情報。実行単位ごとの一覧を持つ。
///
/// ```
/// use fandhe_silicon_core::pipeline_compile_info::{PipelineCompileInfo, PipelineExecutableInfo};
/// let info = PipelineCompileInfo::new(vec![PipelineExecutableInfo::new("main", "")]);
/// assert_eq!(info.executables.len(), 1);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PipelineCompileInfo {
    /// 実行単位ごとの情報。
    pub executables: Vec<PipelineExecutableInfo>,
}

impl PipelineCompileInfo {
    /// 実行単位の一覧をそのまま持つ値を作る。
    pub fn new(executables: Vec<PipelineExecutableInfo>) -> Self {
        Self { executables }
    }
}

/// 実行単位 1 つの情報。
///
/// 取れない項目は `None`、取れたが 0 件の項目は `Some` の空の一覧で表し、両者は等しくない。
///
/// ```
/// use fandhe_silicon_core::pipeline_compile_info::PipelineExecutableInfo;
/// let e = PipelineExecutableInfo::new("main", "d");
/// assert_eq!(e.statistics, None);
/// assert_ne!(e.clone().with_statistics(Vec::new()), e);
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::pipeline_compile_info::PipelineExecutableInfo;
/// let _ = PipelineExecutableInfo {
///     name: String::new(),
///     description: String::new(),
///     registers_per_thread: None,
///     statistics: None,
///     representations: None,
/// };
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct PipelineExecutableInfo {
    /// 実行単位の名前。
    pub name: String,
    /// 実行単位の説明。
    pub description: String,
    /// スレッドあたりのレジスタ数。取れないときは `None`。
    pub registers_per_thread: Option<u32>,
    /// 名前つきの統計。取れないときは `None`、取れたが 0 件のときは `Some` の空の一覧。
    pub statistics: Option<Vec<CompileStatistic>>,
    /// 内部表現。取れないときは `None`、取れたが 0 件のときは `Some` の空の一覧。
    pub representations: Option<Vec<InternalRepresentation>>,
}

impl PipelineExecutableInfo {
    /// 名前と説明だけを持つ値を作る。3 つの任意の項目は `None`。
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            registers_per_thread: None,
            statistics: None,
            representations: None,
        }
    }

    /// スレッドあたりのレジスタ数を持たせる。
    #[must_use]
    pub fn with_registers_per_thread(mut self, n: u32) -> Self {
        self.registers_per_thread = Some(n);
        self
    }

    /// 統計を持たせる。空の一覧を渡すと `Some` の空の一覧になり、`None` と区別される。
    #[must_use]
    pub fn with_statistics(mut self, s: Vec<CompileStatistic>) -> Self {
        self.statistics = Some(s);
        self
    }

    /// 内部表現を持たせる。空の一覧を渡すと `Some` の空の一覧になり、`None` と区別される。
    #[must_use]
    pub fn with_representations(mut self, r: Vec<InternalRepresentation>) -> Self {
        self.representations = Some(r);
        self
    }
}

/// 名前つきの統計 1 件。
///
/// ```
/// use fandhe_silicon_core::pipeline_compile_info::{CompileStatistic, CompileStatisticValue};
/// let s = CompileStatistic::new("n", "", CompileStatisticValue::U64(3));
/// assert_eq!(s.value, CompileStatisticValue::U64(3));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CompileStatistic {
    /// 統計の名前。
    pub name: String,
    /// 統計の説明。
    pub description: String,
    /// 統計の値。
    pub value: CompileStatisticValue,
}

impl CompileStatistic {
    /// 値をそのまま持つ統計を作る。
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        value: CompileStatisticValue,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            value,
        }
    }
}

/// 統計の値。同じ variant で同じ値のときだけ等しい。
///
/// ```
/// use fandhe_silicon_core::pipeline_compile_info::CompileStatisticValue;
/// assert_ne!(CompileStatisticValue::I64(1), CompileStatisticValue::U64(1));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum CompileStatisticValue {
    /// 真偽値。
    Bool(bool),
    /// 符号つき整数。
    I64(i64),
    /// 符号なし整数。
    U64(u64),
    /// 浮動小数。
    F64(f64),
}

/// 内部表現 1 件。
///
/// ```
/// use fandhe_silicon_core::pipeline_compile_info::InternalRepresentation;
/// let r = InternalRepresentation::new("ir", "", true, b"x".to_vec());
/// assert!(r.is_text);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct InternalRepresentation {
    /// 内部表現の名前。
    pub name: String,
    /// 内部表現の説明。
    pub description: String,
    /// `data` が文字列として読めるときは `true`。
    pub is_text: bool,
    /// 内部表現の中身。
    pub data: Vec<u8>,
}

impl InternalRepresentation {
    /// 値をそのまま持つ内部表現を作る。
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        is_text: bool,
        data: Vec<u8>,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            is_text,
            data,
        }
    }
}
