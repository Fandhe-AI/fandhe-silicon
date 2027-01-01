//! 置き場つきの確保と、それに続く操作を扱わない背後実装の `Unsupported` の返しと、統合メモリの 5 つの鍵の値（TASK-1814 のポインタ）。
//! ヒープの操作を扱わない返しと、ヒープの鍵の値も置く（TASK-1817 のポインタ）。
//! 確定で書く値の操作を扱わない返しも置く（TASK-2965 のポインタ）。
//!
//! `impl MemoryOps for ...` の中で呼ぶマクロを置く。下位の API を呼ばず、状態を変えない。
//! device を失った後は、呼び出し側の `check_not_lost` の `DeviceLost` が先に返る。

use fandhe_silicon_core::capability::{
    CapabilityEvidence, CapabilityLevel, CapabilityQuery, FeatureId,
};
use fandhe_silicon_core::error::UnsupportedReason;
use fandhe_silicon_core::memory::{
    MANAGED_MEMORY_KEYS, MEMORY_HEAP, MEMORY_PLACEMENT, UNIFIED_MEMORY,
};

/// managed のメモリの 4 つの区分について、背後実装が分かっていること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ManagedMemory {
    /// managed のメモリの口が無い。4 つの鍵とも、確かめた非対応。
    #[cfg_attr(
        not(any(
            all(
                feature = "backend-vulkan",
                any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
            ),
            feature = "backend-metal"
        )),
        allow(dead_code)
    )]
    NoApi,
    /// device の属性から読んだ区分。`None` は読めなかったときで、4 つの鍵とも値が分からない（`S0`）。
    #[cfg_attr(not(feature = "backend-cuda"), allow(dead_code))]
    Read(Option<ManagedParadigm>),
}

/// managed のメモリの区分。並びは `MANAGED_MEMORY_KEYS` と同じ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(feature = "backend-cuda"), allow(dead_code))]
pub(crate) enum ManagedParadigm {
    ExplicitOnly,
    SoftwareCoherent,
    HardwareCoherent,
    Limited,
}

/// 0 か 1 だけを真偽として読む。読めない値とほかの値は `None`。
#[cfg_attr(not(feature = "backend-cuda"), allow(dead_code))]
pub(crate) fn flag_of(value: Option<i32>) -> Option<bool> {
    match value {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => None,
    }
}

/// 3 つの属性の値から区分を決める。決めるのに要る値が読めないか 0・1 でなければ `None` で、近い区分に寄せない。
///
/// 属性は順に `CONCURRENT_MANAGED_ACCESS`・`PAGEABLE_MEMORY_ACCESS`・`PAGEABLE_MEMORY_ACCESS_USES_HOST_PAGE_TABLES`。
/// 前の値で区分が決まるときは、後ろの値を見ない。
#[cfg_attr(not(feature = "backend-cuda"), allow(dead_code))]
pub(crate) fn managed_paradigm_of(
    concurrent: Option<i32>,
    pageable: Option<i32>,
    host_page_tables: Option<i32>,
) -> Option<ManagedParadigm> {
    if !flag_of(concurrent)? {
        return Some(ManagedParadigm::Limited);
    }
    if !flag_of(pageable)? {
        return Some(ManagedParadigm::ExplicitOnly);
    }
    Some(if flag_of(host_page_tables)? {
        ManagedParadigm::HardwareCoherent
    } else {
        ManagedParadigm::SoftwareCoherent
    })
}

