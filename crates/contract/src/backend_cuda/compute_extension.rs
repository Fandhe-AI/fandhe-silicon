//! compute の拡張の鍵の答え・device の値・共有メモリの上限と起動の属性の照らし（TASK-2066 のポインタ）。
//!
//! device を作るときに 1 回だけ捕まえた値から決める純粋な部品で、下位の API を呼ばない。
//! 呼び出し元は、能力の問合せ、パイプラインの作成と値の問合せ、dispatch の記録と投入。

use std::ffi::c_char;

use cudarc::driver::sys::{CUlaunchAttribute, CUlaunchAttributeID, CUlaunchAttributeValue};
use fandhe_silicon_core::capability::{
    CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::capability_table::{FeatureRow, find_row};
use fandhe_silicon_core::compute_extension::{
    ASYNC_MEMORY_BARRIER, ASYNC_MEMORY_CLUSTER_STORE, ASYNC_MEMORY_COPY, CLUSTER_LAUNCH_CONTROL,
    ComputeExtensionValues, DYNAMIC_SHARED_MEMORY_OPT_IN, LaunchAttributeKind,
    LaunchAttributeKinds, PipelineExtensionValues, WORKGROUP_CLUSTER,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::launch_attributes::{
    LaunchAttributes, check_cluster_size, check_cooperative_groups,
};
use fandhe_silicon_core::limit_value::{LimitValue, LimitValueQuery};

use super::{BACKEND, MIN_COMPUTE_CAPABILITY, backend_failure, runtime_decided};

/// 1 ブロックの共有メモリの上限（バイト）。静的な分と動的な分の合計に当たる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SharedMemoryLimits {
    /// 宣言しないか、0 バイトを宣言したパイプラインの上限。
    pub(super) default_bytes: u64,
    /// 1 バイト以上の上限を宣言したパイプラインの上限。読み取りに失敗したか、値が使えないときは `None`。
    pub(super) opt_in_bytes: Option<u64>,
}

/// 拡張の答えの材料。`open_device` が device を作るときに 1 回だけ読む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ExtensionSnapshot {
    /// device の compute capability（major, minor）。
    pub(super) compute_capability: (i32, i32),
    /// 共有メモリの上限。
    pub(super) shared_memory: SharedMemoryLimits,
}

/// 1 グループの共有メモリの上限の鍵の答え。値は、宣言しないパイプラインの照らしに使う既定の上限。
pub(super) fn storage_size_limit_of(limits: SharedMemoryLimits) -> LimitValueQuery {
    LimitValueQuery::with_value(
        CapabilityLevel::S2,
        Some(CapabilityEvidence::RuntimeApi),
        LimitValue::Integer(limits.default_bytes),
    )
    .unwrap_or(LimitValueQuery::capture_failed())
}

/// 2 つの属性の値を写す。既定の上限を読めないか 0 以下なら `DeviceUnavailable`。
///
/// 宣言つきの上限は、読めないか 0 以下か既定の上限より小さければ `None` にし、作成は失敗させない。
pub(super) fn read_shared_memory_limits<E: std::fmt::Debug>(
    default_bytes: Result<i32, E>,
    opt_in_bytes: Result<i32, E>,
) -> Result<SharedMemoryLimits, ContractError> {
    const NAME: &str = "CudaContext::attribute(MAX_SHARED_MEMORY_PER_BLOCK)";
    let positive = |value: i32| u64::try_from(value).ok().filter(|v| *v > 0);
    let read =
        default_bytes.map_err(|e| ContractError::DeviceUnavailable(format!("{NAME}: {e:?}")))?;
    let default_bytes = positive(read)
        .ok_or_else(|| ContractError::DeviceUnavailable(format!("{NAME}: invalid value {read}")))?;
    let opt_in_bytes = opt_in_bytes.ok().and_then(positive);
    Ok(SharedMemoryLimits {
        default_bytes,
        opt_in_bytes: opt_in_bytes.filter(|v| *v >= default_bytes),
    })
}

/// 拡張の表の行の規則。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtensionRule {
    /// 宣言した上限が既定の上限より大きければ使える。宣言つきの上限を読めていなければ `S0`。
    SharedMemoryOptIn,
    /// compute capability がこの値以上なら使える。
    MinComputeCapability { major: i32, minor: i32 },
}

/// どの GPU でも使える cluster の大きさの最大。これを超える大きさの指定は受け付けない。
pub(super) const MAX_PORTABLE_CLUSTER_SIZE: u32 = 8;

