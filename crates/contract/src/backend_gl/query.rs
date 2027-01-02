//! 問合せの組の種類から、GL の query の target を選ぶ子モジュール（TASK-2695 のポインタ）。
//!
//! GL は呼ばない。`Current` を受け取らないので、断った種類は GL に届かない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "occlusion query targets have no caller in product code"
    )
)]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::query_set::QueryType;

use super::version::ContextVersion;

/// query の結果を buffer へ書かせる拡張の名前。どちらかがあれば、`GL_QUERY_BUFFER` を束縛できる。
pub(super) const RESULT_BUFFER_EXTENSIONS: [&str; 2] =
    ["GL_ARB_query_buffer_object", "GL_AMD_query_buffer_object"];

/// query の target。値は GL の番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Target {
    /// `GL_ANY_SAMPLES_PASSED`。
    AnySamplesPassed = 0x8C2F,
    /// `GL_ANY_SAMPLES_PASSED_CONSERVATIVE`。隠れていても、通ったと答えることがある。
    AnySamplesPassedConservative = 0x8D6A,
    /// `GL_TIMESTAMP`。
    Timestamp = 0x8E28,
}

/// 組の種類と context の版から target を選ぶ。
///
/// - `Timestamp` を使える context かは見ない。
/// - エラー: `PipelineStatistics` は `Unsupported`。
pub(super) fn target(ty: QueryType, context: ContextVersion) -> Result<Target, ContractError> {
    match (ty, context) {
        // `GL_ANY_SAMPLES_PASSED_CONSERVATIVE` は、デスクトップの GL では 4.3 から在る。
        (QueryType::Occlusion, ContextVersion::Desktop(version, _)) if version < (4, 3) => {
            Ok(Target::AnySamplesPassed)
        }
        (QueryType::Occlusion, _) => Ok(Target::AnySamplesPassedConservative),
        (QueryType::Timestamp, _) => Ok(Target::Timestamp),
        _ => Err(ContractError::Unsupported {
            op: "create_query_set",
            backend: BackendKind::Gl,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::super::version::ContextProfile::{Compatibility, Core};
    use super::ContextVersion::{Desktop, Es};
    use super::*;
    use fandhe_silicon_core::execution::PipelineStatisticsFlags;

    /// 境目の前後を含む、adapter を出せる context の版。
    const CONTEXTS: [ContextVersion; 9] = [
        Desktop((3, 3), Core),
        Desktop((3, 3), Compatibility),
        Desktop((4, 0), Core),
        Desktop((4, 2), Core),
        Desktop((4, 3), Core),
        Desktop((4, 6), Compatibility),
        Es((3, 0)),
        Es((3, 1)),
        Es((3, 2)),
    ];

    // GL-312
    #[test]
    fn occlusion_is_exact_only_before_desktop_4_3() {
        for (index, context) in CONTEXTS.into_iter().enumerate() {
            let expected = if index < 4 {
                Target::AnySamplesPassed
            } else {
                Target::AnySamplesPassedConservative
            };
            assert_eq!(
                target(QueryType::Occlusion, context),
                Ok(expected),
                "{context:?}"
            );
        }
    }

    // GL-312
    #[test]
    fn timestamps_have_one_target() {
        for context in CONTEXTS {
            assert_eq!(target(QueryType::Timestamp, context), Ok(Target::Timestamp));
        }
    }

    // GL-348
    #[test]
    fn pipeline_statistics_are_refused() {
        for context in CONTEXTS {
            assert_eq!(
                target(
                    QueryType::PipelineStatistics(
                        PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS
                    ),
                    context
                ),
                Err(ContractError::Unsupported {
                    op: "create_query_set",
                    backend: BackendKind::Gl,
                })
            );
        }
    }

    #[test]
    fn targets_have_the_gl_numbers() {
        for (target, number) in [
            (Target::AnySamplesPassed, 0x8C2F),
            (Target::AnySamplesPassedConservative, 0x8D6A),
            (Target::Timestamp, 0x8E28),
        ] {
            assert_eq!(target as u32, number);
        }
    }
}
