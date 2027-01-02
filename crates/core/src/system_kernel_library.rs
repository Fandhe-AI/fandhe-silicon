//! OS が持つ計算のカーネルの集まりを使えるかを、device の世代と OS の版から決める純粋関数。
//!
//! 鍵は [`SYSTEM_KERNEL_LIBRARY`](crate::capability_extension_key::SYSTEM_KERNEL_LIBRARY)。
//! Metal では Metal Performance Shaders（MPS）を指す。
//! 答えは、その集まりを呼ぶ口があることを意味しない。
//! 能力の取得に失敗した device は `S0` を返す。呼び手は、ここの関数を呼ぶ前にその値を返す。

use crate::capability::{CapabilityEvidence, CapabilityLevel, CapabilityQuery};
use crate::entry_gate::ProbeOutcome;

/// 集まりを使える世代の下限。出どころは Metal Feature Set Tables。
const MIN_GENERATION: u8 = 2;

/// 集まり全体の答えを返す。
///
/// - `generation` が 2 以上: `S2`・根拠 `RuntimeApi`
/// - 2 未満か `None` で、`has_other_family` が真（世代の系列の外の family を持つ）: `S0`
/// - それ以外: `Unsupported`・理由 `NotSupported`
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::system_kernel_library::query_system_kernel_library;
///
/// assert_eq!(query_system_kernel_library(Some(2), false).level, CapabilityLevel::S2);
/// assert_eq!(query_system_kernel_library(None, true).level, CapabilityLevel::S0);
/// assert_eq!(
///     query_system_kernel_library(Some(1), false).level,
///     CapabilityLevel::Unsupported
/// );
/// ```
#[must_use]
pub fn query_system_kernel_library(
    generation: Option<u8>,
    has_other_family: bool,
) -> CapabilityQuery {
    let outcome = if generation.is_some_and(|g| g >= MIN_GENERATION) {
        ProbeOutcome::Available
    } else if has_other_family {
        ProbeOutcome::Failed
    } else {
        ProbeOutcome::NotSupported
    };
    outcome.to_query()
}

/// 集まりの中の口 1 つの答えを返す。全体の答えと OS の版の答えの、低いほうになる。
///
/// `os_version` と `required_os_version` は（主, 副）の組で、辞書順に比べる。
/// `required_os_version` の `None` は、要る版が分からないことを表す。
///
/// - 全体が `Unsupported`: 全体の答えのまま
/// - 版が足りない: `Unsupported`・理由 `NotSupported`
/// - 全体が `S0` か、要る版が `None`: `S0`
/// - それ以外: `S1`・根拠 `StaticVendorTable`
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::system_kernel_library::query_system_kernel_entry;
///
/// let query = query_system_kernel_entry(Some(9), false, (15, 0), Some((14, 0)));
/// assert_eq!(query.level, CapabilityLevel::S1);
/// let unknown = query_system_kernel_entry(Some(9), false, (15, 0), None);
/// assert_eq!(unknown.level, CapabilityLevel::S0);
/// ```
#[must_use]
pub fn query_system_kernel_entry(
    generation: Option<u8>,
    has_other_family: bool,
    os_version: (u32, u32),
    required_os_version: Option<(u32, u32)>,
) -> CapabilityQuery {
    let library = query_system_kernel_library(generation, has_other_family);
    if library.level == CapabilityLevel::Unsupported {
        return library;
    }
    match required_os_version {
        Some(required) if os_version < required => ProbeOutcome::NotSupported.to_query(),
        Some(_) if library.level != CapabilityLevel::S0 => CapabilityQuery {
            level: CapabilityLevel::S1,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::StaticVendorTable),
        },
        _ => ProbeOutcome::Failed.to_query(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::UnsupportedReason;

    const USABLE: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S2,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::RuntimeApi),
    };
    const BY_TABLE: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S1,
        unsupported_reason: None,
        evidence: Some(CapabilityEvidence::StaticVendorTable),
    };
    const UNKNOWN: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S0,
        unsupported_reason: None,
        evidence: None,
    };
    const NOT_SUPPORTED: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::Unsupported,
        unsupported_reason: Some(UnsupportedReason::NotSupported),
        evidence: None,
    };

    #[test]
    fn generations_from_two_answer_usable() {
        for generation in [2, 7, 8, 9, 10] {
            for other in [false, true] {
                assert_eq!(
                    query_system_kernel_library(Some(generation), other),
                    USABLE,
                    "{generation} {other}"
                );
            }
        }
    }

    #[test]
    fn a_generation_below_two_answers_not_supported() {
        for generation in [Some(1), None] {
            assert_eq!(
                query_system_kernel_library(generation, false),
                NOT_SUPPORTED,
                "{generation:?}"
            );
        }
    }

    #[test]
    fn a_device_of_the_other_family_only_answers_unknown() {
        for generation in [None, Some(1)] {
            let query = query_system_kernel_library(generation, true);
            assert_eq!(query, UNKNOWN, "{generation:?}");
            assert_ne!(query, NOT_SUPPORTED, "{generation:?}");
        }
    }

    #[test]
    fn an_entry_takes_the_lower_of_group_and_os_version() {
        // 全体の 3 通り（`S2`・`S0`・`Unsupported`）と、版の 3 通り（足りる・足りない・分からない）。
        const OS: (u32, u32) = (14, 0);
        const ENOUGH: Option<(u32, u32)> = Some((13, 0));
        const SHORT: Option<(u32, u32)> = Some((15, 0));
        let cases = [
            (Some(9), false, ENOUGH, BY_TABLE),
            (Some(9), false, SHORT, NOT_SUPPORTED),
            (Some(9), false, None, UNKNOWN),
            (None, true, ENOUGH, UNKNOWN),
            (None, true, SHORT, NOT_SUPPORTED),
            (None, true, None, UNKNOWN),
            (None, false, ENOUGH, NOT_SUPPORTED),
            (None, false, SHORT, NOT_SUPPORTED),
            (None, false, None, NOT_SUPPORTED),
        ];
        for (generation, other, required, expected) in cases {
            assert_eq!(
                query_system_kernel_entry(generation, other, OS, required),
                expected,
                "{generation:?} {other} {required:?}"
            );
        }
    }

    #[test]
    fn the_os_version_is_compared_by_major_then_minor() {
        let cases = [
            ((14, 2), (14, 2), BY_TABLE),
            ((14, 1), (14, 2), NOT_SUPPORTED),
            ((15, 0), (14, 2), BY_TABLE),
            ((13, 9), (14, 2), NOT_SUPPORTED),
        ];
        for (os, required, expected) in cases {
            assert_eq!(
                query_system_kernel_entry(Some(9), false, os, Some(required)),
                expected,
                "{os:?} {required:?}"
            );
        }
    }
}