/// 拡張の鍵の表。行の無い鍵は、能力の表と同じく `UNLISTED_FEATURE_QUERY` になる。
static CUDA_COMPUTE_EXTENSION_TABLE: [FeatureRow<ExtensionRule>; 6] = [
    FeatureRow {
        feature: DYNAMIC_SHARED_MEMORY_OPT_IN,
        rule: ExtensionRule::SharedMemoryOptIn,
        source: "CUDA Driver API: CU_DEVICE_ATTRIBUTE_MAX_SHARED_MEMORY_PER_BLOCK_OPTIN",
    },
    FeatureRow {
        feature: WORKGROUP_CLUSTER,
        rule: ExtensionRule::MinComputeCapability { major: 9, minor: 0 },
        source: "PTX ISA 9.5: 9.7.15, barrier.cluster",
    },
    FeatureRow {
        feature: CLUSTER_LAUNCH_CONTROL,
        rule: ExtensionRule::MinComputeCapability {
            major: 10,
            minor: 0,
        },
        source: "PTX ISA 9.5: 9.7.15, clusterlaunchcontrol.try_cancel",
    },
    FeatureRow {
        feature: ASYNC_MEMORY_BARRIER,
        rule: ExtensionRule::MinComputeCapability { major: 8, minor: 0 },
        source: "PTX ISA 9.5: 9.7.15, mbarrier.init and mbarrier.arrive",
    },
    FeatureRow {
        feature: ASYNC_MEMORY_COPY,
        rule: ExtensionRule::MinComputeCapability { major: 9, minor: 0 },
        source: "PTX ISA 9.5: 9.7.10, cp.async.bulk",
    },
    FeatureRow {
        feature: ASYNC_MEMORY_CLUSTER_STORE,
        rule: ExtensionRule::MinComputeCapability { major: 9, minor: 0 },
        source: "PTX ISA 9.5: 9.7.10, st.async",
    },
];

/// 行のある拡張の鍵の答え。行の無い鍵は `None`。compute capability が下限より低い device では、どの行も使えない。
///
/// 命令で使う鍵の答えは compute capability だけで決まる。命令はカーネルの中身に書き、操作の引数は持たない。
pub(super) fn extension_query(
    snapshot: &ExtensionSnapshot,
    feature: FeatureId,
) -> Option<CapabilityQuery> {
    let row = find_row(&CUDA_COMPUTE_EXTENSION_TABLE, feature)?;
    if snapshot.compute_capability < MIN_COMPUTE_CAPABILITY {
        return Some(runtime_decided(false));
    }
    Some(match row.rule {
        ExtensionRule::SharedMemoryOptIn => match snapshot.shared_memory.opt_in_bytes {
            Some(bytes) => runtime_decided(bytes > snapshot.shared_memory.default_bytes),
            None => CapabilityQuery {
                level: CapabilityLevel::S0,
                unsupported_reason: None,
                evidence: None,
            },
        },
        ExtensionRule::MinComputeCapability { major, minor } => {
            runtime_decided(snapshot.compute_capability >= (major, minor))
        }
    })
}

/// 行のある鍵が使えるか。
pub(super) fn is_usable(snapshot: &ExtensionSnapshot, feature: FeatureId) -> bool {
    extension_query(snapshot, feature).is_some_and(|q| satisfies(q.level, CapabilityLevel::S1))
}

/// device の値。使えない鍵に当たる欄は値を持たない。
pub(super) fn extension_values(snapshot: &ExtensionSnapshot) -> ComputeExtensionValues {
    let mut values = ComputeExtensionValues::new();
    if is_usable(snapshot, DYNAMIC_SHARED_MEMORY_OPT_IN)
        && let Some(bytes) = snapshot.shared_memory.opt_in_bytes
    {
        values = values.with_max_opt_in_dynamic_shared_memory_bytes(bytes);
    }
    let mut kinds = LaunchAttributeKinds::empty();
    if is_usable(snapshot, WORKGROUP_CLUSTER) {
        values = values.with_max_cluster_size(MAX_PORTABLE_CLUSTER_SIZE);
        kinds = kinds.with(LaunchAttributeKind::ClusterSize);
    }
    values.with_launch_attribute_kinds(kinds)
}

/// パイプラインに依る値を持つ鍵が、1 つでも使えるか。
pub(super) fn has_pipeline_values(snapshot: &ExtensionSnapshot) -> bool {
    is_usable(snapshot, WORKGROUP_CLUSTER)
}

/// 指定された属性の値を、パイプラインの値に照らす。上限の値が無い属性は、上限を 0 として断る。
pub(super) fn check_attribute_values(
    dispatch_dims: [u32; 3],
    attributes: &LaunchAttributes,
    values: &PipelineExtensionValues,
) -> Result<(), ContractError> {
    if let Some(size) = attributes.cluster_size() {
        check_cluster_size(dispatch_dims, size, values.max_cluster_size().unwrap_or(0))?;
    }
    if attributes.is_cooperative() {
        check_cooperative_groups(dispatch_dims, values.max_cooperative_groups().unwrap_or(0))?;
    }
    Ok(())
}

/// 属性の値の欄の大きさ（バイト）。
const ATTRIBUTE_VALUE_BYTES: usize = std::mem::size_of::<CUlaunchAttributeValue>();