/// 統合メモリの 5 つの鍵の値。ほかの鍵は `None`。
///
/// `unified` は、下位の API から読んだ「device が統合メモリか」。読めなかったときと、読む手段をつないでいないときは
/// `None` で、`UNIFIED_MEMORY` は `S0` になる（非対応とは答えない）。
pub(crate) fn unified_memory_query(
    unified: Option<bool>,
    managed: ManagedMemory,
    feature: FeatureId,
) -> Option<CapabilityQuery> {
    const UNREAD: CapabilityQuery = CapabilityQuery {
        level: CapabilityLevel::S0,
        unsupported_reason: None,
        evidence: None,
    };
    if feature == UNIFIED_MEMORY {
        return Some(match unified {
            Some(true) => CapabilityQuery {
                level: CapabilityLevel::S2,
                unsupported_reason: None,
                evidence: Some(CapabilityEvidence::RuntimeApi),
            },
            Some(false) => CapabilityQuery {
                level: CapabilityLevel::Unsupported,
                unsupported_reason: Some(UnsupportedReason::NotSupported),
                evidence: Some(CapabilityEvidence::RuntimeApi),
            },
            None => UNREAD,
        });
    }
    let index = MANAGED_MEMORY_KEYS.iter().position(|&key| key == feature)?;
    Some(match managed {
        ManagedMemory::NoApi => CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NoApi),
            evidence: None,
        },
        ManagedMemory::Read(None) => UNREAD,
        ManagedMemory::Read(Some(paradigm)) if paradigm as usize == index => CapabilityQuery {
            level: CapabilityLevel::S2,
            unsupported_reason: None,
            evidence: Some(CapabilityEvidence::RuntimeApi),
        },
        ManagedMemory::Read(Some(_)) => CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: Some(CapabilityEvidence::RuntimeApi),
        },
    })
}

/// `allocate_placed`・`is_write_combined` を `Unsupported` で返す。`$backend` は背後実装の種類。
#[cfg_attr(
    not(all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    )),
    allow(unused_macros)
)]
macro_rules! refuse_placed_allocation {
    ($backend:expr) => {
        /// 置き場を指定した確保を扱わない。
        fn allocate_placed(
            &self,
            _: &fandhe_silicon_core::memory::AllocationDescriptor,
        ) -> Result<
            fandhe_silicon_core::memory::BufferHandle,
            fandhe_silicon_core::error::ContractError,
        > {
            self.check_not_lost()?;
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: "allocate_placed",
                backend: $backend,
            })
        }

        /// 置き場を指定した確保を扱わないので、答えるバッファが無い。
        fn is_write_combined(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
        ) -> Result<bool, fandhe_silicon_core::error::ContractError> {
            self.check_not_lost()?;
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: "is_write_combined",
                backend: $backend,
            })
        }
    };
}

/// 中身を移す・助言する・捨てる 4 つの操作を `Unsupported` で返す。`$backend` は背後実装の種類。
macro_rules! refuse_managed_memory_ops {
    ($backend:expr) => {
        refuse_managed_memory_ops!(@op $backend, prefetch_buffer, "prefetch_buffer", fandhe_silicon_core::memory::MemoryLocation);
        refuse_managed_memory_ops!(@op $backend, advise_buffer, "advise_buffer", fandhe_silicon_core::memory::MemoryAdvice);
        refuse_managed_memory_ops!(discard $backend);
    };
    // 捨てる 2 つだけ。移す・助言するを自分で持つ背後実装が使う。
    (discard $backend:expr) => {
        refuse_managed_memory_ops!(@op $backend, discard_buffer, "discard_buffer");
        refuse_managed_memory_ops!(@op $backend, discard_and_prefetch_buffer, "discard_and_prefetch_buffer", fandhe_silicon_core::memory::MemoryLocation);
    };
    (@op $backend:expr, $name:ident, $op:literal $(, $extra:ty)?) => {
        /// 扱わない。
        fn $name(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
            $(_: $extra,)?
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            self.check_not_lost()?;
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: $op,
                backend: $backend,
            })
        }
    };
}

