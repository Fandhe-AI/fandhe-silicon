//! 旗を持たせた包みの device が、WebGPU に無い操作と値だけを拒むことの公開テスト（TASK-2967 のポインタのみ）。
//!
//! 全 method を自分で持つ試験用の device を `__backend_with_flags` に通し、拒む操作が中へ届かないこと、
//! 拒まない操作が中の同じ method へ 1 回届くこと、旗なしでは何も変わらないことを、操作の表の総当たりで確かめる。

mod scoped_device;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, as_custom};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes};
use fandhe_silicon_core::execution::{
    BindingLayout, ComputePipelineOptions, CudaCOptions, MslFloatFunctions, MslMathMode,
    PipelineInput,
};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::memory::{
    AllocationDescriptor, BufferUsage, HeapDescriptor, MemoryPlacement,
};
use fandhe_silicon_core::pipeline_cache::PipelineCreationOptions;
use fandhe_silicon_core::pipeline_input_kind::{PipelineInputKind, PipelineInputKinds};
use fandhe_silicon_core::scoped_device::{
    __backend_scoped, __backend_unscoped, __backend_with_flags,
};
use fandhe_silicon_core::shader_runtime_checks::WgslOptions;

use scoped_device::{Counted, Log, failable, others};

const STRICT: InstanceFlags = InstanceFlags::STRICT_WEBGPU_COMPLIANCE;

/// 引数に依らず拒む操作と、`Unsupported` に載る名前。
const GATED_OPS: &[(&str, &str)] = &[
    #[cfg(feature = "hot-reload")]
    ("replace_pipeline", "replace_pipeline"),
    #[cfg(feature = "hot-reload")]
    ("replace_pipeline_checked", "replace_pipeline_checked"),
    ("pipeline_compile_info", "pipeline_compile_info"),
    ("pipeline_occupancy", "pipeline_occupancy"),
    ("pipeline_max_threads", "pipeline_max_threads"),
    ("dispatch_threads_ex", "dispatch_threads_ex"),
    ("create_cache", "create_cache"),
    ("create_external_texture", "create_external_texture"),
    ("pipeline_cache_data", "pipeline_cache_data"),
    (
        "create_pipeline_with_group_memory",
        "create_pipeline_with_group_memory",
    ),
    (
        "create_pipeline_with_subgroup_size",
        "create_pipeline_with_subgroup_size",
    ),
    // 表の行は cluster の大きさを付けて呼ぶ。
    ("dispatch_with_attributes", "dispatch_with_attributes"),
    ("QuerySetOps::write_timestamp", "write_timestamp"),
    ("record_complex", "record_complex"),
    ("create_residency_set", "create_residency_set"),
    ("residency_set_add", "residency_set_add"),
    ("residency_set_remove", "residency_set_remove"),
    ("residency_set_commit", "residency_set_commit"),
    ("set_residency_priority", "set_residency_priority"),
    ("set_residency_limit", "set_residency_limit"),
    ("create_heap", "create_heap"),
    ("place_buffer", "place_buffer"),
    ("heap_max_available", "heap_max_available"),
    ("heap_purgeable_state", "heap_purgeable_state"),
    ("buffer_requirements", "buffer_requirements"),
    ("dedicated_requirement", "dedicated_requirement"),
    // 表の行は、空でない集合の列を渡す。
    ("submit_with_residency_sets", "submit_with_residency_sets"),
    ("begin_capture", "begin_capture"),
    ("start_capture", "start_capture"),
    ("allocate_placed", "allocate_placed"),
    ("is_write_combined", "is_write_combined"),
    ("prefetch_buffer", "prefetch_buffer"),
    ("advise_buffer", "advise_buffer"),
    ("discard_buffer", "discard_buffer"),
    ("discard_and_prefetch_buffer", "discard_and_prefetch_buffer"),
    #[cfg(feature = "graphics")]
    ("GraphicsOps::write_timestamp", "write_timestamp"),
    // 表の行は `exportable` を立てて呼ぶ。
    #[cfg(feature = "ext-interop")]
    ("submit_exportable", "submit_exportable"),
    ("create_queue", "create_queue"),
];

