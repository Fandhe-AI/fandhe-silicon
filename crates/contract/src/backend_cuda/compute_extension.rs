//! compute の拡張の鍵の答え・device の値・共有メモリの上限の照らし（TASK-2066 のポインタ）。
//!
//! device を作るときに 1 回だけ捕まえた値から決める純粋な部品で、下位の API を呼ばない。
//! 呼び出し元は、能力の問合せ、パイプラインの作成、dispatch の記録。

use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery, FeatureId};
use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::capability_table::{FeatureRow, find_row};
use fandhe_silicon_core::compute_extension::{
    ComputeExtensionValues, DYNAMIC_SHARED_MEMORY_OPT_IN,
};
use fandhe_silicon_core::error::ContractError;

use super::{MIN_COMPUTE_CAPABILITY, backend_failure, runtime_decided};

/// 1 ブロックの共有メモリの上限（バイト）。静的な分と動的な分の合計に当たる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SharedMemoryLimits {
    /// 宣言しないパイプラインの上限。
    pub(super) default_bytes: u64,
    /// 上限を宣言したパイプラインの上限。
    pub(super) opt_in_bytes: u64,
}

/// 拡張の答えの材料。`open_device` が device を作るときに 1 回だけ読む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ExtensionSnapshot {
    /// device の compute capability（major, minor）。
    pub(super) compute_capability: (i32, i32),
    /// 共有メモリの上限。読み取りに失敗したか、値が使えないときは `None`。
    pub(super) shared_memory: Option<SharedMemoryLimits>,
}

/// 2 つの属性の値を写す。どちらかの読み取りの失敗、0 以下、宣言の上限が既定の上限より小さい組は `None`。
pub(super) fn shared_memory_limits_of<E>(
    default_bytes: Result<i32, E>,
    opt_in_bytes: Result<i32, E>,
) -> Option<SharedMemoryLimits> {
    let positive = |value: Result<i32, E>| u64::try_from(value.ok()?).ok().filter(|v| *v > 0);
    let limits = SharedMemoryLimits {
        default_bytes: positive(default_bytes)?,
        opt_in_bytes: positive(opt_in_bytes)?,
    };
    (limits.opt_in_bytes >= limits.default_bytes).then_some(limits)
}

/// 拡張の表の行の規則。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtensionRule {
    /// 宣言した上限が既定の上限より大きければ使える。上限を読めていなければ `S0`。
    SharedMemoryOptIn,
}

/// 拡張の鍵の表。行の無い鍵は、能力の表と同じく `UNLISTED_FEATURE_QUERY` になる。
static CUDA_COMPUTE_EXTENSION_TABLE: [FeatureRow<ExtensionRule>; 1] = [FeatureRow {
    feature: DYNAMIC_SHARED_MEMORY_OPT_IN,
    rule: ExtensionRule::SharedMemoryOptIn,
    source: "CUDA Driver API: CU_DEVICE_ATTRIBUTE_MAX_SHARED_MEMORY_PER_BLOCK_OPTIN",
}];

/// 行のある拡張の鍵の答え。行の無い鍵は `None`。compute capability が下限より低い device では、どの行も使えない。
pub(super) fn extension_query(
    snapshot: &ExtensionSnapshot,
    feature: FeatureId,
) -> Option<CapabilityQuery> {
    let row = find_row(&CUDA_COMPUTE_EXTENSION_TABLE, feature)?;
    if snapshot.compute_capability < MIN_COMPUTE_CAPABILITY {
        return Some(runtime_decided(false));
    }
    Some(match row.rule {
        ExtensionRule::SharedMemoryOptIn => match snapshot.shared_memory {
            Some(limits) => runtime_decided(limits.opt_in_bytes > limits.default_bytes),
            None => CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            },
        },
    })
}

/// 行のある鍵が使えるか。
fn is_usable(snapshot: &ExtensionSnapshot, feature: FeatureId) -> bool {
    extension_query(snapshot, feature).is_some_and(|q| satisfies(q.level, CapabilityLevel::S1))
}

/// device の値。使えない鍵に当たる欄は値を持たない。
pub(super) fn extension_values(snapshot: &ExtensionSnapshot) -> ComputeExtensionValues {
    let mut values = ComputeExtensionValues::new();
    if is_usable(snapshot, DYNAMIC_SHARED_MEMORY_OPT_IN)
        && let Some(limits) = snapshot.shared_memory
    {
        values = values.with_max_opt_in_dynamic_shared_memory_bytes(limits.opt_in_bytes);
    }
    values
}