/// ヒープと大きさの問合せの操作を扱わず、`Result` を返す 6 つは `Unsupported` を返す。`release_heap` は何もしない。
/// `$backend` は背後実装の種類。
macro_rules! refuse_heap_ops {
    ($backend:expr) => {
        refuse_heap_ops!(@op $backend, create_heap, "create_heap",
            (&fandhe_silicon_core::memory::HeapDescriptor),
            fandhe_silicon_core::memory::HeapHandle);
        refuse_heap_ops!(@op $backend, place_buffer, "place_buffer",
            (&fandhe_silicon_core::memory::HeapHandle, u64, u64, fandhe_silicon_core::memory::BufferUsage),
            fandhe_silicon_core::memory::BufferHandle);
        refuse_heap_ops!(@op $backend, heap_max_available, "heap_max_available",
            (&fandhe_silicon_core::memory::HeapHandle, u64),
            u64);
        refuse_heap_ops!(@op $backend, heap_purgeable_state, "heap_purgeable_state",
            (&fandhe_silicon_core::memory::HeapHandle),
            fandhe_silicon_core::memory::PurgeableState);
        refuse_heap_ops!(@op $backend, buffer_requirements, "buffer_requirements",
            (u64, fandhe_silicon_core::memory::BufferUsage),
            fandhe_silicon_core::memory::BufferRequirements);
        refuse_heap_ops!(@op $backend, dedicated_requirement, "dedicated_requirement",
            (u64, fandhe_silicon_core::memory::BufferUsage),
            fandhe_silicon_core::memory::DedicatedRequirement);

        /// ヒープを作らないので、手放す物が無い。
        fn release_heap(&self, _: fandhe_silicon_core::memory::HeapHandle) {}
    };
    (@op $backend:expr, $name:ident, $op:literal, ($($arg:ty),+), $ret:ty) => {
        /// 扱わない。
        fn $name(
            &self,
            $(_: $arg,)+
        ) -> Result<$ret, fandhe_silicon_core::error::ContractError> {
            self.check_not_lost()?;
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: $op,
                backend: $backend,
            })
        }
    };
}

/// `write_buffer_with` と、その確定の口を扱わず、どちらも `write_buffer_with` の `Unsupported` を返す。
/// `$backend` は背後実装の種類。
macro_rules! refuse_staging_write {
    ($backend:expr) => {
        /// 扱わない。
        fn write_buffer_with<'a>(
            &'a self,
            _: &'a fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: u64,
        ) -> Result<
            fandhe_silicon_core::memory::StagingWrite<'a>,
            fandhe_silicon_core::error::ContractError,
        > {
            self.check_not_lost()?;
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: "write_buffer_with",
                backend: $backend,
            })
        }

        /// 扱わない。
        fn finish_buffer_write(
            &self,
            _: &fandhe_silicon_core::memory::BufferHandle,
            _: u64,
            _: fandhe_silicon_core::memory::__BackendStagingRegion,
        ) -> Result<(), fandhe_silicon_core::error::ContractError> {
            self.check_not_lost()?;
            Err(fandhe_silicon_core::error::ContractError::Unsupported {
                op: "write_buffer_with",
                backend: $backend,
            })
        }
    };
}

/// 置き場を指定した確保の鍵の値。ほかの鍵は `None`。
///
/// `available` は、背後実装が `allocate_placed` を実行するか。実行しなければ `NotSupported`。
pub(crate) fn placement_query(available: bool, feature: FeatureId) -> Option<CapabilityQuery> {
    (feature == MEMORY_PLACEMENT).then_some(port_query(available))
}

/// ヒープの鍵の値。ほかの鍵は `None`。
///
/// `available` は、背後実装がヒープの操作を実行するか。実行しなければ `NotSupported`。
pub(crate) fn heap_query(available: bool, feature: FeatureId) -> Option<CapabilityQuery> {
    (feature == MEMORY_HEAP).then_some(port_query(available))
}

/// 契約の操作を実行するかで決まる鍵の値。
fn port_query(available: bool) -> CapabilityQuery {
    if available {
        fandhe_silicon_core::capability::CUSTOM_PORT_AVAILABLE
    } else {
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        }
    }
}