/// 指定された属性の番号と、値の欄に置くバイト列。欄は先頭から詰め、残りは 0。
fn attribute_payloads(
    attributes: &LaunchAttributes,
) -> Vec<(CUlaunchAttributeID, [u8; ATTRIBUTE_VALUE_BYTES])> {
    let payload = |words: &[u32]| {
        let mut bytes = [0; ATTRIBUTE_VALUE_BYTES];
        for (slot, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *slot = word.to_ne_bytes();
        }
        bytes
    };
    let mut out = Vec::new();
    if attributes.is_cooperative() {
        out.push((
            CUlaunchAttributeID::CU_LAUNCH_ATTRIBUTE_COOPERATIVE,
            payload(&[1]),
        ));
    }
    if let Some(size) = attributes.cluster_size() {
        out.push((
            CUlaunchAttributeID::CU_LAUNCH_ATTRIBUTE_CLUSTER_DIMENSION,
            payload(&size),
        ));
    }
    out
}

/// `cuLaunchKernelEx` に渡す属性の列。指定されていない属性は入れない。
pub(super) fn driver_attributes(attributes: &LaunchAttributes) -> Vec<CUlaunchAttribute> {
    attribute_payloads(attributes)
        .into_iter()
        .map(|(id, bytes)| CUlaunchAttribute {
            id,
            pad: [0; 4],
            value: CUlaunchAttributeValue {
                pad: bytes.map(|b| c_char::from_ne_bytes([b])),
            },
        })
        .collect()
}

/// パイプラインが 1 回の dispatch で受ける、動的な共有メモリの上限。作成のときに決め、記録の時点に照らす。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DynamicMemoryLimit {
    /// この長さ（バイト）まで受ける。
    Bytes(u64),
    /// 関数が静的に使う量を読めていない。動的な共有メモリを求めない dispatch だけを受ける。
    Unread,
    /// 関数が静的に使う量だけで、既定の上限を超える。どの dispatch も受けない。
    StaticOver { static_bytes: u64, limit: u64 },
}

/// パイプラインの動的な共有メモリの上限を決める。
///
/// `static_bytes` は関数が静的に使う量の読み取りの結果で、1 ブロックの上限からその分を引く。1 バイト以上の宣言は宣言つきの上限に
/// 照らし、残りを超えるときと、宣言つきの上限が無いときは `InvalidArgument`。宣言が無いときと 0 バイトの宣言は、関数の属性を設定しないので既定の上限に照らし、
/// 静的な量だけで超えても作成は失敗させず、記録の時点に断る値を返す。
///
/// 静的な量の読み取りの失敗は、宣言があればそのまま返す。宣言が無ければ、`DeviceLost` のほかは記録の時点に照らす値にする。
pub(super) fn dynamic_memory_limit(
    declared: Option<u64>,
    static_bytes: Result<i32, ContractError>,
    limits: SharedMemoryLimits,
) -> Result<DynamicMemoryLimit, ContractError> {
    let static_bytes = static_bytes.and_then(|bytes| {
        u64::try_from(bytes).map_err(|e| backend_failure("cuFuncGetAttribute", e))
    });
    let static_bytes = match (declared, static_bytes) {
        (None, Err(lost @ ContractError::DeviceLost { .. })) => return Err(lost),
        (None, Err(_)) => return Ok(DynamicMemoryLimit::Unread),
        (_, read) => read?,
    };
    let Some(declared) = declared.filter(|bytes| *bytes > 0) else {
        let limit = limits.default_bytes;
        return Ok(match limit.checked_sub(static_bytes) {
            Some(rest) => DynamicMemoryLimit::Bytes(declared.unwrap_or(rest)),
            None => DynamicMemoryLimit::StaticOver {
                static_bytes,
                limit,
            },
        });
    };
    let Some(opt_in_bytes) = limits.opt_in_bytes else {
        return Err(ContractError::InvalidArgument(format!(
            "create_pipeline_with_group_memory: {declared} bytes of dynamic group memory cannot be declared because the device has no usable opt-in limit"
        )));
    };
    let max = opt_in_bytes.saturating_sub(static_bytes);
    if declared > max {
        return Err(ContractError::InvalidArgument(format!(
            "create_pipeline_with_group_memory: {declared} bytes of dynamic group memory exceed the limit of {max}"
        )));
    }
    Ok(DynamicMemoryLimit::Bytes(declared))
}

/// dispatch が渡す動的な共有メモリの合計を、パイプラインの上限に照らす。拒否は `InvalidArgument`。
///
/// 静的な量だけで上限を超えるパイプラインは、`bytes` が 0 でも断る。
pub(super) fn check_dynamic_memory(
    bytes: u32,
    limit: DynamicMemoryLimit,
) -> Result<(), ContractError> {
    let detail = match limit {
        DynamicMemoryLimit::Bytes(limit) if u64::from(bytes) > limit => {
            format!(
                "threadgroup memory total of {bytes} bytes exceeds the pipeline limit of {limit}"
            )
        }
        DynamicMemoryLimit::Unread if bytes > 0 => format!(
            "threadgroup memory total of {bytes} bytes cannot be checked because the static usage could not be read"
        ),
        DynamicMemoryLimit::StaticOver {
            static_bytes,
            limit,
        } => format!(
            "the kernel uses {static_bytes} bytes of static threadgroup memory, over the limit of {limit}"
        ),
        DynamicMemoryLimit::Bytes(_) | DynamicMemoryLimit::Unread => return Ok(()),
    };
    Err(ContractError::InvalidArgument(format!(
        "dispatch_ex: {detail}"
    )))
}

