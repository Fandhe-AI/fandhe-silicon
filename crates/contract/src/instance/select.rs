//! 列挙した adapter の列から、条件に合う 1 つを選ぶ純粋な関数を持つ（TASK-2967）。
//! 照らす順は `docs/instance-adapter.md`。

use std::sync::Arc;

use fandhe_silicon_core::adapter::{
    AdapterOptions, DeviceType, FeatureLevelSupport, NO_ADAPTERS_FOUND, NO_COMPATIBLE_ADAPTER,
    NO_FALLBACK_ADAPTER, NO_FEATURE_LEVEL_ADAPTER, NO_PREFERRED_ADAPTER, NoSurface,
    PowerPreference, feature_level_support, no_adapters_found, no_compatible_adapter,
    no_fallback_adapter, no_feature_level_adapter, no_preferred_adapter,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;

use super::part::AdapterPart;

/// 候補が残らなかった段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Miss {
    NoAdapters,
    Fallback,
    Surface,
    FeatureLevel,
    Preference,
}

impl Miss {
    /// 段に当たる失敗の句。
    pub(super) fn phrase(self) -> &'static str {
        match self {
            Self::NoAdapters => NO_ADAPTERS_FOUND,
            Self::Fallback => NO_FALLBACK_ADAPTER,
            Self::Surface => NO_COMPATIBLE_ADAPTER,
            Self::FeatureLevel => NO_FEATURE_LEVEL_ADAPTER,
            Self::Preference => NO_PREFERRED_ADAPTER,
        }
    }

    /// 背後実装が 1 つのときの失敗の値。
    pub(super) fn single(self, backend: BackendKind) -> ContractError {
        match self {
            Self::NoAdapters => no_adapters_found(backend),
            Self::Fallback => no_fallback_adapter(backend),
            Self::Surface => no_compatible_adapter(backend),
            Self::FeatureLevel => no_feature_level_adapter(backend),
            Self::Preference => no_preferred_adapter(backend),
        }
    }
}

/// `candidates` から `options` に合う 1 つを選び、その番号を返す。
///
/// 表示先との照らしは `compatible` が答える。電力の好みは、ほかの条件で残った候補が
/// 2 つ以上のときだけ当てる。
///
/// # Errors
///
/// 候補が残らなかった段を返す。
pub(super) fn select<S>(
    candidates: &[Arc<dyn AdapterPart>],
    options: &AdapterOptions<S>,
    compatible: impl Fn(&S, &dyn AdapterPart) -> bool,
) -> Result<usize, Miss> {
    let mut rest: Vec<(usize, &dyn AdapterPart)> = candidates
        .iter()
        .map(|candidate| &**candidate)
        .enumerate()
        .collect();
    narrow(&mut rest, Miss::NoAdapters, |_| true)?;
    if options.force_fallback_adapter {
        narrow(&mut rest, Miss::Fallback, |part| {
            part.info().device_type == DeviceType::Cpu
        })?;
    }
    if let Some(surface) = &options.compatible_surface {
        narrow(&mut rest, Miss::Surface, |part| compatible(surface, part))?;
    }
    narrow(&mut rest, Miss::FeatureLevel, |part| {
        feature_level_support(part.info().backend, options.feature_level)
            == FeatureLevelSupport::Supported
    })?;
    if rest.len() >= 2 && options.power_preference != PowerPreference::None {
        narrow(&mut rest, Miss::Preference, |part| {
            part.fits(options.power_preference)
        })?;
    }
    rest.first()
        .map(|(index, _)| *index)
        .ok_or(Miss::NoAdapters)
}

/// `keep` が真の候補だけを残す。残らなければ `miss`。
fn narrow(
    rest: &mut Vec<(usize, &dyn AdapterPart)>,
    miss: Miss,
    keep: impl Fn(&dyn AdapterPart) -> bool,
) -> Result<(), Miss> {
    rest.retain(|(_, part)| keep(*part));
    if rest.is_empty() { Err(miss) } else { Ok(()) }
}

/// 表示先の型が `NoSurface` のときの照らし。値を作れないので呼ばれない。
pub(super) fn no_surface(surface: &NoSurface, _: &dyn AdapterPart) -> bool {
    match *surface {}
}