/// 中身を移す・助言する・捨てる 4 つの操作が、どれも `expected` の作る値を返すことを照らす。
#[cfg(test)]
pub(crate) fn assert_managed_memory_ops(
    memory: &dyn fandhe_silicon_core::memory::MemoryOps,
    buffer: &fandhe_silicon_core::memory::BufferHandle,
    expected: impl Fn(&'static str) -> fandhe_silicon_core::error::ContractError,
) {
    use fandhe_silicon_core::memory::{MemoryAdvice, MemoryLocation};
    let results = [
        (
            memory.prefetch_buffer(buffer, 0, 4, MemoryLocation::Device),
            "prefetch_buffer",
        ),
        (
            memory.advise_buffer(buffer, 0, 4, MemoryAdvice::ReadMostly),
            "advise_buffer",
        ),
        (memory.discard_buffer(buffer, 0, 4), "discard_buffer"),
        (
            memory.discard_and_prefetch_buffer(buffer, 0, 4, MemoryLocation::Host),
            "discard_and_prefetch_buffer",
        ),
    ];
    for (result, op) in results {
        assert_eq!(result, Err(expected(op)));
    }
}

/// 置き場つきの確保と、それに続く操作が、どれも `Unsupported` を返し、能力の鍵の答えが非対応であることを照らす。
#[cfg(test)]
#[cfg_attr(
    not(all(
        feature = "backend-vulkan",
        any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
    )),
    allow(dead_code)
)]
pub(crate) fn assert_placement_is_refused<D>(
    memory: &D,
    backend: fandhe_silicon_core::capability::BackendKind,
) where
    D: fandhe_silicon_core::memory::MemoryOps + fandhe_silicon_core::capability::Capabilities,
{
    use fandhe_silicon_core::capability::CapabilityLevel;
    use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
    use fandhe_silicon_core::memory::{
        AllocationDescriptor, BufferUsage, MEMORY_PLACEMENT, MemoryPlacement,
    };
    assert_eq!(memory.query(MEMORY_PLACEMENT), CapabilityLevel::Unsupported);
    let answer = memory.query_ex(MEMORY_PLACEMENT);
    assert_eq!(answer.level, CapabilityLevel::Unsupported);
    assert_eq!(
        answer.unsupported_reason,
        Some(UnsupportedReason::NotSupported)
    );
    let unsupported = |op| ContractError::Unsupported { op, backend };
    for placement in [
        MemoryPlacement::CpuVisible,
        MemoryPlacement::GpuOnly,
        MemoryPlacement::TileOnly,
        MemoryPlacement::Unified,
    ] {
        let desc = AllocationDescriptor::new(64, BufferUsage::STORAGE, placement);
        assert_eq!(
            memory.allocate_placed(&desc).map(drop),
            Err(unsupported("allocate_placed"))
        );
    }
    let buffer = memory.allocate(64, BufferUsage::STORAGE).expect("allocate");
    assert_eq!(
        memory.is_write_combined(&buffer),
        Err(unsupported("is_write_combined"))
    );
    assert_managed_memory_ops(memory, &buffer, unsupported);
    memory.free(buffer);
}

