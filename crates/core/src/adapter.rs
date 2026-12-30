//! adapter の選択の型（`AdapterOptions`・`PowerPreference`・`NoSurface`）と、
//! adapter の情報の型（`AdapterInfo`・`DeviceType`・`FeatureLevel`・`FeatureLevelSupport`・`InfoValue`・`UnavailableReason`）を持つ。
//! どの型も値を持つだけで、adapter を探す・読む動きは持たない（TASK-1408）。
//! 読めた材料から `DeviceType` を決める関数もここが持つ。
//! 背後実装の種類と段階から対応の有無を答える関数もここが持つ。
//! adapter が無いときの失敗を作る関数と、消費済みの印（`AdapterConsumption`・`ConsumptionAttempt`）もここが持つ。
//! adapter の LUID の型（`AdapterLuid`）もここが持つ。

use core::sync::atomic::{AtomicBool, Ordering};

use crate::capability::BackendKind;
use crate::error::{ContractError, UnsupportedReason};

/// adapter の LUID（8 バイト）。2 つの値が等しいかの比較にだけ使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct AdapterLuid([u8; 8]);

impl AdapterLuid {
    /// 背後実装が値を作る。safe なので誰でも呼べる。この crate は値を検査しない。
    #[doc(hidden)]
    pub fn __backend_new(bytes: [u8; 8]) -> Self {
        Self(bytes)
    }
}

/// 電力の好み。`None` は好みなし。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum PowerPreference {
    /// 好みなし（既定）。
    #[default]
    None,
    /// 低電力を好む。
    LowPower,
    /// 高性能を好む。
    HighPerformance,
}

/// 値を作れない型。表示先を持たない選択の型の引数に当てる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoSurface {}

/// adapter の選択の条件。表示先の型 `S` は型の引数で受け、既定は値を作れない `NoSurface`。
///
/// 外の crate は構造体の式では作れない。`default()` の後に欄へ代入して組み立てる。
///
/// ```
/// use fandhe_silicon_core::adapter::{AdapterOptions, FeatureLevel, NoSurface, PowerPreference};
///
/// let mut options = AdapterOptions::<NoSurface>::default();
/// assert_eq!(options.power_preference, PowerPreference::None);
/// assert!(!options.force_fallback_adapter);
/// assert!(options.compatible_surface.is_none());
/// assert_eq!(options.feature_level, FeatureLevel::Core);
/// options.power_preference = PowerPreference::HighPerformance;
/// options.force_fallback_adapter = true;
/// assert_eq!(options.power_preference, PowerPreference::HighPerformance);
/// assert!(options.force_fallback_adapter);
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::adapter::{AdapterOptions, FeatureLevel, NoSurface, PowerPreference};
///
/// let _options: AdapterOptions<NoSurface> = AdapterOptions {
///     power_preference: PowerPreference::None,
///     force_fallback_adapter: false,
///     compatible_surface: None,
///     feature_level: FeatureLevel::Core,
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AdapterOptions<S = NoSurface> {
    /// 電力の好み。既定は `PowerPreference::None`。
    pub power_preference: PowerPreference,
    /// 代わりの adapter を強いるか。既定は `false`。
    pub force_fallback_adapter: bool,
    /// 合わせる表示先。既定は `None`。
    pub compatible_surface: Option<S>,
    /// 求める機能の段階。既定は `FeatureLevel::Core`。
    pub feature_level: FeatureLevel,
}

// `S: Default` を求めないため、derive にせず手で書く。
impl<S> Default for AdapterOptions<S> {
    fn default() -> Self {
        Self {
            power_preference: PowerPreference::None,
            force_fallback_adapter: false,
            compatible_surface: Option::None,
            feature_level: FeatureLevel::Core,
        }
    }
}

/// adapter の種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DeviceType {
    /// ほかのどれでもない。
    Other,
    /// 統合 GPU。
    IntegratedGpu,
    /// 単体 GPU。
    DiscreteGpu,
    /// 仮想 GPU。
    VirtualGpu,
    /// CPU。
    Cpu,
}

