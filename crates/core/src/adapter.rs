//! adapter の選択の型（`AdapterOptions`・`PowerPreference`・`NoSurface`）と、
//! adapter の情報の型（`AdapterInfo`・`DeviceType`・`FeatureLevel`・`FeatureLevelSupport`・`InfoValue`・`UnavailableReason`）を持つ。
//! どの型も値を持つだけで、adapter を探す・読む動きは持たない（TASK-1408）。

use crate::capability::BackendKind;
use crate::error::UnsupportedReason;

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
/// use fandhe_silicon_core::adapter::{AdapterOptions, NoSurface, PowerPreference};
///
/// let mut options = AdapterOptions::<NoSurface>::default();
/// assert_eq!(options.power_preference, PowerPreference::None);
/// assert!(!options.force_fallback_adapter);
/// assert!(options.compatible_surface.is_none());
/// options.power_preference = PowerPreference::HighPerformance;
/// options.force_fallback_adapter = true;
/// assert_eq!(options.power_preference, PowerPreference::HighPerformance);
/// assert!(options.force_fallback_adapter);
/// ```
///
/// 構造体の式では作れない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::adapter::{AdapterOptions, NoSurface, PowerPreference};
///
/// let _options: AdapterOptions<NoSurface> = AdapterOptions {
///     power_preference: PowerPreference::None,
///     force_fallback_adapter: false,
///     compatible_surface: None,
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
}

// `S: Default` を求めないため、derive にせず手で書く。
impl<S> Default for AdapterOptions<S> {
    fn default() -> Self {
        Self {
            power_preference: PowerPreference::None,
            force_fallback_adapter: false,
            compatible_surface: Option::None,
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
    fn default_options_have_no_surface() {
        let options = AdapterOptions::<u8>::default();
        assert_eq!(options.power_preference, PowerPreference::None);
        assert!(!options.force_fallback_adapter);
        assert!(options.compatible_surface.is_none());
    }
}