/// ヒープと大きさの問合せの操作が `Unsupported` を返し、能力の鍵の答えが非対応であることを照らす。
#[cfg(test)]
#[cfg_attr(
    not(any(
        all(
            feature = "backend-vulkan",
            any(not(target_vendor = "apple"), feature = "backend-vulkan-portability")
        ),
        feature = "backend-cuda"
    )),
    allow(dead_code)
)]
pub(crate) fn assert_heap_is_refused<D>(
    memory: &D,
    backend: fandhe_silicon_core::capability::BackendKind,
) where
    D: fandhe_silicon_core::memory::MemoryOps + fandhe_silicon_core::capability::Capabilities,
{
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::memory::{BufferUsage, HeapDescriptor, HeapHandle};
    assert_eq!(memory.query(MEMORY_HEAP), CapabilityLevel::Unsupported);
    let answer = memory.query_ex(MEMORY_HEAP);
    assert_eq!(answer.level, CapabilityLevel::Unsupported);
    assert_eq!(
        answer.unsupported_reason,
        Some(UnsupportedReason::NotSupported)
    );
    let usage = BufferUsage::STORAGE;
    let heap = HeapHandle::__backend_new(1, 1, 1);
    let results = [
        memory
            .create_heap(&HeapDescriptor::new(4096, usage))
            .map(drop),
        memory.place_buffer(&heap, 0, 64, usage).map(drop),
        memory.heap_max_available(&heap, 16).map(drop),
        memory.heap_purgeable_state(&heap).map(drop),
        memory.buffer_requirements(64, usage).map(drop),
        memory.dedicated_requirement(64, usage).map(drop),
    ];
    let ops = [
        "create_heap",
        "place_buffer",
        "heap_max_available",
        "heap_purgeable_state",
        "buffer_requirements",
        "dedicated_requirement",
    ];
    for (result, op) in results.into_iter().zip(ops) {
        assert_eq!(result, Err(ContractError::Unsupported { op, backend }));
    }
    memory.release_heap(heap);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fandhe_silicon_core::memory::RESIDENCY_SET;

    #[test]
    fn the_unified_key_keeps_a_failed_read_apart_from_not_supported() {
        let of = |unified| {
            unified_memory_query(unified, ManagedMemory::NoApi, UNIFIED_MEMORY)
                .expect("a listed key")
        };
        assert_eq!(of(Some(true)).level, CapabilityLevel::S2);
        assert_eq!(of(Some(false)).level, CapabilityLevel::Unsupported);
        assert_eq!(
            of(Some(false)).unsupported_reason,
            Some(UnsupportedReason::NotSupported)
        );
        assert_eq!(of(None).level, CapabilityLevel::S0);
        assert_eq!(of(None).unsupported_reason, None);
        let evidence = [Some(true), Some(false), None].map(|unified| of(unified).evidence);
        let read = Some(CapabilityEvidence::RuntimeApi);
        assert_eq!(evidence, [read, read, None]);
        for unified in [None, Some(false), Some(true)] {
            assert_eq!(
                unified_memory_query(unified, ManagedMemory::NoApi, RESIDENCY_SET),
                None
            );
        }
    }

    #[test]
    fn the_managed_keys_do_not_follow_the_unified_value() {
        for unified in [None, Some(false), Some(true)] {
            for &key in MANAGED_MEMORY_KEYS {
                let of = |managed| unified_memory_query(unified, managed, key).expect("listed");
                let no_api = of(ManagedMemory::NoApi);
                assert_eq!(no_api.level, CapabilityLevel::Unsupported);
                assert_eq!(no_api.unsupported_reason, Some(UnsupportedReason::NoApi));
                assert_eq!(of(ManagedMemory::Read(None)).level, CapabilityLevel::S0);
            }
        }
    }
}

#[cfg(test)]
mod managed_paradigm_tests {
    use super::{ManagedMemory, ManagedParadigm, managed_paradigm_of, unified_memory_query};
    use fandhe_silicon_core::capability::{CapabilityEvidence, CapabilityLevel};
    use fandhe_silicon_core::error::UnsupportedReason;
    use fandhe_silicon_core::memory::MANAGED_MEMORY_KEYS;

    // TASK-1816 のポインタ。
    #[test]
    fn the_paradigm_follows_the_three_attributes_and_never_guesses() {
        use ManagedParadigm::{ExplicitOnly, HardwareCoherent, Limited, SoftwareCoherent};
        let of = managed_paradigm_of;
        assert_eq!(of(Some(0), None, Some(7)), Some(Limited));
        assert_eq!(of(Some(1), Some(0), None), Some(ExplicitOnly));
        assert_eq!(of(Some(1), Some(1), Some(0)), Some(SoftwareCoherent));
        assert_eq!(of(Some(1), Some(1), Some(1)), Some(HardwareCoherent));
        for bad in [None, Some(2), Some(-1)] {
            assert_eq!(of(bad, Some(1), Some(1)), None, "{bad:?}");
            assert_eq!(of(Some(1), bad, Some(1)), None, "{bad:?}");
            assert_eq!(of(Some(1), Some(1), bad), None, "{bad:?}");
        }
    }

