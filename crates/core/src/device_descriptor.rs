//! device の記述子の型と、記述子の値の検査（TASK-1422 のポインタ）。
//!
//! `DeviceDescriptor` は、device で使う機能・上限の申告、実験機能の承諾、確保の方針のヒント、呼び出しの記録の指定、
//! device のメモリを追い出してよいという指定を 1 つにまとめる。`DeviceRequest`（背後実装・プロファイル・所有形態）とは別の型で、既定値は、申告なし・承諾なし・
//! `MemoryHints::Performance`・`Trace::Off`・追い出してよいとは頼まない。
//!
//! 背後実装は、下位の資源を作る前に `check_values` を呼び、値の誤りを `ContractError::InvalidArgument` で返す。
//! 通ったら、adapter の能力の問合せを渡して `check_requirements` を呼び、申告が満たされないときは device を返さない。
//! 実験機能を要る操作は、下位の API を呼ぶ前に `check_experimental_use` を通す。
//! feature の条件なしで公開される。

use crate::capability::{Capabilities, CapabilityLevel, FeatureId};
use crate::capability_requirement::{Requirement, check_requirements};
use crate::error::ContractError;
use crate::limit_value::{
    LimitValue, XLIMIT_MIN_INTERSECTION_FUNCTION_BUFFER_ALIGNMENT,
    XLIMIT_MIN_INTERSECTION_FUNCTION_STRIDE_ALIGNMENT, XLIMIT_MIN_MAP_OFFSET_ALIGNMENT,
    XLIMIT_MIN_TEXTURE_TO_BUFFER_COPY_ALIGNMENT, XLIMIT_SUBGROUP_MIN_SIZE,
};
use crate::memory::PAGEABLE_DEVICE_MEMORY;
use crate::value_key::{
    LIMIT_MIN_STORAGE_BUFFER_OFFSET_ALIGNMENT, LIMIT_MIN_UNIFORM_BUFFER_OFFSET_ALIGNMENT, ValueKey,
};
use std::path::PathBuf;

/// 実験機能の鍵の接頭辞。
const EXPERIMENTAL_PREFIX: &str = "feature:EXPERIMENTAL_";

/// 小さいほど能力が高い上限の鍵。ほかの鍵は、大きいほど能力が高いとして比べる。
const SMALLER_IS_BETTER: [ValueKey; 6] = [
    LIMIT_MIN_UNIFORM_BUFFER_OFFSET_ALIGNMENT,
    LIMIT_MIN_STORAGE_BUFFER_OFFSET_ALIGNMENT,
    XLIMIT_MIN_TEXTURE_TO_BUFFER_COPY_ALIGNMENT,
    XLIMIT_MIN_INTERSECTION_FUNCTION_BUFFER_ALIGNMENT,
    XLIMIT_MIN_INTERSECTION_FUNCTION_STRIDE_ALIGNMENT,
    XLIMIT_MIN_MAP_OFFSET_ALIGNMENT,
];

/// device を作るときに渡す記述子。
///
/// 外の crate は `DeviceDescriptor::default()` から欄を書き換えて作る。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_requirement::Requirement;
/// use fandhe_silicon_core::device_descriptor::{DeviceDescriptor, MemoryHints, Trace};
/// use fandhe_silicon_core::feature_key::FEATURE_TIMESTAMP_QUERY;
///
/// let mut desc = DeviceDescriptor::default();
/// assert!(desc.required_features.is_empty());
/// assert!(desc.required_limits.is_empty());
/// assert!(!desc.experimental_features.is_enabled());
/// assert_eq!(desc.memory_hints, MemoryHints::Performance);
/// assert_eq!(desc.trace, Trace::Off);
/// assert!(!desc.pageable_device_memory);
///
/// desc.required_features.push(Requirement {
///     feature: FEATURE_TIMESTAMP_QUERY,
///     required: CapabilityLevel::S1,
/// });
/// assert_eq!(desc.check_values(), Ok(()));
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::device_descriptor::DeviceDescriptor;
/// let _ = DeviceDescriptor {
///     required_features: Vec::new(),
///     ..DeviceDescriptor::default()
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct DeviceDescriptor {
    /// 必要な機能の申告。機能と要る段階（`S1`〜`S6`）の組を、照らす順に並べる。既定は空。
    pub required_features: Vec<Requirement>,
    /// 必要な上限の申告。上限の鍵と要る値の組を、照らす順に並べる。既定は空。
    pub required_limits: Vec<(ValueKey, RequiredLimitValue)>,
    /// 実験機能の承諾。既定は承諾なし。
    pub experimental_features: ExperimentalFeatures,
    /// 確保の方針のヒント。既定は `Performance`。
    pub memory_hints: MemoryHints,
    /// 呼び出しの記録。既定は `Off`。
    pub trace: Trace,
    /// device のメモリを追い出してよいと頼むか。既定は `false`（頼まない）。
    ///
    /// `true` なら、`check_requirements` が `PAGEABLE_DEVICE_MEMORY` を能力の問合せに当てる。
    /// この鍵を `required_features` に入れても、この欄は変わらない。
    pub pageable_device_memory: bool,
}