impl DeviceType {
    /// 統合メモリかどうかの値から種別を決める。
    ///
    /// `Some(true)` は `IntegratedGpu`、`Some(false)` は `DiscreteGpu`、`None` は `Other` を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::adapter::DeviceType;
    ///
    /// assert_eq!(DeviceType::from_unified_memory(Some(true)), DeviceType::IntegratedGpu);
    /// assert_eq!(DeviceType::from_unified_memory(Some(false)), DeviceType::DiscreteGpu);
    /// assert_eq!(DeviceType::from_unified_memory(None), DeviceType::Other);
    /// ```
    #[must_use]
    pub const fn from_unified_memory(unified: Option<bool>) -> Self {
        match unified {
            Some(true) => Self::IntegratedGpu,
            Some(false) => Self::DiscreteGpu,
            None => Self::Other,
        }
    }

    /// 物理 device の種別の数から種別を決める。
    ///
    /// 1 は `IntegratedGpu`、2 は `DiscreteGpu`、3 は `VirtualGpu`、4 は `Cpu` を返す。
    /// ほかの値は `Other` を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::adapter::DeviceType;
    ///
    /// assert_eq!(DeviceType::from_physical_device_type(2), DeviceType::DiscreteGpu);
    /// assert_eq!(DeviceType::from_physical_device_type(0), DeviceType::Other);
    /// ```
    #[must_use]
    pub const fn from_physical_device_type(raw: i32) -> Self {
        match raw {
            1 => Self::IntegratedGpu,
            2 => Self::DiscreteGpu,
            3 => Self::VirtualGpu,
            4 => Self::Cpu,
            _ => Self::Other,
        }
    }

    /// 統合かどうかの数の読み出しの結果から種別を決める。
    ///
    /// `op` は失敗した呼び出しの名前、`read` の `Err` はその説明。`Ok(1)` は `IntegratedGpu`、
    /// `Ok(0)` は `DiscreteGpu` を返す。
    ///
    /// # Errors
    ///
    /// 0・1 のほかの値と読み出しの失敗は `DeviceUnavailable`。
    /// 文字列は、ほかの値では `<op>: unexpected value`、失敗では `<op>: <Err の文字列>`。
    ///
    /// ```
    /// use fandhe_silicon_core::adapter::DeviceType;
    /// use fandhe_silicon_core::error::ContractError;
    ///
    /// let found = DeviceType::from_integrated_attribute("read_attribute", Ok(1));
    /// assert!(matches!(found, Ok(DeviceType::IntegratedGpu)));
    ///
    /// let failed = DeviceType::from_integrated_attribute("read_attribute", Err("code 3".to_string()));
    /// let Err(ContractError::DeviceUnavailable(s)) = failed else {
    ///     panic!("DeviceUnavailable ではない");
    /// };
    /// assert_eq!(s, "read_attribute: code 3");
    /// ```
    pub fn from_integrated_attribute(
        op: &'static str,
        read: Result<i32, String>,
    ) -> Result<Self, ContractError> {
        match read {
            Ok(1) => Ok(Self::IntegratedGpu),
            Ok(0) => Ok(Self::DiscreteGpu),
            Ok(_) => Err(ContractError::DeviceUnavailable(format!(
                "{op}: unexpected value"
            ))),
            Err(detail) => Err(ContractError::DeviceUnavailable(format!("{op}: {detail}"))),
        }
    }
}

/// 機能の段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum FeatureLevel {
    /// 基本の段階（既定）。
    #[default]
    Core,
    /// 互換の段階。
    Compatibility,
}

/// ある段階への対応の有無。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum FeatureLevelSupport {
    /// 対応する。
    Supported,
    /// 対応しない。理由を持つ。
    Unsupported(UnsupportedReason),
}