/// パイプラインが 1 回の dispatch で受ける、動的な共有メモリの上限（バイト）。
///
/// `static_bytes` は関数が静的に使う量の読み取りの結果で、上限からその分を引く。宣言がなければ既定の上限から決め、上限か
/// 静的な量を読めていなければ `None`（照らさずに driver に任せる。作成は失敗させない）。ただし、読み取りの失敗が `DeviceLost`
/// なら、宣言が無くてもそのまま返す。宣言があれば、静的な量の読み取りの失敗はそのまま返し、宣言が上限を超えれば `InvalidArgument`。
pub(super) fn dynamic_memory_limit(
    declared: Option<u64>,
    static_bytes: Result<i32, ContractError>,
    limits: Option<SharedMemoryLimits>,
) -> Result<Option<u64>, ContractError> {
    let static_bytes = static_bytes.and_then(|bytes| {
        u64::try_from(bytes).map_err(|e| backend_failure("cuFuncGetAttribute", e))
    });
    let Some(declared) = declared else {
        let fixed = match static_bytes {
            Err(lost @ ContractError::DeviceLost { .. }) => return Err(lost),
            other => other.ok(),
        };
        let known = limits.zip(fixed);
        return Ok(known.map(|(l, fixed)| l.default_bytes.saturating_sub(fixed)));
    };
    let static_bytes = static_bytes?;
    let max = limits.map_or(0, |l| l.opt_in_bytes.saturating_sub(static_bytes));
    if declared > max {
        return Err(ContractError::InvalidArgument(format!(
            "create_pipeline_with_group_memory: {declared} bytes of dynamic group memory exceed the limit of {max}"
        )));
    }
    Ok(Some(declared))
}