/// `value`（`max_threads_per_block` の読み値）を `device_limit` で頭打ちにして返す。
///
/// `value` が `u32` にならないときと、返す値が 0 になるときは `BackendFailure`。
pub(super) fn max_threads_from_attribute(
    value: i32,
    device_limit: u32,
) -> Result<u32, ContractError> {
    const OP: &str = "cuFuncGetAttribute";
    let max = u32::try_from(value)
        .map_err(|e| backend_failure(OP, e))?
        .min(device_limit);
    if max == 0 {
        return Err(backend_failure(OP, "maximum threads per block is zero"));
    }
    Ok(max)
}

/// dispatch の 1 グループのスレッド数（3 成分の積）を、パイプラインの最大に照らす。
///
/// 超過と積のあふれは `InvalidArgument`。0 を含む組は積が 0 で、ここでは拒まない（`check_threadgroup_size` が拒む）。
pub(super) fn check_threads_per_group(threads: [u32; 3], max: u32) -> Result<(), ContractError> {
    let product = threads
        .iter()
        .try_fold(1_u64, |acc, &n| acc.checked_mul(u64::from(n)));
    match product {
        Some(total) if total <= u64::from(max) => Ok(()),
        _ => Err(ContractError::InvalidArgument(format!(
            "dispatch_ex: threads_per_threadgroup {threads:?} exceeds the pipeline maximum of {max} threads"
        ))),
    }
}

/// スレッドの総数を、軸ごとに 1 グループの大きさで割ってグループの数にする。端数は切り上げる。
///
/// どれかの値が 0 なら `InvalidArgument`。倍数でない軸は `check_partial_groups` が照らす。
pub(super) fn groups_from_threads(
    threads_per_grid: [u32; 3],
    threads_per_threadgroup: [u32; 3],
) -> Result<[u32; 3], ContractError> {
    if threads_per_grid.contains(&0) || threads_per_threadgroup.contains(&0) {
        return Err(ContractError::InvalidArgument(format!(
            "dispatch_threads_ex: threads_per_grid {threads_per_grid:?} and threads_per_threadgroup {threads_per_threadgroup:?} must not contain zero"
        )));
    }
    let mut groups = threads_per_grid;
    for (count, size) in groups.iter_mut().zip(threads_per_threadgroup) {
        *count = count.div_ceil(size);
    }
    Ok(groups)
}