/// 背後実装の種類 `backend` の device が段階 `level` に対応するかを返す。device には触れない。
///
/// `Metal`・`Vulkan`・`Cuda` は `Core` に対応し、`Compatibility` の理由は `backend` が `Gl` の
/// `RequiresBackend`。`Dx12Compute`・`Gl` はどちらの段階も理由が `NotSupported`。
///
/// ```
/// use fandhe_silicon_core::adapter::{FeatureLevel, FeatureLevelSupport, feature_level_support};
/// use fandhe_silicon_core::capability::BackendKind;
///
/// let core = feature_level_support(BackendKind::Metal, FeatureLevel::Core);
/// assert_eq!(core, FeatureLevelSupport::Supported);
/// ```
#[must_use]
pub const fn feature_level_support(
    backend: BackendKind,
    level: FeatureLevel,
) -> FeatureLevelSupport {
    match (backend, level) {
        (BackendKind::Metal | BackendKind::Vulkan | BackendKind::Cuda, FeatureLevel::Core) => {
            FeatureLevelSupport::Supported
        }
        (
            BackendKind::Metal | BackendKind::Vulkan | BackendKind::Cuda,
            FeatureLevel::Compatibility,
        ) => FeatureLevelSupport::Unsupported(UnsupportedReason::RequiresBackend {
            backend: BackendKind::Gl,
        }),
        (BackendKind::Dx12Compute | BackendKind::Gl, _) => {
            FeatureLevelSupport::Unsupported(UnsupportedReason::NotSupported)
        }
    }
}

/// 情報の値が無い理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UnavailableReason {
    /// 取る手段が無い。
    NoSource,
    /// 出さない。
    NotExposed,
}

/// adapter の情報の 1 つの欄の値。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InfoValue<T> {
    /// 値がある。
    Known(T),
    /// 取る手段が無い、または出さない。
    Unavailable(UnavailableReason),
    /// 取ろうとして失敗した。
    ReadFailed {
        /// 失敗した操作の名前。
        op: &'static str,
        /// 失敗の詳細。
        detail: String,
    },
}

/// adapter の情報。
///
/// 外の crate は構造体の式では作れない。`AdapterInfo::new` の後に欄へ代入して組み立てる。
///
/// ```
/// use fandhe_silicon_core::adapter::{AdapterInfo, DeviceType, InfoValue, UnavailableReason};
/// use fandhe_silicon_core::capability::BackendKind;
///
/// let mut info = AdapterInfo::new(BackendKind::Metal, DeviceType::IntegratedGpu);
/// assert_eq!(info.name, InfoValue::Unavailable(UnavailableReason::NoSource));
/// info.name = InfoValue::Known("example".to_string());
/// info.vendor = InfoValue::Known(1);
/// assert_eq!(info.name, InfoValue::Known("example".to_string()));
/// assert_eq!(info.device_type, DeviceType::IntegratedGpu);
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::adapter::{AdapterInfo, DeviceType, InfoValue};
/// use fandhe_silicon_core::capability::BackendKind;
///
/// let _info = AdapterInfo {
///     name: InfoValue::Known("example".to_string()),
///     ..AdapterInfo::new(BackendKind::Metal, DeviceType::Other)
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct AdapterInfo {
    /// 名前。
    pub name: InfoValue<String>,
    /// ベンダーの番号。
    pub vendor: InfoValue<u32>,
    /// device の番号。
    pub device: InfoValue<u32>,
    /// 種別。
    pub device_type: DeviceType,
    /// PCI のバス ID。
    pub device_pci_bus_id: InfoValue<String>,
    /// driver の名前。
    pub driver: InfoValue<String>,
    /// driver の詳細。
    pub driver_info: InfoValue<String>,
    /// 背後実装の種類。
    pub backend: BackendKind,
    /// subgroup の最小の大きさ。
    pub subgroup_min_size: InfoValue<u32>,
    /// subgroup の最大の大きさ。
    pub subgroup_max_size: InfoValue<u32>,
    /// 一時的な資源がメモリを節約するか。
    pub transient_saves_memory: InfoValue<bool>,
}

impl AdapterInfo {
    /// `backend` と `device_type` を受け、ほかの 9 欄を `Unavailable(NoSource)` で埋めた値を返す。
    #[must_use]
    pub fn new(backend: BackendKind, device_type: DeviceType) -> Self {
        let none = || UnavailableReason::NoSource;
        Self {
            name: InfoValue::Unavailable(none()),
            vendor: InfoValue::Unavailable(none()),
            device: InfoValue::Unavailable(none()),
            device_type,
            device_pci_bus_id: InfoValue::Unavailable(none()),
            driver: InfoValue::Unavailable(none()),
            driver_info: InfoValue::Unavailable(none()),
            backend,
            subgroup_min_size: InfoValue::Unavailable(none()),
            subgroup_max_size: InfoValue::Unavailable(none()),
            transient_saves_memory: InfoValue::Unavailable(none()),
        }
    }
}