/// dispatch が渡す動的な共有メモリの合計を、パイプラインの上限に照らす。
pub(super) fn check_dynamic_memory(bytes: u32, limit: Option<u64>) -> Result<(), ContractError> {
    match limit {
        Some(limit) if u64::from(bytes) > limit => Err(ContractError::InvalidArgument(format!(
            "dispatch_ex: threadgroup memory total of {bytes} bytes exceeds the pipeline limit of {limit}"
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fandhe_silicon_core::capability::CapabilityEvidence;
    use fandhe_silicon_core::capability_table::{UNLISTED_FEATURE_QUERY, query_from_table};
    use fandhe_silicon_core::compute_extension::COMPUTE_EXTENSION_KEYS;
    use fandhe_silicon_core::error::UnsupportedReason;

    const KIB: u64 = 1024;
    const LIMITS: SharedMemoryLimits = SharedMemoryLimits {
        default_bytes: 48 * KIB,
        opt_in_bytes: 227 * KIB,
    };

    fn snapshot(cc: (i32, i32), shared_memory: Option<SharedMemoryLimits>) -> ExtensionSnapshot {
        ExtensionSnapshot {
            compute_capability: cc,
            shared_memory,
        }
    }

    fn answer(level: CapabilityLevel) -> CapabilityQuery {
        CapabilityQuery {
            level,
            unsupported_reason: (level == CapabilityLevel::Unsupported)
                .then_some(UnsupportedReason::NotSupported),
            evidence: (level != CapabilityLevel::S0).then_some(CapabilityEvidence::RuntimeApi),
        }
    }

    fn is_invalid<T>(result: Result<T, ContractError>) -> bool {
        matches!(result, Err(ContractError::InvalidArgument(_)))
    }

    #[test]
    fn shared_memory_limits_need_two_positive_ordered_values() {
        let read = |a: Result<i32, ()>, b| shared_memory_limits_of(a, b);
        assert_eq!(read(Ok(49_152), Ok(232_448)), Some(LIMITS));
        assert!(read(Ok(49_152), Ok(49_152)).is_some());
        for (a, b) in [
            (Err(()), Ok(232_448)),
            (Ok(49_152), Err(())),
            (Ok(0), Ok(232_448)),
            (Ok(-1), Ok(232_448)),
            (Ok(49_152), Ok(0)),
            (Ok(49_152), Ok(-1)),
            (Ok(49_152), Ok(49_151)),
        ] {
            assert_eq!(read(a, b), None, "{a:?} {b:?}");
        }
    }

    #[test]
    fn the_opt_in_row_follows_the_two_limits() {
        let same = SharedMemoryLimits {
            opt_in_bytes: LIMITS.default_bytes,
            ..LIMITS
        };
        for (cc, limits, level) in [
            ((9, 0), Some(LIMITS), CapabilityLevel::S2),
            ((7, 5), Some(LIMITS), CapabilityLevel::S2),
            ((9, 0), Some(same), CapabilityLevel::Unsupported),
            ((9, 0), None, CapabilityLevel::S0),
            ((7, 4), Some(LIMITS), CapabilityLevel::Unsupported),
            ((7, 4), None, CapabilityLevel::Unsupported),
        ] {
            let snapshot = snapshot(cc, limits);
            assert_eq!(
                extension_query(&snapshot, DYNAMIC_SHARED_MEMORY_OPT_IN),
                Some(answer(level)),
                "{cc:?} {limits:?}"
            );
            // 値を持つのは、行が使えるときだけ。
            assert_eq!(
                extension_values(&snapshot).max_opt_in_dynamic_shared_memory_bytes(),
                (level == CapabilityLevel::S2).then_some(LIMITS.opt_in_bytes),
                "{cc:?} {limits:?}"
            );
        }
    }

    #[test]
    fn keys_without_a_row_are_left_to_the_feature_table() {
        let snapshot = snapshot((99, 9), Some(LIMITS));
        let mut rows = 0;
        for &key in COMPUTE_EXTENSION_KEYS {
            match extension_query(&snapshot, key) {
                Some(_) => rows += 1,
                None => assert_eq!(
                    query_from_table(&super::super::CUDA_FEATURE_TABLE, key, |_| unreachable!()),
                    UNLISTED_FEATURE_QUERY
                ),
            }
        }
        assert_eq!(rows, CUDA_COMPUTE_EXTENSION_TABLE.len());
    }

    #[test]
    fn the_pipeline_limit_leaves_room_for_the_static_bytes() {
        const K: i32 = 1024;
        let limit = |declared, fixed| dynamic_memory_limit(declared, Ok(fixed), Some(LIMITS));
        assert_eq!(limit(None, 0).unwrap(), Some(48 * KIB));
        assert_eq!(limit(None, K).unwrap(), Some(47 * KIB));
        assert_eq!(limit(None, 49 * K).unwrap(), Some(0));
        // 宣言は、既定の上限より小さくても、そのまま上限になる。
        for declared in [0, 1, 48 * KIB, 227 * KIB] {
            assert_eq!(limit(Some(declared), 0).unwrap(), Some(declared));
        }
        assert_eq!(limit(Some(226 * KIB), K).unwrap(), Some(226 * KIB));
        assert!(is_invalid(limit(Some(226 * KIB + 1), K)));
        assert!(is_invalid(limit(Some(227 * KIB + 1), 0)));
        assert!(is_invalid(limit(Some(u64::MAX), 0)));
        assert!(is_invalid(limit(Some(1), 228 * K)));
        // 上限を読めていない device では、宣言なしは照らさず、宣言は受けない。
        assert_eq!(dynamic_memory_limit(None, Ok(0), None).unwrap(), None);
        assert!(is_invalid(dynamic_memory_limit(Some(1), Ok(0), None)));
        // 静的な量を読めないとき、宣言なしの作成は通り、宣言つきの作成は読み取りの失敗を返す。
        let failure = backend_failure("cuFuncGetAttribute", "x");
        let unread = |declared| dynamic_memory_limit(declared, Err(failure.clone()), Some(LIMITS));
        assert_eq!(unread(None), Ok(None));
        assert_eq!(unread(Some(0)), Err(failure.clone()));
        // device のロストは、宣言が無くても、上限を読めていなくても、作成の失敗として返す。
        let lost = ContractError::DeviceLost { generation: 7 };
        for (declared, limits) in [(None, Some(LIMITS)), (None, None), (Some(0), Some(LIMITS))] {
            assert_eq!(
                dynamic_memory_limit(declared, Err(lost.clone()), limits),
                Err(lost.clone())
            );
        }
        assert_eq!(limit(None, -1), Ok(None));
        assert!(matches!(
            limit(Some(0), -1),
            Err(ContractError::BackendFailure { .. })
        ));
    }

    #[test]
    fn a_dispatch_must_stay_within_the_pipeline_limit() {
        assert_eq!(check_dynamic_memory(49_152, Some(49_152)), Ok(()));
        assert_eq!(check_dynamic_memory(u32::MAX, None), Ok(()));
        assert_eq!(check_dynamic_memory(0, Some(0)), Ok(()));
        assert!(is_invalid(check_dynamic_memory(49_153, Some(49_152))));
        assert!(is_invalid(check_dynamic_memory(1, Some(0))));
    }

    /// レジスタを共有メモリへ逃がす指定は成果物の本文に書くので、有無でキャッシュキーが変わる。
    #[test]
    fn spilling_to_shared_memory_changes_the_cache_key() {
        use super::super::{NvrtcVersion, cuda_cache_key};
        use fandhe_silicon_core::execution::PipelineInput;

        let nvrtc = NvrtcVersion::Known {
            major: 12,
            minor: 6,
        };
        let key = |input| cuda_cache_key(&input, false, (9, 0), 12060, nvrtc).expect("key");
        let cuda_c = |source| {
            key(PipelineInput::CudaC {
                source,
                entry_point: "k",
            })
        };
        let ptx = |source| {
            key(PipelineInput::Ptx {
                source,
                entry_point: "k",
            })
        };
        assert_ne!(
            cuda_c("__global__ void k() {}"),
            cuda_c(
                "__global__ void k() { asm volatile (\".pragma \\\"enable_smem_spilling\\\";\"); }"
            )
        );
        assert_ne!(
            ptx(".visible .entry k() { ret; }"),
            ptx(".visible .entry k() { .pragma \"enable_smem_spilling\"; ret; }")
        );
    }
}
