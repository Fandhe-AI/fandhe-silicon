//! 置き場つきの確保と、それに続く操作を扱わない背後実装の、`Unsupported` の返し（TASK-1814 のポインタ）。
//!
//! `impl MemoryOps for ...` の中で呼ぶマクロを置く。下位の API を呼ばず、状態を変えない。
//! device を失った後は、呼び出し側の `check_not_lost` の `DeviceLost` が先に返る。

/// `allocate_placed`・`is_write_combined` を `Unsupported` で返す。`$backend` は背後実装の種類。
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

/// 置き場を指定した確保の鍵の値。ほかの鍵は `None`。
///
/// `available` は、背後実装が `allocate_placed` を実行するか。実行しなければ `NotSupported`。
pub(crate) fn placement_query(
    available: bool,
    feature: fandhe_silicon_core::capability::FeatureId,
) -> Option<fandhe_silicon_core::capability::CapabilityQuery> {
    use fandhe_silicon_core::capability::{CapabilityLevel, CapabilityQuery};
    use fandhe_silicon_core::error::UnsupportedReason;
    (feature == fandhe_silicon_core::memory::MEMORY_PLACEMENT).then_some(if available {
        fandhe_silicon_core::capability::CUSTOM_PORT_AVAILABLE
    } else {
        CapabilityQuery {
            level: CapabilityLevel::Unsupported,
            unsupported_reason: Some(UnsupportedReason::NotSupported),
            evidence: None,
        }
    })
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

#[cfg(test)]
mod placement_query_tests {
    use super::placement_query;
    use fandhe_silicon_core::capability::CapabilityLevel;
    use fandhe_silicon_core::error::UnsupportedReason;
    use fandhe_silicon_core::memory::{MEMORY_PLACEMENT, UNIFIED_MEMORY};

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
        AllocationDescriptor, BufferHandle, BufferUsage, MemoryAdvice, MemoryLocation,
        MemoryPlacement,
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