/// 候補の adapter が 1 つも無いときの句。
pub const NO_ADAPTERS_FOUND: &str = "no adapters found";
/// ソフトウェアの adapter に限ったときに候補が無い場合の句。
pub const NO_FALLBACK_ADAPTER: &str = "no fallback adapter";
/// 表示先に合う候補が無いときの句。
pub const NO_COMPATIBLE_ADAPTER: &str = "no adapter compatible with the surface";
/// 機能の段階を満たす候補が無いときの句。
pub const NO_FEATURE_LEVEL_ADAPTER: &str = "no adapter supporting the feature level";
/// 電力の好みに合う候補が無いときの句。
pub const NO_PREFERRED_ADAPTER: &str = "no adapter matching the power preference";
/// 消費済みの adapter をもう一度使おうとしたときの句。
pub const ADAPTER_ALREADY_CONSUMED: &str = "adapter is already consumed";

fn device_unavailable(phrase: &str, backend: BackendKind) -> ContractError {
    ContractError::DeviceUnavailable(format!("{phrase} (backend {backend:?})"))
}

/// 候補の adapter が 1 つも無いときの失敗を作る。
///
/// ```
/// use fandhe_silicon_core::adapter::{NO_ADAPTERS_FOUND, no_adapters_found};
/// use fandhe_silicon_core::capability::BackendKind;
/// use fandhe_silicon_core::error::ContractError;
///
/// let ContractError::DeviceUnavailable(s) = no_adapters_found(BackendKind::Metal) else {
///     panic!("DeviceUnavailable ではない");
/// };
/// assert!(s.starts_with(NO_ADAPTERS_FOUND));
/// ```
#[must_use]
pub fn no_adapters_found(backend: BackendKind) -> ContractError {
    device_unavailable(NO_ADAPTERS_FOUND, backend)
}

/// ソフトウェアの adapter に限ったときに候補が無い場合の失敗を作る。
#[must_use]
pub fn no_fallback_adapter(backend: BackendKind) -> ContractError {
    device_unavailable(NO_FALLBACK_ADAPTER, backend)
}

/// 表示先に合う候補が無いときの失敗を作る。
#[must_use]
pub fn no_compatible_adapter(backend: BackendKind) -> ContractError {
    device_unavailable(NO_COMPATIBLE_ADAPTER, backend)
}

/// 機能の段階を満たす候補が無いときの失敗を作る。
#[must_use]
pub fn no_feature_level_adapter(backend: BackendKind) -> ContractError {
    device_unavailable(NO_FEATURE_LEVEL_ADAPTER, backend)
}

/// 電力の好みに合う候補が無いときの失敗を作る。
#[must_use]
pub fn no_preferred_adapter(backend: BackendKind) -> ContractError {
    device_unavailable(NO_PREFERRED_ADAPTER, backend)
}

/// adapter を 1 回だけ消費させる印。
///
/// device を得る操作の頭で `try_begin` を呼ぶ。成功したら `commit` し、失敗したら試みの値を落とすと印が戻る。
/// 試みの最中にほかの呼び出しが `try_begin` を呼ぶと `InvalidArgument` を受ける。
/// `AtomicBool` だけを持つので `Send`・`Sync` である。
///
/// ```
/// use fandhe_silicon_core::adapter::AdapterConsumption;
/// use fandhe_silicon_core::error::ContractError;
///
/// fn acquire(marker: &AdapterConsumption, ok: bool) -> Result<(), ContractError> {
///     let attempt = marker.try_begin("request_device")?;
///     if ok {
///         attempt.commit();
///         Ok(())
///     } else {
///         Err(ContractError::DeviceUnavailable("failed".to_string()))
///     }
/// }
///
/// let marker = AdapterConsumption::new();
/// assert!(acquire(&marker, false).is_err());
/// assert!(!marker.is_consumed());
/// assert!(acquire(&marker, true).is_ok());
/// assert!(marker.is_consumed());
/// let err = acquire(&marker, true).unwrap_err();
/// assert_eq!(
///     err,
///     ContractError::InvalidArgument("request_device: adapter is already consumed".to_string())
/// );
/// ```
#[derive(Debug, Default)]
pub struct AdapterConsumption {
    consumed: AtomicBool,
}