impl DeviceDescriptor {
    /// 記述子の値の誤りを照らす。能力の問合せは見ない。
    ///
    /// 次の順で照らし、最初の誤りを返す。
    /// 1. 承諾なしで、実験機能（`feature:EXPERIMENTAL_` で始まる鍵）を申告している
    /// 2. 要る段階が `S0`・`Unsupported` の申告がある
    /// 3. `MemoryHints::Manual` の範囲が、下限 0 か、下限が上限より大きい
    ///
    /// ```
    /// use fandhe_silicon_core::device_descriptor::{DeviceDescriptor, MemoryHints};
    /// use fandhe_silicon_core::error::ContractError;
    ///
    /// let mut desc = DeviceDescriptor::default();
    /// desc.memory_hints = MemoryHints::Manual { min_block_bytes: 2, max_block_bytes: 1 };
    /// assert!(matches!(desc.check_values(), Err(ContractError::InvalidArgument(_))));
    /// ```
    ///
    /// # Errors
    ///
    /// 誤りがあれば `ContractError::InvalidArgument`。
    pub fn check_values(&self) -> Result<(), ContractError> {
        check_experimental_use(self.experimental_features, &self.required_features)?;
        if let Some(bad) = self.required_features.iter().find(|r| match r.required {
            CapabilityLevel::S0 | CapabilityLevel::Unsupported => true,
            CapabilityLevel::S1
            | CapabilityLevel::S2
            | CapabilityLevel::S3
            | CapabilityLevel::S4
            | CapabilityLevel::S5
            | CapabilityLevel::S6 => false,
        }) {
            return Err(ContractError::InvalidArgument(format!(
                "required feature level must be S1 to S6: feature={}",
                bad.feature.0
            )));
        }
        if let MemoryHints::Manual {
            min_block_bytes,
            max_block_bytes,
        } = self.memory_hints
            && (min_block_bytes == 0 || min_block_bytes > max_block_bytes)
        {
            return Err(ContractError::InvalidArgument(format!(
                "memory hint block range must satisfy 0 < min <= max: min={min_block_bytes}, max={max_block_bytes}"
            )));
        }
        Ok(())
    }

    /// 申告を能力の問合せに当て、満たさない最初の 1 件を返す。`check_values` を通った記述子に使う。
    ///
    /// 機能の申告を並びの順に `query` で照らし、全部が満たされた後に、上限の申告を並びの順に `query_value` で照らす。
    /// 最後に、`pageable_device_memory` が `true` なら `PAGEABLE_DEVICE_MEMORY` を `S2` として `query` で照らす。`false` なら問い合わせない。
    /// 申告は、問合せの値も `limits()` の値も変えない。
    ///
    /// 上限の照らし方:
    /// - 段階が `S1`〜`S6` で値を持つときだけ比べる。値が得られない上限は満たさない（`actual` は `None`）
    /// - 整列の最小の 5 つの鍵は、申告の値が adapter の値以上なら満たす。ほかの鍵は、申告の値が adapter の値以下なら満たす
    /// - `LimitValue::Unlimited` は、どの申告も満たす
    /// - 幅と高さの組は、幅・高さの順に照らす
    /// - 同じ鍵が 2 度あれば、どちらも照らす
    ///
    /// ```
    /// use fandhe_silicon_core::capability::{
    ///     Capabilities, CapabilityEvidence, CapabilityLevel, FeatureId, LimitsTable,
    /// };
    /// use fandhe_silicon_core::device_descriptor::{DeviceDescriptor, RequiredLimitValue};
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery};
    /// use fandhe_silicon_core::value_key::{LIMIT_MAX_BIND_GROUPS, ValueKey};
    ///
    /// static LIMITS: LimitsTable = LimitsTable {
    ///     max_buffer_bytes: 0,
    ///     max_dispatch_dims: [0, 0, 0],
    ///     max_texture_size: 0,
    /// };
    /// struct Adapter;
    /// impl Capabilities for Adapter {
    ///     fn query(&self, _: FeatureId) -> CapabilityLevel {
    ///         CapabilityLevel::S2
    ///     }
    ///     fn limits(&self) -> &LimitsTable {
    ///         &LIMITS
    ///     }
    ///     fn query_value(&self, _: ValueKey) -> LimitValueQuery {
    ///         LimitValueQuery::with_value(
    ///             CapabilityLevel::S2,
    ///             Some(CapabilityEvidence::RuntimeApi),
    ///             LimitValue::Integer(4),
    ///         )
    ///         .unwrap()
    ///     }
    /// }
    ///
    /// let mut desc = DeviceDescriptor::default();
    /// desc.required_limits.push((LIMIT_MAX_BIND_GROUPS, RequiredLimitValue::Integer(4)));
    /// assert_eq!(desc.check_requirements(&Adapter), Ok(()));
    /// desc.required_limits.push((LIMIT_MAX_BIND_GROUPS, RequiredLimitValue::Integer(5)));
    /// assert_eq!(
    ///     desc.check_requirements(&Adapter),
    ///     Err(ContractError::LimitInsufficient {
    ///         limit: LIMIT_MAX_BIND_GROUPS,
    ///         required: 5,
    ///         actual: Some(4),
    ///     })
    /// );
    /// ```
    ///
    /// # Errors
    ///
    /// - 満たさない機能があれば `ContractError::CapabilityInsufficient`
    /// - `pageable_device_memory` が `true` で、`PAGEABLE_DEVICE_MEMORY` が `S2` に届かなければ `ContractError::CapabilityInsufficient`
    /// - 満たさない上限があれば `ContractError::LimitInsufficient`
    /// - 上限の申告の値の形が adapter の値の形と違うとき、adapter の値が小数のとき、
    ///   `xlimit:subgroup_min_size` を申告したときは `ContractError::InvalidArgument`
    pub fn check_requirements<C: Capabilities + ?Sized>(
        &self,
        caps: &C,
    ) -> Result<(), ContractError> {
        check_requirements(caps, &self.required_features)?;
        for (limit, required) in &self.required_limits {
            check_limit(caps, *limit, *required)?;
        }
        if self.pageable_device_memory {
            check_requirements(
                caps,
                &[Requirement {
                    feature: PAGEABLE_DEVICE_MEMORY,
                    required: CapabilityLevel::S2,
                }],
            )?;
        }
        Ok(())
    }
}