/// 口が出ないので呼べない操作。
const INTEROP_OPS: &[&str] = &[
    "export_memory",
    "import_memory",
    "export_semaphore",
    "import_semaphore",
    "export_image",
    "import_image",
    "export_semaphore_timeline",
    "import_semaphore_timeline",
    "drm_format_modifiers",
    "drm_node",
    "export_ipc_event",
    "export_shared_event",
    "import_shared_event",
    "export_image_drm",
    "export_memory_dma_buf",
    "export_memory_shareable",
];

/// provider と同じ形に包んだ device へ旗を持たせる。
fn flagged(flags: InstanceFlags) -> (Box<dyn Device>, Log) {
    let (inner, ops, _) = Counted::new(None);
    let device = __backend_with_flags(__backend_scoped(Box::new(inner)), flags);
    (device, ops)
}

fn unsupported(op: &'static str) -> ContractError {
    ContractError::Unsupported {
        op,
        backend: BackendKind::Vulkan,
    }
}

/// 12 種類の入力。
fn inputs() -> Vec<PipelineInput<'static>> {
    vec![
        PipelineInput::Msl {
            source: "s",
            entry_point: "main",
        },
        PipelineInput::SpirV {
            words: &[0x0723_0203],
            entry_point: "main",
        },
        PipelineInput::CudaC {
            source: "s",
            entry_point: "main",
        },
        PipelineInput::Ptx {
            source: "s",
            entry_point: "main",
        },
        PipelineInput::Dxil {
            bytes: b"DXBC",
            entry_point: "main",
        },
        PipelineInput::Wgsl {
            source: "s",
            entry_point: "main",
        },
        PipelineInput::MslSpecialized {
            source: "s",
            entry_point: "main",
            function_constants: &[],
        },
        PipelineInput::MslWithOptions {
            source: "s",
            entry_point: "main",
            math_mode: MslMathMode::Safe,
        },
        PipelineInput::MslSpecializedWithOptions {
            source: "s",
            entry_point: "main",
            function_constants: &[],
            math_mode: MslMathMode::Safe,
            float_functions: MslFloatFunctions::Precise,
        },
        PipelineInput::CudaCWithOptions {
            source: "s",
            entry_point: "main",
            options: CudaCOptions::new(),
        },
        PipelineInput::WgslWithOptions {
            source: "s",
            entry_point: "main",
            options: WgslOptions::new(),
        },
        PipelineInput::Metallib {
            bytes: b"MTLB",
            entry_point: "main",
        },
    ]
}

fn wgsl(input: &PipelineInput<'_>) -> bool {
    matches!(
        input,
        PipelineInput::Wgsl { .. } | PipelineInput::WgslWithOptions { .. }
    )
}

// DEV-234
#[test]
fn strict_rejects_only_the_listed_operations_before_the_inner_device() {
    let (device, ops) = flagged(STRICT);
    let (mut gated, mut hidden) = (0, 0);
    for (name, call) in failable() {
        if INTEROP_OPS.contains(&name) {
            hidden += 1;
            continue;
        }
        ops.borrow_mut().clear();
        let result = call(&*device);
        match GATED_OPS.iter().find(|(row, _)| *row == name) {
            Some((_, op)) => {
                assert_eq!(result, Err(unsupported(op)), "{name}");
                assert!(ops.borrow().is_empty(), "{name} reached the inner device");
                gated += 1;
            }
            None => {
                assert_eq!(result, Ok(()), "{name}");
                assert_eq!(*ops.borrow(), vec![name]);
            }
        }
    }
    assert_eq!(gated, GATED_OPS.len());
    let expected = 13 * usize::from(cfg!(feature = "ext-interop"))
        + 3 * usize::from(cfg!(all(feature = "ext-interop", unix)));
    assert_eq!(hidden, expected);
    for (name, call) in others() {
        ops.borrow_mut().clear();
        call(&*device);
        // エラーを返せない口なので、拒む代わりに中へ届けずに `None` を返す。
        let hidden = name == "pending_pipeline_release_count";
        let reached = if hidden { Vec::new() } else { vec![name] };
        assert_eq!(*ops.borrow(), reached, "{name}");
    }
}

