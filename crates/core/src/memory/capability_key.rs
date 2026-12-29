//! メモリの常駐の能力の鍵の定数と一覧（TASK-1826 のポインタ）、統合メモリの能力の鍵の定数と一覧（TASK-1814 のポインタ）、ヒープの能力の鍵（TASK-1817 のポインタ）。
//!
//! 鍵は静的な定数（`FeatureId`）で、能力問合せの口（`capability` モジュール）へ渡して使う。
//! 鍵があることは、その機能を使えることを意味しない。値は問合せの結果で決まる。

use crate::capability::FeatureId;

/// 常駐の集合を作り、投入に付けられるかを問う鍵。
pub const RESIDENCY_SET: FeatureId = FeatureId("cap:RESIDENCY_SET");

/// 常駐の集合の中身の合計に上限を設定できるかを問う鍵。
pub const RESIDENCY_LIMIT: FeatureId = FeatureId("cap:RESIDENCY_LIMIT");

/// バッファごとに常駐の優先度を設定できるかを問う鍵。
pub const RESIDENCY_PRIORITY: FeatureId = FeatureId("cap:RESIDENCY_PRIORITY");

/// device のメモリを追い出してよいという指定で device を作れるかを問う鍵。
///
/// 指定は `DeviceDescriptor` の `pageable_device_memory` で行う。
pub const PAGEABLE_DEVICE_MEMORY: FeatureId = FeatureId("cap:PAGEABLE_DEVICE_MEMORY");

/// 常駐の能力の鍵の一覧。長さは 4 で、定数の宣言の順に並ぶ。
///
/// 行の無い表を引くと、どの鍵も `UNLISTED_FEATURE_QUERY` を返す。
///
/// ```
/// use fandhe_silicon_core::capability::CapabilityLevel;
/// use fandhe_silicon_core::capability_table::{
///     FeatureRow, UNLISTED_FEATURE_QUERY, query_from_table,
/// };
/// use fandhe_silicon_core::memory::RESIDENCY_CAPABILITY_KEYS;
///
/// static TABLE: [FeatureRow<CapabilityLevel>; 0] = [];
/// assert_eq!(RESIDENCY_CAPABILITY_KEYS.len(), 4);
/// for key in RESIDENCY_CAPABILITY_KEYS {
///     let q = query_from_table(&TABLE, *key, |_| panic!("not called"));
///     assert_eq!(q, UNLISTED_FEATURE_QUERY);
/// }
/// ```
pub const RESIDENCY_CAPABILITY_KEYS: &[FeatureId] = &[
    RESIDENCY_SET,
    RESIDENCY_LIMIT,
    RESIDENCY_PRIORITY,
    PAGEABLE_DEVICE_MEMORY,
];

/// 置き場を指定した確保（`MemoryOps::allocate_placed`）を使えるかを問う鍵。
///
/// WebGPU に無い操作の鍵で、`STRICT_WEBGPU_COMPLIANCE` を立てた device は、置き場を指定した確保と、
/// それに続く操作をこの鍵で拒む。
pub const MEMORY_PLACEMENT: FeatureId = FeatureId("cap:MEMORY_PLACEMENT");

/// 明示のヒープと、大きさの問合せの操作（`MemoryOps::create_heap` ほか）を使えるかを問う鍵。
///
/// WebGPU に無い操作の鍵で、`STRICT_WEBGPU_COMPLIANCE` を立てた device は、それらの操作をこの鍵で拒む。
pub const MEMORY_HEAP: FeatureId = FeatureId("cap:MEMORY_HEAP");

/// device が統合メモリか（CPU と GPU が同じメモリを写しなしに使えるか）を問う鍵。
pub const UNIFIED_MEMORY: FeatureId = FeatureId("cap:UNIFIED_MEMORY");

/// 明示に確保した managed のメモリだけを CPU と GPU が共有できる区分かを問う鍵。
pub const MANAGED_MEMORY_EXPLICIT_ONLY: FeatureId = FeatureId("cap:MANAGED_MEMORY_EXPLICIT_ONLY");

/// ホストのすべてのメモリを共有でき、整合をソフトウェアが取る区分かを問う鍵。
pub const MANAGED_MEMORY_SOFTWARE_COHERENT: FeatureId =
    FeatureId("cap:MANAGED_MEMORY_SOFTWARE_COHERENT");

/// ホストのすべてのメモリを共有でき、整合をハードウェアが取る区分かを問う鍵。
pub const MANAGED_MEMORY_HARDWARE_COHERENT: FeatureId =
    FeatureId("cap:MANAGED_MEMORY_HARDWARE_COHERENT");

/// managed のメモリの共有に制限がある区分かを問う鍵。
pub const MANAGED_MEMORY_LIMITED: FeatureId = FeatureId("cap:MANAGED_MEMORY_LIMITED");

/// managed のメモリの 4 つの区分の鍵の一覧。
pub const MANAGED_MEMORY_KEYS: &[FeatureId] = &[
    MANAGED_MEMORY_EXPLICIT_ONLY,
    MANAGED_MEMORY_SOFTWARE_COHERENT,
    MANAGED_MEMORY_HARDWARE_COHERENT,
    MANAGED_MEMORY_LIMITED,
];