/// 倍数でない軸のある総数を、`skips_threads_outside`（総数の外のスレッドが何もせずに戻る）のカーネルだけに通す。ほかは `Unsupported`。
///
/// 切り上げたグループの数で起動すると総数の外のスレッドも走るので、戻らないカーネルでは、渡された総数より多くのスレッドが書く。
pub(super) fn check_partial_groups(
    threads_per_grid: [u32; 3],
    threads_per_threadgroup: [u32; 3],
    skips_threads_outside: bool,
) -> Result<(), ContractError> {
    let whole = threads_per_grid
        .iter()
        .zip(&threads_per_threadgroup)
        .all(|(threads, size)| threads.checked_rem(*size) == Some(0));
    if whole || skips_threads_outside {
        return Ok(());
    }
    Err(ContractError::Unsupported {
        op: "dispatch_threads_ex",
        backend: BACKEND,
    })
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
        opt_in_bytes: Some(227 * KIB),
    };
    /// 宣言つきの上限を読めなかった device の値。
    const DEFAULT_ONLY: SharedMemoryLimits = SharedMemoryLimits {
        opt_in_bytes: None,
        ..LIMITS
    };

    fn snapshot(cc: (i32, i32), shared_memory: SharedMemoryLimits) -> ExtensionSnapshot {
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

    // TASK-2064 のポインタ。
    #[test]
    fn a_bad_default_limit_is_refused_and_a_bad_opt_in_limit_is_dropped() {
        let read = |a: Result<i32, &str>, b| read_shared_memory_limits(a, b);
        assert_eq!(read(Ok(49_152), Ok(232_448)), Ok(LIMITS));
        let same = SharedMemoryLimits {
            opt_in_bytes: Some(LIMITS.default_bytes),
            ..LIMITS
        };
        assert_eq!(read(Ok(49_152), Ok(49_152)), Ok(same));
        for opt_in in [Err("x"), Ok(0), Ok(-1), Ok(i32::MIN), Ok(49_151)] {
            assert_eq!(read(Ok(49_152), opt_in), Ok(DEFAULT_ONLY), "{opt_in:?}");
        }
        for (default, detail) in [
            (Err("x"), "\"x\""),
            (Ok(0), "invalid value 0"),
            (Ok(-1), "invalid value -1"),
        ] {
            for opt_in in [Ok(232_448), Err("y")] {
                assert_eq!(
                    read(default, opt_in),
                    Err(ContractError::DeviceUnavailable(format!(
                        "CudaContext::attribute(MAX_SHARED_MEMORY_PER_BLOCK): {detail}"
                    ))),
                    "{default:?} {opt_in:?}"
                );
            }
        }
    }

    #[test]
    fn the_opt_in_row_follows_the_two_limits() {
        let same = SharedMemoryLimits {
            opt_in_bytes: Some(LIMITS.default_bytes),
            ..LIMITS
        };
        for (cc, limits, level) in [
            ((9, 0), LIMITS, CapabilityLevel::S2),
            ((7, 5), LIMITS, CapabilityLevel::S2),
            ((9, 0), same, CapabilityLevel::Unsupported),
            ((9, 0), DEFAULT_ONLY, CapabilityLevel::S0),
            ((7, 4), LIMITS, CapabilityLevel::Unsupported),
            ((7, 4), DEFAULT_ONLY, CapabilityLevel::Unsupported),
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
                LIMITS.opt_in_bytes.filter(|_| level == CapabilityLevel::S2),
                "{cc:?} {limits:?}"
            );
        }
    }

    #[test]
    fn keys_without_a_row_are_left_to_the_feature_table() {
        let snapshot = snapshot((99, 9), LIMITS);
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
        use DynamicMemoryLimit::{Bytes, StaticOver, Unread};
        const K: i32 = 1024;
        let limit = |declared, fixed| dynamic_memory_limit(declared, Ok(fixed), LIMITS);
        assert_eq!(limit(None, 0).unwrap(), Bytes(48 * KIB));
        assert_eq!(limit(None, K).unwrap(), Bytes(47 * KIB));
        assert_eq!(limit(None, 48 * K).unwrap(), Bytes(0));
        // 静的な量だけで既定の上限を超えるときは 0 と区別する。0 バイトの宣言は、宣言が無いときと同じ上限に照らす。
        let over = |static_bytes| StaticOver {
            static_bytes,
            limit: 48 * KIB,
        };
        assert_eq!(limit(Some(0), 48 * K).unwrap(), Bytes(0));
        for declared in [None, Some(0)] {
            assert_eq!(limit(declared, 48 * K + 1).unwrap(), over(48 * KIB + 1));
            assert_eq!(limit(declared, 227 * K).unwrap(), over(227 * KIB));
        }
        // 1 バイト以上の宣言は、静的な量が既定の上限を超えていても、宣言つきの上限の残りまで受ける。
        assert_eq!(limit(Some(1), 48 * K + 1).unwrap(), Bytes(1));
        assert_eq!(limit(Some(1), 227 * K - 1).unwrap(), Bytes(1));
        assert!(is_invalid(limit(Some(1), 227 * K)));
        // 宣言は、既定の上限より小さくても、そのまま上限になる。
        for declared in [0, 1, 48 * KIB, 227 * KIB] {
            assert_eq!(limit(Some(declared), 0).unwrap(), Bytes(declared));
        }
        assert_eq!(limit(Some(226 * KIB), K).unwrap(), Bytes(226 * KIB));
        assert!(is_invalid(limit(Some(226 * KIB + 1), K)));
        assert!(is_invalid(limit(Some(227 * KIB + 1), 0)));
        assert!(is_invalid(limit(Some(u64::MAX), 0)));
        assert!(is_invalid(limit(Some(1), 228 * K)));
        // 宣言つきの上限を読めていない device では、1 バイト以上の宣言を受けない。宣言なしは変わらない。
        let default_only = |declared| dynamic_memory_limit(declared, Ok(0), DEFAULT_ONLY);
        assert_eq!(default_only(None), Ok(Bytes(48 * KIB)));
        // 静的な量を引いた残りが 0 のときとは違う文で断る。
        let refused = |text: &str| {
            Err(ContractError::InvalidArgument(format!(
                "create_pipeline_with_group_memory: 1 bytes of dynamic group memory {text}"
            )))
        };
        assert_eq!(
            default_only(Some(1)),
            refused("cannot be declared because the device has no usable opt-in limit")
        );
        assert_eq!(limit(Some(1), 227 * K), refused("exceed the limit of 0"));
        // 静的な量を読めないとき、宣言なしの作成は通り、宣言つきの作成は読み取りの失敗を返す。
        let failure = backend_failure("cuFuncGetAttribute", "x");
        let unread = |declared| dynamic_memory_limit(declared, Err(failure.clone()), LIMITS);
        assert_eq!(unread(None), Ok(Unread));
        assert_eq!(unread(Some(0)), Err(failure.clone()));
        // device のロストは、宣言が無くても、作成の失敗として返す。
        let lost = ContractError::DeviceLost { generation: 7 };
        for declared in [None, Some(0), Some(1)] {
            assert_eq!(
                dynamic_memory_limit(declared, Err(lost.clone()), LIMITS),
                Err(lost.clone())
            );
        }
        assert_eq!(limit(None, -1), Ok(Unread));
        assert!(matches!(
            limit(Some(0), -1),
            Err(ContractError::BackendFailure { .. })
        ));
    }

    // TASK-2064 のポインタ。
    /// 鍵の答えと記録の照らしの境は同じ値になる。
    #[test]
    fn the_answered_storage_size_is_the_boundary_of_the_dispatch_check() {
        for default_bytes in [4, 16 * KIB, 48 * KIB] {
            let limits = SharedMemoryLimits {
                default_bytes,
                ..LIMITS
            };
            let Some(LimitValue::Integer(answered)) = storage_size_limit_of(limits).value() else {
                panic!("no value for {default_bytes}");
            };
            let most = u32::try_from(answered).unwrap();
            let check = |bytes, fixed| {
                check_dynamic_memory(
                    bytes,
                    dynamic_memory_limit(None, Ok(fixed), limits).unwrap(),
                )
            };
            // 動的な分だけ、静的な分だけ、両方の合計の境。
            assert_eq!(check(most, 0), Ok(()));
            assert!(is_invalid(check(most + 1, 0)));
            let fixed = i32::try_from(most).unwrap();
            assert_eq!(check(0, fixed), Ok(()));
            assert!(is_invalid(check(0, fixed + 1)));
            assert_eq!(check(most - 1, 1), Ok(()));
            assert!(is_invalid(check(most, 1)));
        }
    }

    #[test]
    fn a_dispatch_must_stay_within_the_pipeline_limit() {
        use DynamicMemoryLimit::Bytes;
        assert_eq!(check_dynamic_memory(49_152, Bytes(49_152)), Ok(()));
        assert_eq!(check_dynamic_memory(0, Bytes(0)), Ok(()));
        assert!(is_invalid(check_dynamic_memory(49_153, Bytes(49_152))));
        assert!(is_invalid(check_dynamic_memory(1, Bytes(0))));
    }

    // TASK-2064 のポインタ。
    #[test]
    fn an_unread_limit_accepts_only_a_dispatch_without_dynamic_memory() {
        assert_eq!(check_dynamic_memory(0, DynamicMemoryLimit::Unread), Ok(()));
        for bytes in [1, 4, u32::MAX] {
            assert_eq!(
                check_dynamic_memory(bytes, DynamicMemoryLimit::Unread),
                Err(ContractError::InvalidArgument(format!(
                    "dispatch_ex: threadgroup memory total of {bytes} bytes cannot be checked because the static usage could not be read"
                )))
            );
        }
    }

    // TASK-2064 のポインタ。
    #[test]
    fn static_memory_over_the_limit_rejects_every_dispatch() {
        let over = DynamicMemoryLimit::StaticOver {
            static_bytes: 49_153,
            limit: 49_152,
        };
        for bytes in [0, 1, u32::MAX] {
            assert_eq!(
                check_dynamic_memory(bytes, over),
                Err(ContractError::InvalidArgument(
                    "dispatch_ex: the kernel uses 49153 bytes of static threadgroup memory, over the limit of 49152"
                        .into()
                ))
            );
        }
    }

    #[test]
    fn the_pipeline_thread_maximum_is_the_smaller_of_the_two_values() {
        for (value, expected) in [(1, 1), (1023, 1023), (1024, 1024), (1025, 1024)] {
            assert_eq!(
                max_threads_from_attribute(value, 1024),
                Ok(expected),
                "{value}"
            );
        }
        assert_eq!(max_threads_from_attribute(i32::MAX, 1024), Ok(1024));
        for (value, limit) in [(-1, 1024), (i32::MIN, 1024), (0, 1024), (1024, 0)] {
            assert!(
                matches!(
                    max_threads_from_attribute(value, limit),
                    Err(ContractError::BackendFailure {
                        op: "cuFuncGetAttribute",
                        ..
                    })
                ),
                "{value} {limit}"
            );
        }
    }

    #[test]
    fn a_thread_grid_becomes_the_rounded_up_group_counts() {
        const MAX: u32 = u32::MAX;
        for (grid, group, expected) in [
            ([8, 6, 4], [4, 3, 2], [2, 2, 2]),
            ([4, 3, 2], [4, 3, 2], [1, 1, 1]),
            ([MAX; 3], [1; 3], [MAX; 3]),
            ([MAX; 3], [MAX; 3], [1; 3]),
            // 1 つ余る軸だけが 1 グループ増える。
            ([9, 6, 4], [4, 3, 2], [3, 2, 2]),
            ([8, 7, 4], [4, 3, 2], [2, 3, 2]),
            ([8, 6, 5], [4, 3, 2], [2, 2, 3]),
            ([9, 7, 5], [4, 3, 2], [3, 3, 3]),
            ([1, 1, 1], [4, 3, 2], [1, 1, 1]),
            ([1, 1, 1], [MAX; 3], [1; 3]),
            ([MAX; 3], [2, 4, MAX - 1], [2_147_483_648, 1_073_741_824, 2]),
        ] {
            assert_eq!(groups_from_threads(grid, group), Ok(expected), "{grid:?}");
        }
    }

    /// 印の無いカーネルは、倍数でない軸が 1 つでもあれば断る。印のあるカーネルと、倍数の総数は通す。
    #[test]
    fn a_remainder_needs_a_kernel_that_skips_the_threads_outside() {
        const MAX: u32 = u32::MAX;
        for (grid, group, whole) in [
            ([8, 6, 4], [4, 3, 2], true),
            ([4, 3, 2], [4, 3, 2], true),
            ([MAX; 3], [1; 3], true),
            ([MAX; 3], [MAX; 3], true),
            ([9, 6, 4], [4, 3, 2], false),
            ([8, 7, 4], [4, 3, 2], false),
            ([8, 6, 5], [4, 3, 2], false),
            ([9, 7, 5], [4, 3, 2], false),
            ([3, 6, 4], [4, 3, 2], false),
            ([MAX, 1, 1], [2, 1, 1], false),
            ([1, 1, 1], [MAX; 3], false),
        ] {
            assert_eq!(check_partial_groups(grid, group, true), Ok(()), "{grid:?}");
            let expected = if whole {
                Ok(())
            } else {
                Err(ContractError::Unsupported {
                    op: "dispatch_threads_ex",
                    backend: BACKEND,
                })
            };
            assert_eq!(
                check_partial_groups(grid, group, false),
                expected,
                "{grid:?}"
            );
        }
    }

    /// グループの数の上限は、切り上げた数で照らす。
    #[test]
    fn the_rounded_up_groups_meet_the_dispatch_limit() {
        let limit = [2, 2, 2];
        let check = |threads| {
            let groups = groups_from_threads(threads, [4, 3, 2]).expect("groups");
            super::super::check_dispatch_dims(groups, limit)
        };
        for threads in [[8, 6, 4], [7, 5, 3], [5, 4, 3]] {
            assert_eq!(check(threads), Ok(()), "{threads:?}");
        }
        for threads in [[9, 6, 4], [8, 7, 4], [8, 6, 5]] {
            assert!(is_invalid(check(threads)), "{threads:?}");
        }
    }

    #[test]
    fn a_zero_is_rejected_before_the_remainder() {
        for (grid, group) in [
            ([0, 3, 2], [4, 3, 2]),
            ([4, 0, 2], [4, 3, 2]),
            ([4, 3, 0], [4, 3, 2]),
            ([4, 3, 2], [0, 3, 2]),
            ([4, 3, 2], [4, 0, 2]),
            ([4, 3, 2], [4, 3, 0]),
            ([0, 7, 2], [4, 3, 2]),
            ([7, 0, 2], [4, 3, 2]),
        ] {
            assert_eq!(
                groups_from_threads(grid, group),
                Err(ContractError::InvalidArgument(format!(
                    "dispatch_threads_ex: threads_per_grid {grid:?} and threads_per_threadgroup {group:?} must not contain zero"
                ))),
            );
        }
    }

    #[test]
    fn a_threadgroup_must_stay_within_the_pipeline_thread_maximum() {
        assert_eq!(check_threads_per_group([64, 1, 1], 64), Ok(()));
        assert_eq!(check_threads_per_group([4, 4, 4], 64), Ok(()));
        assert!(is_invalid(check_threads_per_group([65, 1, 1], 64)));
        assert!(is_invalid(check_threads_per_group([4, 4, 5], 64)));
        assert!(is_invalid(check_threads_per_group([u32::MAX; 3], u32::MAX)));
        // 0 を含む組はここでは拒まない。
        assert_eq!(check_threads_per_group([0, u32::MAX, u32::MAX], 64), Ok(()));
        assert_eq!(check_threads_per_group([u32::MAX, u32::MAX, 0], 64), Ok(()));
        assert_eq!(
            check_threads_per_group([13, 5, 1], 64),
            Err(ContractError::InvalidArgument(
                "dispatch_ex: threads_per_threadgroup [13, 5, 1] exceeds the pipeline maximum of 64 threads"
                    .into()
            ))
        );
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

    #[test]
    fn the_cluster_rows_and_values_start_at_their_compute_capability() {
        for (cc, cluster, control) in [
            ((8, 9), false, false),
            ((9, 0), true, false),
            ((9, 9), true, false),
            ((10, 0), true, true),
            ((12, 1), true, true),
        ] {
            let snapshot = snapshot(cc, DEFAULT_ONLY);
            let answer = |usable| Some(runtime_decided(usable));
            assert_eq!(
                extension_query(&snapshot, WORKGROUP_CLUSTER),
                answer(cluster)
            );
            assert_eq!(
                extension_query(&snapshot, CLUSTER_LAUNCH_CONTROL),
                answer(control)
            );
            let values = extension_values(&snapshot);
            assert_eq!(values.max_cluster_size(), cluster.then_some(8), "{cc:?}");
            assert_eq!(
                values
                    .launch_attribute_kinds()
                    .contains(LaunchAttributeKind::ClusterSize),
                cluster
            );
            assert_eq!(has_pipeline_values(&snapshot), cluster);
        }
    }

    /// 非同期の命令の鍵は、それぞれの下限から使える。表に置かない 2 つは、どの device でも能力の表の答えになる。
    #[test]
    fn the_async_rows_start_at_their_compute_capability() {
        use fandhe_silicon_core::compute_extension::{
            ASYNC_MEMORY_BULK_COPY, ASYNC_MEMORY_MULTICAST,
        };
        for (cc, barrier, copy_and_store) in [
            ((7, 5), false, false),
            ((8, 0), true, false),
            ((8, 9), true, false),
            ((9, 0), true, true),
            ((12, 1), true, true),
        ] {
            let snapshot = snapshot(cc, DEFAULT_ONLY);
            for (key, usable) in [
                (ASYNC_MEMORY_BARRIER, barrier),
                (ASYNC_MEMORY_COPY, copy_and_store),
                (ASYNC_MEMORY_CLUSTER_STORE, copy_and_store),
            ] {
                assert_eq!(
                    extension_query(&snapshot, key),
                    Some(runtime_decided(usable)),
                    "{key:?} {cc:?}"
                );
            }
            for key in [ASYNC_MEMORY_BULK_COPY, ASYNC_MEMORY_MULTICAST] {
                assert_eq!(extension_query(&snapshot, key), None, "{key:?} {cc:?}");
            }
        }
    }

    /// 受ける種類の集合は、cluster の大きさのほかを含まない。
    #[test]
    fn no_other_kind_is_accepted() {
        let kinds = extension_values(&snapshot((99, 9), LIMITS)).launch_attribute_kinds();
        assert_eq!(
            kinds.iter().collect::<Vec<_>>(),
            [LaunchAttributeKind::ClusterSize]
        );
    }

    #[test]
    fn attribute_values_are_checked_against_the_pipeline_values() {
        let none = LaunchAttributes::new();
        let empty = PipelineExtensionValues::new();
        let four = empty.with_max_cluster_size(4);
        let check = |attributes: LaunchAttributes, values: PipelineExtensionValues| {
            check_attribute_values([8, 1, 1], &attributes, &values)
        };
        assert_eq!(check(none, empty), Ok(()));
        assert_eq!(check(none.with_cluster_size([4, 1, 1]), four), Ok(()));
        assert!(is_invalid(check(none.with_cluster_size([8, 1, 1]), four)));
        assert!(is_invalid(check(none.with_cluster_size([3, 1, 1]), four)));
        assert!(is_invalid(check(none.with_cluster_size([1, 1, 1]), empty)));
        assert!(is_invalid(check(none.with_cooperative(), four)));
        let eight = empty.with_max_cooperative_groups(8);
        assert_eq!(check(none.with_cooperative(), eight), Ok(()));
        let seven = empty.with_max_cooperative_groups(7);
        assert!(is_invalid(check(none.with_cooperative(), seven)));
        // 両方を指定した組は、両方の上限を満たすときだけ通る。
        let both = none.with_cluster_size([4, 1, 1]).with_cooperative();
        assert!(is_invalid(check(both, four)));
        assert_eq!(check(both, four.with_max_cooperative_groups(8)), Ok(()));
    }

    #[test]
    fn only_the_given_attributes_are_written_from_the_head_of_the_value() {
        let words = |bytes: &[u8]| -> Vec<u32> {
            let (words, rest) = bytes.as_chunks::<4>();
            assert!(rest.is_empty());
            words.iter().map(|c| u32::from_ne_bytes(*c)).collect()
        };
        let none = LaunchAttributes::new();
        assert!(attribute_payloads(&none).is_empty());
        assert!(driver_attributes(&none).is_empty());

        let both = none.with_cluster_size([2, 3, 5]).with_cooperative();
        let got = attribute_payloads(&both);
        assert_eq!(
            got.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [
                CUlaunchAttributeID::CU_LAUNCH_ATTRIBUTE_COOPERATIVE,
                CUlaunchAttributeID::CU_LAUNCH_ATTRIBUTE_CLUSTER_DIMENSION
            ]
        );
        let mut cooperative = vec![0; ATTRIBUTE_VALUE_BYTES / 4];
        cooperative[0] = 1;
        let mut cluster = vec![0; ATTRIBUTE_VALUE_BYTES / 4];
        cluster[..3].copy_from_slice(&[2, 3, 5]);
        assert_eq!(words(&got[0].1), cooperative);
        assert_eq!(words(&got[1].1), cluster);
        let ids: Vec<_> = driver_attributes(&both).iter().map(|a| a.id).collect();
        assert_eq!(ids, got.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    }

    /// 属性を持つ記録も、閉じた門で断られる。
    #[test]
    fn a_dispatch_with_attributes_stays_behind_the_gate() {
        use super::super::{DispatchRecord, TransferJob, check_dispatch_gate, run_key};
        let job = TransferJob::Dispatch(DispatchRecord {
            pipeline: run_key(1),
            args: Vec::new(),
            unpassed: Vec::new(),
            grid: [2, 1, 1].into(),
            block: [1, 1, 1],
            shared_mem_bytes: 0,
            attributes: LaunchAttributes::new()
                .with_cluster_size([2, 1, 1])
                .with_cooperative(),
        });
        assert!(matches!(
            check_dispatch_gate(std::slice::from_ref(&job), false),
            Err(ContractError::Unsupported { op: "submit", .. })
        ));
        assert_eq!(check_dispatch_gate(&[job], true), Ok(()));
    }
}