/// 上限の申告 1 件を adapter の値に当てる。
fn check_limit<C: Capabilities + ?Sized>(
    caps: &C,
    limit: ValueKey,
    required: RequiredLimitValue,
) -> Result<(), ContractError> {
    if limit == XLIMIT_SUBGROUP_MIN_SIZE {
        return Err(ContractError::InvalidArgument(format!(
            "limit cannot be required: limit={}",
            limit.0
        )));
    }
    let query = caps.query_value(limit);
    let actual = match query.level() {
        CapabilityLevel::S0 | CapabilityLevel::Unsupported => None,
        CapabilityLevel::S1
        | CapabilityLevel::S2
        | CapabilityLevel::S3
        | CapabilityLevel::S4
        | CapabilityLevel::S5
        | CapabilityLevel::S6 => query.value(),
    };
    match (required, actual) {
        (RequiredLimitValue::Integer(r), None) => Err(limit_insufficient(limit, r, None)),
        (RequiredLimitValue::Extent { width, .. }, None) => {
            Err(limit_insufficient(limit, u64::from(width), None))
        }
        (_, Some(LimitValue::Unlimited)) => Ok(()),
        (RequiredLimitValue::Integer(r), Some(LimitValue::Integer(a))) => {
            check_component(limit, r, a)
        }
        (
            RequiredLimitValue::Extent { width, height },
            Some(LimitValue::Extent {
                width: actual_width,
                height: actual_height,
            }),
        ) => {
            check_component(limit, u64::from(width), u64::from(actual_width))?;
            check_component(limit, u64::from(height), u64::from(actual_height))
        }
        (_, Some(LimitValue::Float(_) | LimitValue::ArrayLayout(_)))
        | (RequiredLimitValue::Integer(_), Some(LimitValue::Extent { .. }))
        | (RequiredLimitValue::Extent { .. }, Some(LimitValue::Integer(_))) => {
            Err(ContractError::InvalidArgument(format!(
                "required limit value has a different shape: limit={}",
                limit.0
            )))
        }
    }
}

/// 成分 1 つを、鍵の向きで比べる。
fn check_component(limit: ValueKey, required: u64, actual: u64) -> Result<(), ContractError> {
    let met = if SMALLER_IS_BETTER.contains(&limit) {
        required >= actual
    } else {
        required <= actual
    };
    if met {
        Ok(())
    } else {
        Err(limit_insufficient(limit, required, Some(actual)))
    }
}

fn limit_insufficient(limit: ValueKey, required: u64, actual: Option<u64>) -> ContractError {
    ContractError::LimitInsufficient {
        limit,
        required,
        actual,
    }
}