/// 旗があっても、何も指定しない組は中へ届き、どれか 1 つでも指定した組は届かない。
#[test]
fn strict_rejects_every_launch_attribute_and_passes_an_empty_set() {
    use fandhe_silicon_core::execution::{CommandEncoder, PipelineHandle};
    use fandhe_silicon_core::launch_attributes::LaunchAttributes;

    let (device, ops) = flagged(STRICT);
    let none = LaunchAttributes::new();
    for attributes in [
        none.with_cluster_size([1, 1, 1]),
        none.with_cooperative(),
        none,
    ] {
        ops.borrow_mut().clear();
        let result = device.queue().dispatch_with_attributes(
            &mut CommandEncoder::__backend_new(1, None),
            &PipelineHandle::__backend_new(1, 1),
            &[],
            &[],
            [1, 1, 1],
            [1, 1, 1],
            &[],
            &attributes,
        );
        if attributes == none {
            assert_eq!(result, Ok(()));
            assert_eq!(*ops.borrow(), ["dispatch_with_attributes"]);
        } else {
            assert_eq!(result, Err(unsupported("dispatch_with_attributes")));
            assert!(ops.borrow().is_empty(), "{attributes:?}");
        }
    }
}

// DEV-234
/// 置き場を指定した確保は、置き場にも用途にも依らず中へ届かない。用途の組だけの照らしでは、この試験は通らない。
#[test]
fn strict_rejects_a_placed_allocation_of_any_placement_and_usage() {
    let (device, ops) = flagged(STRICT);
    for placement in [
        MemoryPlacement::CpuVisible,
        MemoryPlacement::GpuOnly,
        MemoryPlacement::TileOnly,
        MemoryPlacement::Unified,
    ] {
        for usage in [
            BufferUsage::STORAGE,
            BufferUsage::MAP_READ | BufferUsage::STORAGE,
        ] {
            let desc = AllocationDescriptor::new(4, usage, placement);
            assert_eq!(
                device.memory().allocate_placed(&desc).map(drop),
                Err(unsupported("allocate_placed")),
                "{placement:?} {usage:?}"
            );
        }
    }
    assert!(ops.borrow().is_empty());
}

/// ヒープの作成と配置は、用途に依らず中へ届かない（TASK-1817 のポインタ）。
#[test]
fn strict_rejects_a_heap_of_any_usage() {
    let (device, ops) = flagged(STRICT);
    let heap = scoped_device::heap_handle();
    for usage in [
        BufferUsage::STORAGE,
        BufferUsage::EXPORTABLE,
        BufferUsage::MAP_READ | BufferUsage::STORAGE,
    ] {
        let desc = HeapDescriptor::new(64, usage);
        assert_eq!(
            device.memory().create_heap(&desc).map(drop),
            Err(unsupported("create_heap")),
            "{usage:?}"
        );
        assert_eq!(
            device.memory().place_buffer(&heap, 0, 8, usage).map(drop),
            Err(unsupported("place_buffer")),
            "{usage:?}"
        );
    }
    assert!(ops.borrow().is_empty());
}