impl AdapterConsumption {
    /// 印が立っていない値を返す。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            consumed: AtomicBool::new(false),
        }
    }

    /// 印が立っているか。
    #[must_use]
    pub fn is_consumed(&self) -> bool {
        self.consumed.load(Ordering::Acquire)
    }

    /// 印を立てて試みの値を返す。すでに立っていれば `InvalidArgument` を返し、印は変えない。
    ///
    /// # Errors
    ///
    /// すでに消費済み（または別の試みの最中）のとき `ContractError::InvalidArgument`。
    pub fn try_begin(&self, op: &'static str) -> Result<ConsumptionAttempt<'_>, ContractError> {
        match self
            .consumed
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => Ok(ConsumptionAttempt {
                marker: self,
                committed: false,
            }),
            Err(_) => Err(ContractError::InvalidArgument(format!(
                "{op}: {ADAPTER_ALREADY_CONSUMED}"
            ))),
        }
    }
}

/// `AdapterConsumption::try_begin` が返す試みの値。
///
/// `commit` せずに落とすと印が戻る。
#[must_use]
#[derive(Debug)]
pub struct ConsumptionAttempt<'a> {
    marker: &'a AdapterConsumption,
    committed: bool,
}

impl ConsumptionAttempt<'_> {
    /// 印を立てたままにして試みを終える。
    pub fn commit(mut self) {
        self.committed = true;
    }
}

impl Drop for ConsumptionAttempt<'_> {
    fn drop(&mut self) {
        if !self.committed {
            self.marker.consumed.store(false, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_fills_nine_fields_with_no_source() {
        let info = AdapterInfo::new(BackendKind::Metal, DeviceType::DiscreteGpu);
        let no_source = UnavailableReason::NoSource;
        assert_eq!(info.backend, BackendKind::Metal);
        assert_eq!(info.device_type, DeviceType::DiscreteGpu);
        assert_eq!(info.name, InfoValue::Unavailable(no_source));
        assert_eq!(info.vendor, InfoValue::Unavailable(no_source));
        assert_eq!(info.device, InfoValue::Unavailable(no_source));
        assert_eq!(info.device_pci_bus_id, InfoValue::Unavailable(no_source));
        assert_eq!(info.driver, InfoValue::Unavailable(no_source));
        assert_eq!(info.driver_info, InfoValue::Unavailable(no_source));
        assert_eq!(info.subgroup_min_size, InfoValue::Unavailable(no_source));
        assert_eq!(info.subgroup_max_size, InfoValue::Unavailable(no_source));
        assert_eq!(
            info.transient_saves_memory,
            InfoValue::Unavailable(no_source)
        );
    }

    #[test]
    fn adapter_failures_carry_phrase_and_backend() {
        assert_eq!(
            no_adapters_found(BackendKind::Metal),
            ContractError::DeviceUnavailable("no adapters found (backend Metal)".to_string())
        );
        assert_eq!(
            no_fallback_adapter(BackendKind::Vulkan),
            ContractError::DeviceUnavailable("no fallback adapter (backend Vulkan)".to_string())
        );
        assert_eq!(
            no_compatible_adapter(BackendKind::Cuda),
            ContractError::DeviceUnavailable(
                "no adapter compatible with the surface (backend Cuda)".to_string()
            )
        );
    }

    #[test]
    fn default_options_have_no_surface() {
        let options = AdapterOptions::<u8>::default();
        assert_eq!(options.power_preference, PowerPreference::None);
        assert!(!options.force_fallback_adapter);
        assert!(options.compatible_surface.is_none());
    }

    #[test]
    fn dropped_attempt_restores_marker() {
        let marker = AdapterConsumption::new();
        let attempt = marker.try_begin("request_device").unwrap();
        drop(attempt);
        assert!(!marker.is_consumed());
    }

    #[test]
    fn marker_is_set_during_attempt() {
        let marker = AdapterConsumption::new();
        let attempt = marker.try_begin("request_device").unwrap();
        assert!(marker.is_consumed());
        assert!(marker.try_begin("request_device").is_err());
        attempt.commit();
        assert!(marker.is_consumed());
    }
}