/// 上限の申告の値。小数の値は持たない。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::device_descriptor::RequiredLimitValue;
/// fn f(v: RequiredLimitValue) -> u64 {
///     match v {
///         RequiredLimitValue::Integer(n) => n,
///         RequiredLimitValue::Extent { width, .. } => u64::from(width),
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RequiredLimitValue {
    /// 整数の値。
    Integer(u64),
    /// 幅と高さの組。
    Extent {
        /// 幅。
        width: u32,
        /// 高さ。
        height: u32,
    },
}

/// 実験機能を使うことの承諾。既定は承諾なし。
///
/// 全体で 1 つの承諾で、機能ごとには分けない。承諾は、能力の問合せの値も、安全のための検査も変えない。
///
/// ```
/// use fandhe_silicon_core::device_descriptor::ExperimentalFeatures;
/// assert_eq!(ExperimentalFeatures::default(), ExperimentalFeatures::disabled());
/// assert!(ExperimentalFeatures::enabled().is_enabled());
/// ```
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::device_descriptor::ExperimentalFeatures;
/// let _ = ExperimentalFeatures { enabled: true };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExperimentalFeatures {
    enabled: bool,
}

impl ExperimentalFeatures {
    /// 承諾なし。
    #[must_use]
    pub const fn disabled() -> Self {
        Self { enabled: false }
    }

    /// 承諾あり。
    #[must_use]
    pub const fn enabled() -> Self {
        Self { enabled: true }
    }

    /// 承諾しているか。
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        self.enabled
    }
}

/// 確保の方針のヒント。どの値でも、確保の成否の条件・ゼロ化・範囲の検査は変わらない。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::device_descriptor::MemoryHints;
/// fn f(v: MemoryHints) {
///     match v {
///         MemoryHints::Performance | MemoryHints::MemoryUsage | MemoryHints::Manual { .. } => {}
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum MemoryHints {
    /// 解放済みのバッファの再利用を優先する。
    #[default]
    Performance,
    /// 解放済みのメモリの保持を少なくする。
    MemoryUsage,
    /// 確保に使うブロックの大きさの範囲を指定する。
    Manual {
        /// 下限（バイト。この値を含む）。
        min_block_bytes: u64,
        /// 上限（バイト。この値を含む）。
        max_block_bytes: u64,
    },
}

/// 呼び出しの記録の指定。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::device_descriptor::Trace;
/// fn f(v: Trace) {
///     match v {
///         Trace::Off | Trace::Directory(_) => {}
///     }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Trace {
    /// 記録しない。
    #[default]
    Off,
    /// 指定のディレクトリの中に記録のファイルを作る。ディレクトリは作らない。
    Directory(PathBuf),
}

/// `feature` が実験機能の鍵（`feature:EXPERIMENTAL_` で始まる鍵）か。
///
/// ```
/// use fandhe_silicon_core::device_descriptor::is_experimental_feature;
/// use fandhe_silicon_core::feature_key::{FEATURE_EXPERIMENTAL_RAY_QUERY, FEATURE_TIMESTAMP_QUERY};
/// assert!(is_experimental_feature(FEATURE_EXPERIMENTAL_RAY_QUERY));
/// assert!(!is_experimental_feature(FEATURE_TIMESTAMP_QUERY));
/// ```
#[must_use]
pub fn is_experimental_feature(feature: FeatureId) -> bool {
    feature.0.starts_with(EXPERIMENTAL_PREFIX)
}

/// 操作の要求の列に、承諾の要る実験機能があるかを照らす。能力の問合せは見ない。
///
/// 承諾があるとき、または実験機能の要求が無いときは `Ok(())`。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_requirement::Requirement;
/// use fandhe_silicon_core::device_descriptor::{ExperimentalFeatures, check_experimental_use};
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::feature_key::FEATURE_EXPERIMENTAL_RAY_QUERY;
///
/// let needs = [Requirement {
///     feature: FEATURE_EXPERIMENTAL_RAY_QUERY,
///     required: CapabilityLevel::S1,
/// }];
/// assert!(matches!(
///     check_experimental_use(ExperimentalFeatures::disabled(), &needs),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// assert_eq!(check_experimental_use(ExperimentalFeatures::enabled(), &needs), Ok(()));
/// ```
///
/// # Errors
///
/// 承諾なしで実験機能の要求があれば、最初のその要求の鍵を載せた `ContractError::InvalidArgument`。
pub fn check_experimental_use(
    consent: ExperimentalFeatures,
    requirements: &[Requirement],
) -> Result<(), ContractError> {
    if consent.is_enabled() {
        return Ok(());
    }
    match requirements
        .iter()
        .find(|r| is_experimental_feature(r.feature))
    {
        Some(r) => Err(ContractError::InvalidArgument(format!(
            "experimental feature requires consent: feature={}",
            r.feature.0
        ))),
        None => Ok(()),
    }
}