// DEV-234
#[test]
fn without_the_strict_flag_nothing_changes() {
    for flags in [
        InstanceFlags::empty(),
        InstanceFlags::all().difference(STRICT),
    ] {
        let (device, ops) = flagged(flags);
        for (name, call) in failable() {
            ops.borrow_mut().clear();
            assert_eq!(call(&*device), Ok(()), "{flags:?} {name}");
            assert_eq!(*ops.borrow(), vec![name], "{flags:?}");
        }
        for input in inputs() {
            let made = device
                .compute()
                .unwrap()
                .create_pipeline(input, &BindingLayout::new(vec![0]));
            assert!(made.is_ok(), "{flags:?}");
        }
        let all = BufferUsage::EXPORTABLE
            | BufferUsage::EXPORTABLE_DMA_BUF
            | BufferUsage::BLAS_INPUT
            | BufferUsage::TLAS_INPUT;
        assert!(device.memory().allocate(8, all).is_ok(), "{flags:?}");
        assert!(
            device
                .accepted_pipeline_inputs()
                .contains(PipelineInputKind::Msl),
            "{flags:?}"
        );
        #[cfg(feature = "ext-interop")]
        assert!(device.external_interop().is_some(), "{flags:?}");
    }
}

// DEV-234
#[test]
fn strict_accepts_only_wgsl_in_every_compute_pipeline_operation() {
    type Create = fn(&dyn Device, PipelineInput<'_>) -> Result<(), ContractError>;
    let rows: [(&'static str, Create); 9] = [
        ("create_pipeline", |d, i| {
            let ops = d.compute().unwrap();
            ops.create_pipeline(i, &BindingLayout::new(vec![0]))
                .map(drop)
        }),
        ("create_pipeline_checked", |d, i| {
            let ops = d.compute().unwrap();
            ops.create_pipeline_checked(i, &BindingLayout::new(vec![0]), &[])
                .map(drop)
        }),
        ("create_pipeline_with_requirements", |d, i| {
            let ops = d.compute().unwrap();
            ops.create_pipeline_with_requirements(i, &BindingLayout::new(vec![0]), &[])
                .map(drop)
        }),
        ("create_pipeline_checked_with_requirements", |d, i| {
            let ops = d.compute().unwrap();
            let layout = BindingLayout::new(vec![0]);
            ops.create_pipeline_checked_with_requirements(i, &layout, &[], &[])
                .map(drop)
        }),
        ("create_pipeline_reported", |d, i| {
            let ops = d.compute().unwrap();
            let options = PipelineCreationOptions::new();
            ops.create_pipeline_reported(i, &BindingLayout::new(vec![0]), &options)
                .map(drop)
        }),
        ("create_pipeline_with_options", |d, i| {
            let ops = d.compute().unwrap();
            let options = ComputePipelineOptions::new(false);
            ops.create_pipeline_with_options(i, &BindingLayout::new(vec![0]), &options)
                .map(drop)
        }),
        ("create_pipeline_checked_with_options", |d, i| {
            let ops = d.compute().unwrap();
            let options = ComputePipelineOptions::new(true);
            ops.create_pipeline_checked_with_options(i, &BindingLayout::new(vec![0]), &[], &options)
                .map(drop)
        }),
        ("compile_diagnostics", |d, i| {
            let ops = d.compute().unwrap();
            ops.compile_diagnostics(i, &BindingLayout::new(vec![0]))
                .map(drop)
        }),
        ("begin_create_pipeline", |d, i| {
            let ops = d.compute().unwrap();
            ops.begin_create_pipeline(i, &BindingLayout::new(vec![0]))
                .map(drop)
        }),
    ];
    let (device, ops) = flagged(STRICT);
    for (name, create) in rows {
        let mut accepted = 0;
        for input in inputs() {
            let kind = input.kind();
            let expected = wgsl(&input);
            accepted += usize::from(expected);
            ops.borrow_mut().clear();
            let result = create(&*device, input);
            if expected {
                assert_eq!(result, Ok(()), "{name} {kind:?}");
                assert_eq!(*ops.borrow(), vec![name], "{kind:?}");
            } else {
                assert_eq!(result, Err(unsupported(name)), "{name} {kind:?}");
                assert!(ops.borrow().is_empty(), "{name} {kind:?}");
            }
        }
        assert_eq!(accepted, 2, "{name}");
    }
    for input in inputs() {
        ops.borrow_mut().clear();
        let key = device.compute().unwrap().pipeline_cache_key(&input, true);
        let expected = wgsl(&input);
        assert!(expected || key.is_none(), "{:?}", input.kind());
        assert_eq!(ops.borrow().len(), usize::from(expected));
    }
}

/// 検証の指定を添える作成は、`Default` なら WGSL だけ中へ届き、`Enabled` は WGSL でも届かない。
/// 旗が無ければ `Enabled` も届く。
#[cfg(feature = "shader-validation")]
#[test]
fn strict_gates_the_enabled_shader_validation() {
    use fandhe_silicon_core::execution::PipelineShaderValidation::{Default, Enabled};

    let layout = BindingLayout::new(vec![0]);
    for (flags, strict) in [(STRICT, true), (InstanceFlags::empty(), false)] {
        let (device, ops) = flagged(flags);
        let compute = device.compute().unwrap();
        for (validation, checked) in [Default, Enabled]
            .into_iter()
            .flat_map(|v| [(v, false), (v, true)])
        {
            let name = if checked {
                "create_pipeline_checked_with_validation"
            } else {
                "create_pipeline_with_validation"
            };
            for input in inputs() {
                let kind = input.kind();
                let passes = !strict || (validation == Default && wgsl(&input));
                ops.borrow_mut().clear();
                let result = if checked {
                    compute.create_pipeline_checked_with_validation(input, &layout, &[], validation)
                } else {
                    compute.create_pipeline_with_validation(input, &layout, validation)
                }
                .map(drop);
                if passes {
                    assert_eq!(result, Ok(()), "{name} {kind:?}");
                    assert_eq!(*ops.borrow(), vec![name], "{kind:?}");
                } else {
                    assert_eq!(result, Err(unsupported(name)), "{name} {kind:?}");
                    assert!(ops.borrow().is_empty(), "{name} {kind:?}");
                }
            }
        }
    }
}

/// 差し替えの 3 つの操作は、旗があると WGSL でも中へ届かない。旗が無ければ、どの入力でも届く。
#[cfg(feature = "hot-reload")]
#[test]
fn strict_gates_the_pipeline_replacement() {
    use fandhe_silicon_core::execution::PipelineHandle;

    for (flags, strict) in [(STRICT, true), (InstanceFlags::empty(), false)] {
        let (device, ops) = flagged(flags);
        let compute = device.compute().unwrap();
        let mut pipeline = PipelineHandle::__backend_new(51, 11);
        for checked in [false, true] {
            let name = if checked {
                "replace_pipeline_checked"
            } else {
                "replace_pipeline"
            };
            for input in inputs() {
                let kind = input.kind();
                ops.borrow_mut().clear();
                let result = if checked {
                    compute.replace_pipeline_checked(&mut pipeline, input, &[])
                } else {
                    compute.replace_pipeline(&mut pipeline, input)
                };
                if strict {
                    assert_eq!(result, Err(unsupported(name)), "{name} {kind:?}");
                    assert!(ops.borrow().is_empty(), "{name} {kind:?}");
                } else {
                    assert_eq!(result, Ok(()), "{name} {kind:?}");
                    assert_eq!(*ops.borrow(), vec![name], "{kind:?}");
                }
            }
        }
        ops.borrow_mut().clear();
        let count = compute.pending_pipeline_release_count();
        assert_eq!(count, (!strict).then_some(63));
        assert_eq!(ops.borrow().len(), usize::from(!strict));
    }
}

/// 入れ物を渡す作成は、WGSL でも中へ届かない。旗が無ければ届く。
#[test]
fn strict_rejects_a_pipeline_cache_even_for_wgsl() {
    let cache = scoped_device::pipeline_cache(4);
    let mut options = PipelineCreationOptions::new();
    options.cache = Some(&cache);
    for (flags, passes) in [(STRICT, false), (InstanceFlags::empty(), true)] {
        let (device, ops) = flagged(flags);
        let result = device
            .compute()
            .unwrap()
            .create_pipeline_reported(
                PipelineInput::Wgsl {
                    source: "s",
                    entry_point: "main",
                },
                &BindingLayout::new(vec![0]),
                &options,
            )
            .map(drop);
        if passes {
            assert_eq!(result, Ok(()));
            assert_eq!(*ops.borrow(), vec!["create_pipeline_reported"]);
        } else {
            assert_eq!(result, Err(unsupported("create_pipeline_reported")));
            assert!(ops.borrow().is_empty());
        }
    }
}

// DEV-234
#[cfg(feature = "graphics")]
#[test]
fn strict_checks_both_stages_of_a_render_pipeline() {
    use fandhe_silicon_core::graphics::{DepthFormat, GraphicsOps};

    type Create =
        fn(&dyn GraphicsOps, PipelineInput<'_>, PipelineInput<'_>) -> Result<(), ContractError>;
    let rows: [(&'static str, Create); 4] = [
        ("create_render_pipeline", |g, vs, fs| {
            g.create_render_pipeline(vs, fs, &BindingLayout::new(vec![0]))
                .map(drop)
        }),
        ("create_render_pipeline_with_depth", |g, vs, fs| {
            let layout = BindingLayout::new(vec![0]);
            g.create_render_pipeline_with_depth(vs, fs, &layout, DepthFormat::Depth32Float)
                .map(drop)
        }),
        ("create_render_pipeline_with_requirements", |g, vs, fs| {
            g.create_render_pipeline_with_requirements(vs, fs, &BindingLayout::new(vec![0]), &[])
                .map(drop)
        }),
        (
            "create_render_pipeline_with_depth_and_requirements",
            |g, vs, fs| {
                g.create_render_pipeline_with_depth_and_requirements(
                    vs,
                    fs,
                    &BindingLayout::new(vec![0]),
                    DepthFormat::Depth32Float,
                    &[],
                )
                .map(drop)
            },
        ),
    ];
    let (device, ops) = flagged(STRICT);
    let msl = || PipelineInput::Msl {
        source: "s",
        entry_point: "main",
    };
    let wgsl = || PipelineInput::Wgsl {
        source: "s",
        entry_point: "main",
    };
    for (name, create) in rows {
        let gfx = device.graphics().unwrap();
        ops.borrow_mut().clear();
        assert_eq!(create(gfx, msl(), wgsl()), Err(unsupported(name)));
        assert_eq!(create(gfx, wgsl(), msl()), Err(unsupported(name)));
        assert!(ops.borrow().is_empty(), "{name}");
        assert_eq!(create(gfx, wgsl(), wgsl()), Ok(()), "{name}");
        assert_eq!(*ops.borrow(), vec![name]);
    }
}

// DEV-234
#[cfg(feature = "graphics")]
#[test]
fn strict_checks_the_modules_of_a_render_pipeline_descriptor() {
    use fandhe_silicon_core::graphics::{
        FragmentState, RenderPipelineDescriptor, ShaderModuleSource, VertexState,
    };

    const OP: &str = "create_render_pipeline_with_descriptor";
    let msl = || ShaderModuleSource::Msl { source: "s" };
    let wgsl = || ShaderModuleSource::Wgsl { source: "s" };
    let create = |device: &dyn Device, vs, fs: Option<ShaderModuleSource<'static>>| {
        let mut desc = RenderPipelineDescriptor::new(VertexState::new(vs));
        desc.fragment = fs.map(FragmentState::new);
        device
            .graphics()
            .unwrap()
            .create_render_pipeline_with_descriptor(&desc)
            .map(drop)
    };

    let (device, ops) = flagged(STRICT);
    ops.borrow_mut().clear();
    for (vs, fs) in [(msl(), Some(wgsl())), (wgsl(), Some(msl())), (msl(), None)] {
        assert_eq!(create(&*device, vs, fs), Err(unsupported(OP)));
    }
    assert!(ops.borrow().is_empty());
    for fs in [Some(wgsl()), None] {
        ops.borrow_mut().clear();
        assert_eq!(create(&*device, wgsl(), fs), Ok(()));
        assert_eq!(*ops.borrow(), vec![OP]);
    }

    let (device, ops) = flagged(InstanceFlags::empty());
    ops.borrow_mut().clear();
    assert_eq!(create(&*device, msl(), Some(msl())), Ok(()));
    assert_eq!(*ops.borrow(), vec![OP]);
}

// DEV-234
#[test]
fn strict_lists_only_the_wgsl_kinds_as_accepted() {
    let (device, _) = flagged(STRICT);
    assert_eq!(
        device.accepted_pipeline_inputs(),
        PipelineInputKinds::new()
            .with(PipelineInputKind::Wgsl)
            .with(PipelineInputKind::WgslWithOptions)
    );
}

// DEV-234
#[test]
fn strict_rejects_the_four_usages_webgpu_does_not_have() {
    let rows = [
        (BufferUsage::STORAGE, true),
        (BufferUsage::UPLOAD, true),
        (BufferUsage::DOWNLOAD, true),
        (BufferUsage::VERTEX, true),
        (BufferUsage::INDEX, true),
        (BufferUsage::UNIFORM, true),
        (BufferUsage::EXPORTABLE, false),
        (BufferUsage::MAP_READ, true),
        (BufferUsage::MAP_WRITE, true),
        (BufferUsage::INDIRECT, true),
        (BufferUsage::QUERY_RESOLVE, true),
        (BufferUsage::BLAS_INPUT, false),
        (BufferUsage::TLAS_INPUT, false),
        (BufferUsage::EXPORTABLE_DMA_BUF, false),
    ];
    let (device, ops) = flagged(STRICT);
    for (usage, accepted) in rows {
        // 対応付けの用途は `STORAGE` と併用できない。
        let maps = [BufferUsage::MAP_READ, BufferUsage::MAP_WRITE].contains(&usage);
        for (usage, accepted) in [
            (usage, accepted),
            (usage | BufferUsage::STORAGE, accepted && !maps),
        ] {
            ops.borrow_mut().clear();
            let result = device.memory().allocate(8, usage).map(drop);
            if accepted {
                assert_eq!(result, Ok(()), "{usage:?}");
                assert_eq!(*ops.borrow(), vec!["allocate"]);
            } else {
                assert_eq!(result, Err(unsupported("allocate")), "{usage:?}");
                assert!(ops.borrow().is_empty(), "{usage:?}");
            }
            ops.borrow_mut().clear();
            let result = device.memory().allocate_transient(8, usage).map(drop);
            if accepted {
                assert_eq!(result, Ok(()), "{usage:?}");
                assert_eq!(*ops.borrow(), vec!["allocate_transient"]);
            } else {
                assert_eq!(result, Err(unsupported("allocate_transient")), "{usage:?}");
                assert!(ops.borrow().is_empty(), "{usage:?}");
            }
        }
    }
}

#[test]
fn strict_accepts_only_the_four_mapping_usages_webgpu_has() {
    let accepted = [
        BufferUsage::MAP_READ,
        BufferUsage::MAP_READ | BufferUsage::UPLOAD,
        BufferUsage::MAP_WRITE,
        BufferUsage::MAP_WRITE | BufferUsage::DOWNLOAD,
    ];
    let single = [
        BufferUsage::STORAGE,
        BufferUsage::UPLOAD,
        BufferUsage::DOWNLOAD,
        BufferUsage::VERTEX,
        BufferUsage::INDEX,
        BufferUsage::UNIFORM,
        BufferUsage::EXPORTABLE,
        BufferUsage::MAP_READ,
        BufferUsage::MAP_WRITE,
        BufferUsage::INDIRECT,
        BufferUsage::QUERY_RESOLVE,
        BufferUsage::BLAS_INPUT,
        BufferUsage::TLAS_INPUT,
        BufferUsage::EXPORTABLE_DMA_BUF,
    ];
    let (strict, ops) = flagged(STRICT);
    let (plain, _) = flagged(InstanceFlags::empty());
    let (mut passed, mut refused) = (0, 0);
    for bits in 0..1_u32 << single.len() {
        let chosen = single
            .iter()
            .enumerate()
            .filter(|(i, _)| bits >> i & 1 == 1);
        let usage = chosen.fold(BufferUsage::empty(), |all, (_, usage)| all | *usage);
        if !usage.contains(BufferUsage::MAP_READ) && !usage.contains(BufferUsage::MAP_WRITE) {
            continue;
        }
        ops.borrow_mut().clear();
        let result = strict.memory().allocate(8, usage).map(drop);
        if accepted.contains(&usage) {
            assert_eq!(result, Ok(()), "{usage:?}");
            passed += 1;
        } else {
            assert_eq!(result, Err(unsupported("allocate")), "{usage:?}");
            assert!(ops.borrow().is_empty(), "{usage:?}");
            refused += 1;
        }
        assert!(plain.memory().allocate(8, usage).is_ok(), "{usage:?}");
        ops.borrow_mut().clear();
        let transient = strict.memory().allocate_transient(8, usage).map(drop);
        if accepted.contains(&usage) {
            assert_eq!(transient, Ok(()), "{usage:?}");
        } else {
            assert_eq!(
                transient,
                Err(unsupported("allocate_transient")),
                "{usage:?}"
            );
            assert!(ops.borrow().is_empty(), "{usage:?}");
        }
    }
    assert_eq!((passed, refused), (4, 3 * (1 << 12) - 4));
}

// DEV-234
#[cfg(feature = "ext-interop")]
#[test]
fn strict_hides_the_external_interop_port() {
    let (device, ops) = flagged(STRICT);
    assert!(device.external_interop().is_none());
    assert!(device.physical_gpu_id().is_some());
    let encoder = device.queue().create_encoder();
    ops.borrow_mut().clear();
    assert!(
        device
            .queue()
            .submit_exportable(encoder, &[], false)
            .is_ok()
    );
    assert_eq!(*ops.borrow(), vec!["submit_exportable"]);
}

// DEV-174
#[test]
fn a_strict_rejection_is_copied_into_the_matching_scope() {
    let (device, _) = flagged(STRICT);
    let error = unsupported("allocate");
    let scope = device.errors().push_error_scope(ErrorFilter::Validation);
    let result = device.memory().allocate(8, BufferUsage::EXPORTABLE);
    assert_eq!(result.err(), Some(error.clone()));
    assert_eq!(scope.pop(), Ok(Some(error)));
}

// DEV-234
#[test]
fn the_flag_keeps_a_single_wrapper() {
    let (inner, _, _) = Counted::new(None);
    let scoped = __backend_with_flags(__backend_scoped(Box::new(inner)), STRICT);
    assert!(as_custom::<Counted>(__backend_unscoped(&*scoped)).is_some());

    let (inner, _, _) = Counted::new(None);
    let plain = __backend_with_flags(Box::new(inner), STRICT);
    assert!(as_custom::<Counted>(&*plain).is_none());
    assert!(as_custom::<Counted>(__backend_unscoped(&*plain)).is_some());

    let (inner, _, _) = Counted::new(None);
    let open = __backend_with_flags(Box::new(inner), InstanceFlags::DEBUG);
    assert!(as_custom::<Counted>(&*open).is_some());
}

#[test]
fn strict_accepts_a_submission_without_residency_sets() {
    let (device, ops) = flagged(STRICT);
    let commands = vec![device.queue().create_encoder()];
    ops.borrow_mut().clear();
    let result = device
        .queue()
        .submit_with_residency_sets(commands, &[], &[], &[]);
    assert_eq!(result.map(|t| t.sequence), Ok(105));
    assert_eq!(*ops.borrow(), vec!["submit_with_residency_sets"]);
}