    // TASK-1816 のポインタ。
    #[test]
    fn exactly_the_key_of_the_read_paradigm_is_supported() {
        use ManagedParadigm::{ExplicitOnly, HardwareCoherent, Limited, SoftwareCoherent};
        // `MANAGED_MEMORY_KEYS` の並びと同じ順。
        let paradigms = [ExplicitOnly, SoftwareCoherent, HardwareCoherent, Limited];
        for (at, paradigm) in paradigms.into_iter().enumerate() {
            for (index, &key) in MANAGED_MEMORY_KEYS.iter().enumerate() {
                let q = unified_memory_query(None, ManagedMemory::Read(Some(paradigm)), key)
                    .expect("listed");
                let expected = if index == at {
                    (CapabilityLevel::S2, None)
                } else {
                    let reason = Some(UnsupportedReason::NotSupported);
                    (CapabilityLevel::Unsupported, reason)
                };
                let got = (q.level, q.unsupported_reason);
                assert_eq!(got, expected, "{paradigm:?} {index}");
                assert_eq!(q.evidence, Some(CapabilityEvidence::RuntimeApi));
            }
        }
    }
}

#[cfg(test)]
mod placement_query_tests {
    use super::{heap_query, placement_query};
    use fandhe_silicon_core::capability::CapabilityLevel;
    use fandhe_silicon_core::error::UnsupportedReason;
    use fandhe_silicon_core::memory::{MEMORY_HEAP, MEMORY_PLACEMENT, UNIFIED_MEMORY};

    // TASK-1817 のポインタ。
    #[test]
    fn the_heap_key_follows_whether_the_operations_run() {
        let off = heap_query(false, MEMORY_HEAP).expect("own key");
        assert_eq!(off.level, CapabilityLevel::Unsupported);
        assert_eq!(
            off.unsupported_reason,
            Some(UnsupportedReason::NotSupported)
        );
        let on = heap_query(true, MEMORY_HEAP).expect("own key");
        assert_eq!(on.unsupported_reason, None);
        assert_ne!(on.level, CapabilityLevel::Unsupported);
        assert_eq!(heap_query(true, MEMORY_PLACEMENT), None);
    }

    // TASK-1814 のポインタ。
    #[test]
    fn the_placement_key_follows_whether_the_operation_runs() {
        let off = placement_query(false, MEMORY_PLACEMENT).expect("own key");
        assert_eq!(off.level, CapabilityLevel::Unsupported);
        assert_eq!(
            off.unsupported_reason,
            Some(UnsupportedReason::NotSupported)
        );
        let on = placement_query(true, MEMORY_PLACEMENT).expect("own key");
        assert_eq!(on.unsupported_reason, None);
        assert_ne!(on.level, CapabilityLevel::Unsupported);
        assert_eq!(placement_query(true, UNIFIED_MEMORY), None);
    }
}

#[cfg(test)]
mod lost_device_tests {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::memory::{
        __BackendStagingRegion, AllocationDescriptor, BufferHandle, BufferUsage, HeapDescriptor,
        HeapHandle, MemoryAdvice, MemoryLocation, MemoryPlacement,
    };

    /// `check_not_lost` が決まった値を返す型。返しのマクロを、device の無い所で展開する。
    struct Probe {
        lost: bool,
    }

    impl Probe {
        fn check_not_lost(&self) -> Result<(), ContractError> {
            if self.lost {
                return Err(ContractError::DeviceLost { generation: 3 });
            }
            Ok(())
        }

