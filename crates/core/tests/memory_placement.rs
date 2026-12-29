//! 置き場の値・記述子・組の検査と、統合メモリの能力の鍵を、別の crate から公開のパスだけで確かめる公開テスト（TASK-1814 のポインタ）。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::memory::{
    AllocationDescriptor, BufferUsage, MANAGED_MEMORY_EXPLICIT_ONLY,
    MANAGED_MEMORY_HARDWARE_COHERENT, MANAGED_MEMORY_KEYS, MANAGED_MEMORY_LIMITED,
    MANAGED_MEMORY_SOFTWARE_COHERENT, MEMORY_HEAP, MEMORY_PLACEMENT, MemoryPlacement,
    RESIDENCY_CAPABILITY_KEYS, UNIFIED_MEMORY, validate_placement,
};

const PLACEMENTS: [MemoryPlacement; 4] = [
    MemoryPlacement::CpuVisible,
    MemoryPlacement::GpuOnly,
    MemoryPlacement::TileOnly,
    MemoryPlacement::Unified,
];

/// 用途の 14 値と、ホストの経路を持つか。
const USAGES: [(BufferUsage, bool); 14] = [
    (BufferUsage::STORAGE, false),
    (BufferUsage::UPLOAD, true),
    (BufferUsage::DOWNLOAD, true),
    (BufferUsage::VERTEX, false),
    (BufferUsage::INDEX, false),
    (BufferUsage::UNIFORM, false),
    (BufferUsage::EXPORTABLE, false),
    (BufferUsage::MAP_READ, true),
    (BufferUsage::MAP_WRITE, true),
    (BufferUsage::INDIRECT, false),
    (BufferUsage::QUERY_RESOLVE, false),
    (BufferUsage::BLAS_INPUT, false),
    (BufferUsage::TLAS_INPUT, false),
    (BufferUsage::EXPORTABLE_DMA_BUF, false),
];

fn is_refused(desc: &AllocationDescriptor) -> bool {
    match validate_placement(desc) {
        Ok(()) => false,
        Err(ContractError::InvalidArgument(_)) => true,
        Err(other) => panic!("{desc:?}: {other:?}"),
    }
}

#[test]
fn the_descriptor_keeps_what_it_was_given() {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD;
    let desc = AllocationDescriptor::new(48, usage, MemoryPlacement::Unified);
    assert_eq!(desc.byte_len(), 48);
    assert_eq!(desc.usage(), usage);
    assert_eq!(desc.placement(), MemoryPlacement::Unified);
    assert!(!desc.write_combined());
    let combined = desc.with_write_combined(true);
    assert!(combined.write_combined());
    assert_eq!(combined.with_write_combined(false), desc);
}

#[test]
fn only_a_gpu_only_placement_refuses_usages_with_a_host_path() {
    for placement in PLACEMENTS {
        for (usage, host_path) in USAGES {
            for usage in [usage, usage | BufferUsage::STORAGE] {
                let desc = AllocationDescriptor::new(16, usage, placement);
                let expected = placement == MemoryPlacement::GpuOnly && host_path;
                assert_eq!(is_refused(&desc), expected, "{desc:?}");
            }
        }
    }
}

#[test]
fn write_combined_needs_a_cpu_visible_placement() {
    for placement in PLACEMENTS {
        let desc = AllocationDescriptor::new(16, BufferUsage::STORAGE, placement);
        assert!(!is_refused(&desc), "{desc:?}");
        let combined = desc.with_write_combined(true);
        assert_eq!(is_refused(&combined), !placement.is_cpu_visible());
    }
    assert_eq!(
        PLACEMENTS.map(MemoryPlacement::is_cpu_visible),
        [true, false, false, true]
    );
}

#[test]
fn the_unified_memory_keys_have_fixed_names_and_order() {
    assert_eq!(UNIFIED_MEMORY.0, "cap:UNIFIED_MEMORY");
    let named = [
        MANAGED_MEMORY_EXPLICIT_ONLY,
        MANAGED_MEMORY_SOFTWARE_COHERENT,
        MANAGED_MEMORY_HARDWARE_COHERENT,
        MANAGED_MEMORY_LIMITED,
    ];
    assert_eq!(MANAGED_MEMORY_KEYS, named);
    assert_eq!(
        named.map(|key| key.0),
        [
            "cap:MANAGED_MEMORY_EXPLICIT_ONLY",
            "cap:MANAGED_MEMORY_SOFTWARE_COHERENT",
            "cap:MANAGED_MEMORY_HARDWARE_COHERENT",
            "cap:MANAGED_MEMORY_LIMITED",
        ]
    );
    assert!(!MANAGED_MEMORY_KEYS.contains(&UNIFIED_MEMORY));
    assert_eq!(MEMORY_PLACEMENT.0, "cap:MEMORY_PLACEMENT");
    assert!(MEMORY_PLACEMENT != UNIFIED_MEMORY);
    assert!(!MANAGED_MEMORY_KEYS.contains(&MEMORY_PLACEMENT));
    assert!(!RESIDENCY_CAPABILITY_KEYS.contains(&MEMORY_PLACEMENT));
    // TASK-1817 のポインタ。
    assert_eq!(MEMORY_HEAP.0, "cap:MEMORY_HEAP");
    assert!(MEMORY_HEAP != UNIFIED_MEMORY && MEMORY_HEAP != MEMORY_PLACEMENT);
    assert!(!MANAGED_MEMORY_KEYS.contains(&MEMORY_HEAP));
    assert!(!RESIDENCY_CAPABILITY_KEYS.contains(&MEMORY_HEAP));
    for key in RESIDENCY_CAPABILITY_KEYS {
        assert!(!MANAGED_MEMORY_KEYS.contains(key) && *key != UNIFIED_MEMORY);
    }
}