        refuse_placed_allocation!(BackendKind::Vulkan);
        refuse_managed_memory_ops!(BackendKind::Vulkan);
        refuse_heap_ops!(BackendKind::Vulkan);
        refuse_staging_write!(BackendKind::Vulkan);
    }

    // TASK-2965 のポインタ。
    #[test]
    fn the_loss_is_returned_before_unsupported_for_the_staging_write() {
        let buffer = BufferHandle::__backend_new(1, 1, 1, 64, BufferUsage::UPLOAD);
        let lost = ContractError::DeviceLost { generation: 3 };
        let unsupported = ContractError::Unsupported {
            op: "write_buffer_with",
            backend: BackendKind::Vulkan,
        };
        for (probe, want) in [
            (Probe { lost: true }, lost),
            (Probe { lost: false }, unsupported),
        ] {
            let region = __BackendStagingRegion::new(4).expect("region");
            assert_eq!(
                probe.write_buffer_with(&buffer, 0, 4).err(),
                Some(want.clone())
            );
            assert_eq!(probe.finish_buffer_write(&buffer, 0, region), Err(want));
        }
    }

    // TASK-1817 のポインタ。
    #[test]
    fn the_loss_is_returned_before_unsupported_for_the_heap_operations() {
        let usage = BufferUsage::STORAGE;
        let answers = |probe: Probe| {
            let heap = HeapHandle::__backend_new(1, 1, 1);
            let answers = [
                probe.create_heap(&HeapDescriptor::new(4096, usage)).err(),
                probe.place_buffer(&heap, 0, 64, usage).err(),
                probe.heap_max_available(&heap, 16).err(),
                probe.heap_purgeable_state(&heap).err(),
                probe.buffer_requirements(64, usage).err(),
                probe.dedicated_requirement(64, usage).err(),
            ];
            probe.release_heap(heap);
            answers
        };
        for answer in answers(Probe { lost: true }) {
            assert_eq!(answer, Some(ContractError::DeviceLost { generation: 3 }));
        }
        let ops = [
            "create_heap",
            "place_buffer",
            "heap_max_available",
            "heap_purgeable_state",
            "buffer_requirements",
            "dedicated_requirement",
        ];
        for (answer, op) in answers(Probe { lost: false }).into_iter().zip(ops) {
            let backend = BackendKind::Vulkan;
            assert_eq!(answer, Some(ContractError::Unsupported { op, backend }));
        }
    }

    // TASK-1814 のポインタ。
    #[test]
    fn the_loss_is_returned_before_unsupported() {
        let buffer = BufferHandle::__backend_new(1, 1, 1, 64, BufferUsage::STORAGE);
        let placed =
            AllocationDescriptor::new(64, BufferUsage::STORAGE, MemoryPlacement::CpuVisible);
        let answers = |probe: Probe| {
            [
                probe.allocate_placed(&placed).err(),
                probe.is_write_combined(&buffer).err(),
                probe
                    .prefetch_buffer(&buffer, 0, 4, MemoryLocation::Device)
                    .err(),
                probe
                    .advise_buffer(&buffer, 0, 4, MemoryAdvice::ReadMostly)
                    .err(),
                probe.discard_buffer(&buffer, 0, 4).err(),
                probe
                    .discard_and_prefetch_buffer(&buffer, 0, 4, MemoryLocation::Host)
                    .err(),
            ]
        };
        for answer in answers(Probe { lost: true }) {
            assert_eq!(answer, Some(ContractError::DeviceLost { generation: 3 }));
        }
        let ops = [
            "allocate_placed",
            "is_write_combined",
            "prefetch_buffer",
            "advise_buffer",
            "discard_buffer",
            "discard_and_prefetch_buffer",
        ];
        for (answer, op) in answers(Probe { lost: false }).into_iter().zip(ops) {
            let backend = BackendKind::Vulkan;
            assert_eq!(answer, Some(ContractError::Unsupported { op, backend }));
        }
    }
}
