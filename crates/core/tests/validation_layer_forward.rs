//! 検証の層の転送の公開テスト（TASK-1563 のポインタのみ）。
//!
//! 全 method を自分で持つ試験用の device を `ValidationLayer` で包み、`Capabilities`・`Device` の全 method が
//! 中の同じ method へ渡ること、値が変わらないこと、`destroy` が中へ届くこと、包みを外せることを確かめる。機材には触れない。

mod scoped_device;

use fandhe_silicon_core::capability::{BackendKind, Capabilities, CapabilityLevel, FeatureId};
use fandhe_silicon_core::device::{Device, DeviceOwnership, as_custom};
use fandhe_silicon_core::diagnostic_message::DroppedLogCount;
use fandhe_silicon_core::error::ContractError;
#[cfg(any(feature = "ext-interop", feature = "graphics"))]
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes};
use fandhe_silicon_core::execution::{
    Binding, CheckedBindings, CommandEncoder, ConstantBinding, DType, DispatchOptions, OperandSpec,
    PipelineHandle,
};
use fandhe_silicon_core::memory::BufferHandle;
use fandhe_silicon_core::memory::{AllocationDescriptor, BufferUsage, MemoryPlacement};
use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
use fandhe_silicon_core::validation_layer::ValidationLayer;

use scoped_device::{
    CHECKED_CAPACITY, CHECKED_LIMIT, Counted, Ports, TRACE_STATUS, failable, others, timed,
};

/// 空白と改行を除いた文字列。
fn squeeze(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `src` の中の `impl <trait_name> for <ty> { ... }` の本文を返す。
fn impl_body<'a>(src: &'a str, trait_name: &str, ty: &str) -> &'a str {
    let head = format!("impl {trait_name} for {ty} {{");
    let start = src.find(&head).expect("impl block") + head.len();
    let rest = &src[start..];
    let end = rest.find("\n}\n").expect("end of impl");
    &rest[..end]
}

/// `src` の `trait <name> ... { ... }` の中で宣言された method の名前を並べる。
fn declared_methods(src: &str, trait_name: &str) -> Vec<String> {
    let start = src
        .find(&format!("pub trait {trait_name}"))
        .expect("trait decl");
    let rest = &src[start..];
    let body_start = rest.find('{').unwrap();
    let rest = &rest[body_start..];
    let mut names = Vec::new();
    for line in rest.lines().skip(1) {
        if line.starts_with('}') {
            break;
        }
        let Some(tail) = line.strip_prefix("    fn ") else {
            continue;
        };
        let end = tail.find(['(', '<']).expect("method name end");
        names.push(tail[..end].to_string());
    }
    names
}

// DEV-174
#[test]
fn every_declared_method_is_forwarded() {
    let wrapper = include_str!("../src/validation_layer.rs");
    let traits = [
        ("Device", include_str!("../src/device.rs")),
        ("Capabilities", include_str!("../src/capability.rs")),
    ];
    for (name, src) in traits {
        let squeezed = squeeze(impl_body(wrapper, name, "ValidationLayer"));
        let methods = declared_methods(src, name);
        assert!(!methods.is_empty(), "no methods found in {name}");
        let mut distinct = methods.clone();
        distinct.dedup();
        for method in &distinct {
            let expected = methods.iter().filter(|m| *m == method).count();
            let wrapped = squeezed.matches(&format!("fn{method}(")).count()
                + squeezed.matches(&format!("fn{method}<")).count();
            assert_eq!(wrapped, expected, "{name}::{method} version count");
            // `destroy` は `self` を消費するので、取り出した欄から呼ぶ。
            let reaches = if matches!(method.as_str(), "memory" | "queue") {
                squeezed.contains(&format!("fn{method}(&self)->&dyn"))
                    && squeezed.contains("{self}")
            } else {
                squeezed.contains(&format!("self.inner.{method}("))
                    || (method == "destroy" && squeezed.contains("inner.destroy("))
            };
            assert!(reaches, "{name}::{method} does not reach the inner method");
        }
    }
    let ops_src = include_str!("../src/validation_layer/ops.rs");
    let graphics_src = include_str!("../src/validation_layer/graphics.rs");
    let ported = [
        ("MemoryOps", include_str!("../src/memory/ops.rs"), ops_src),
        ("QuerySetOps", include_str!("../src/query_set.rs"), ops_src),
        (
            "ExternalInterop",
            include_str!("../src/interop.rs"),
            ops_src,
        ),
        (
            "GraphicsOps",
            include_str!("../src/graphics.rs"),
            graphics_src,
        ),
    ];
    for (name, src, impl_src) in ported {
        let squeezed = squeeze(impl_body(impl_src, name, "ValidationLayer"));
        let methods = declared_methods(src, name);
        assert!(!methods.is_empty(), "no methods found in {name}");
        let mut distinct = methods.clone();
        distinct.dedup();
        for method in &distinct {
            let expected = methods.iter().filter(|m| *m == method).count();
            let wrapped = squeezed.matches(&format!("fn{method}(")).count()
                + squeezed.matches(&format!("fn{method}<")).count();
            assert_eq!(wrapped, expected, "{name}::{method} version count");
            assert!(
                squeezed.contains(&format!(".{method}(")),
                "{name}::{method} does not reach the inner method"
            );
        }
    }
}

// DEV-174
#[test]
fn queue_methods_are_forwarded_for_the_default_and_the_added_queue() {
    let src = include_str!("../src/execution/submit.rs");
    let ops_src = include_str!("../src/validation_layer/ops.rs");
    let methods = declared_methods(src, "CommandQueue");
    assert!(!methods.is_empty(), "no methods found in CommandQueue");
    for (ty, call) in [
        ("ValidationQueue<'_>", "."),
        ("ValidationLayer", "self.default_queue()."),
    ] {
        let squeezed = squeeze(impl_body(ops_src, "CommandQueue", ty));
        for method in &methods {
            let expected = methods.iter().filter(|m| *m == method).count();
            let wrapped = squeezed.matches(&format!("fn{method}(")).count()
                + squeezed.matches(&format!("fn{method}<")).count();
            assert_eq!(wrapped, expected, "{ty}::{method} version count");
            assert!(
                squeezed.contains(&format!("{call}{method}(")),
                "{ty}::{method} does not reach the inner method"
            );
        }
    }
}

// DEV-173
#[test]
fn optional_ports_follow_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    assert!(device.compute().is_some());
    assert!(device.textures().is_some());
    assert!(device.bindings().is_some());
    assert!(device.complex().is_some());
    assert!(device.query_sets().is_some());
    assert!(device.pipeline_caches().is_some());
    assert!(device.diagnostic_messages().is_some());
    assert!(device.dropped_logs().is_some());
    #[cfg(feature = "ext-interop")]
    assert!(device.external_interop().is_some());
    #[cfg(feature = "native-blocking-wait")]
    assert!(device.native_kernels().is_some());
    #[cfg(feature = "graphics")]
    assert!(device.graphics().is_some());

    let (inner, _, _) = Counted::with_ports(None, Ports::Nothing);
    let device = ValidationLayer::new(Box::new(inner));
    assert!(device.compute().is_none());
    assert!(device.textures().is_none());
    assert!(device.bindings().is_none());
    assert!(device.complex().is_none());
    assert!(device.query_sets().is_none());
    assert!(device.pipeline_caches().is_none());
    assert!(device.diagnostic_messages().is_none());
    assert!(device.dropped_logs().is_none());
    #[cfg(feature = "ext-interop")]
    assert!(device.external_interop().is_none());
    #[cfg(feature = "native-blocking-wait")]
    assert!(device.native_kernels().is_none());
    #[cfg(feature = "graphics")]
    assert!(device.graphics().is_none());
}

// DEV-173
#[test]
fn hook_ports_follow_the_inner_device() {
    for hooks in [false, true] {
        let (mut inner, _, _) = Counted::new(None);
        inner.hooks = hooks;
        let device = ValidationLayer::new(Box::new(inner));
        #[cfg(feature = "fault-injection")]
        assert_eq!(device.fault_hooks().is_some(), hooks);
        #[cfg(feature = "artifact-inspection")]
        assert_eq!(device.artifact_hooks().is_some(), hooks);
        let _ = &device;
    }
}

// DEV-173
#[test]
fn identity_and_capability_values_are_unchanged() {
    let (inner, _, gets) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    assert_eq!(device.backend(), BackendKind::Vulkan);
    assert_eq!(device.generation(), 7);
    assert!(matches!(device.ownership(), DeviceOwnership::Shared));
    assert_eq!(device.diagnostics().adapter_name, "counted-adapter");
    assert_eq!(device.internal_counters(), scoped_device::counters());
    assert_eq!(device.allocator_report(), scoped_device::report());
    assert_eq!(device.trace_status(), TRACE_STATUS);
    let reads = |name| gets.borrow().iter().filter(|n| **n == name).count();
    assert_eq!(
        (reads("internal_counters"), reads("allocator_report")),
        (1, 1)
    );
    assert_eq!(reads("trace_status"), 1);
    assert_eq!(device.query(FeatureId("k")), CapabilityLevel::S1);
    assert_eq!(device.limits().max_buffer_bytes, 1 << 20);
    assert!(gets.borrow().contains(&"backend"));
    #[cfg(feature = "ext-interop")]
    assert_eq!(
        device.physical_gpu_id().map(|id| id.device_uuid),
        Some([3; 16])
    );
    assert_eq!(
        device.registry_entry_id(),
        Ok(fandhe_silicon_core::device::RegistryEntryId::from_u64(41))
    );
    assert_eq!(
        device.fingerprint(),
        Ok(fandhe_silicon_core::device_fingerprint::DeviceFingerprint::from_u64(43))
    );
}

// DEV-173
#[test]
fn destroy_reaches_the_inner_device() {
    let (inner, ops, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    Box::new(device).destroy();
    assert_eq!(*ops.borrow(), vec!["destroy"]);
}

// DEV-173
#[test]
fn inner_and_into_inner_return_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    let layer = ValidationLayer::new(Box::new(inner));
    assert!(as_custom::<Counted>(layer.inner()).is_some());
    let device = layer.into_inner();
    assert!(as_custom::<Counted>(&*device).is_some());
}

fn alloc_failed() -> ContractError {
    ContractError::AllocationFailed { requested_bytes: 8 }
}

// DEV-173
#[test]
fn each_call_reaches_the_same_method_once() {
    let (inner, ops, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    for (name, call) in failable() {
        ops.borrow_mut().clear();
        let _ = call(&device);
        assert_eq!(*ops.borrow(), vec![name], "failable {name}");
    }
    for (name, call) in others() {
        ops.borrow_mut().clear();
        call(&device);
        assert_eq!(*ops.borrow(), vec![name], "other {name}");
    }
}

#[test]
fn residency_arguments_reach_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    scoped_device::check_residency_arguments(&ValidationLayer::new(Box::new(inner)), &args);
}

/// TASK-2965 のポインタ。
#[test]
fn staging_arguments_reach_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    scoped_device::check_staging_arguments(&ValidationLayer::new(Box::new(inner)), &args);
}

/// TASK-1817 のポインタ。
#[test]
fn heap_arguments_reach_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    scoped_device::check_heap_arguments(&ValidationLayer::new(Box::new(inner)), &args);
}

// DEV-173
#[test]
fn values_are_returned_unchanged() {
    let (inner, _, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    let buffer = device.memory().allocate(7, BufferUsage::STORAGE).unwrap();
    assert_eq!(buffer.size(), 7);
    assert_eq!(buffer.usage(), BufferUsage::STORAGE);
    let token = device
        .queue()
        .submit(device.queue().create_encoder(), &[])
        .unwrap();
    assert_eq!(token.sequence, 101);
    assert_eq!(device.queue().create_encoder().__backend_id(), 42);
    assert_eq!(device.queue().max_buffer_bytes(), 4096);
    assert_eq!(device.memory().pending_release_count(), Some(5));
    let report = device.memory().memory_report();
    assert_eq!(
        report.held(),
        fandhe_silicon_core::memory::HeldMemory::new(1, 2, 3, Some(4))
    );
    assert_eq!(report.max_buffer_bytes(), 6);
    assert_eq!(device.memory().release_cached_memory(), Ok(7));
    let events = device.memory().take_memory_events().unwrap();
    assert_eq!(events.dropped(), 8);
    let desc = AllocationDescriptor::new(24, BufferUsage::VERTEX, MemoryPlacement::Unified);
    let placed = device.memory().allocate_placed(&desc).unwrap();
    assert_eq!(
        (placed.__backend_id(), placed.size(), placed.usage()),
        (12, 24, BufferUsage::VERTEX)
    );
    assert_eq!(device.memory().is_write_combined(&placed), Ok(true));

    let sets = device.query_sets().unwrap();
    let unknown = BufferHandle::__backend_new(1, 99, 1, 64, BufferUsage::STORAGE);
    let set = QuerySetHandle::__backend_new(
        1,
        1,
        1,
        fandhe_silicon_core::query_set::QueryType::Timestamp,
        4,
    );
    sets.resolve_query_set(
        &mut device.queue().create_encoder(),
        &set,
        1,
        2,
        &unknown,
        16,
    )
    .unwrap();
    assert_eq!(*args.borrow(), vec![1, 2, 16]);
    assert_eq!(sets.timestamp_period(), Ok(1.5));
}

/// 間接の dispatch の引数のバッファ・開始位置・大きさは、層を通しても変わらずに中へ届く。
#[test]
fn an_indirect_dispatch_passes_through_the_layer_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    device
        .queue()
        .dispatch_indirect_ex(
            &mut CommandEncoder::__backend_new(1, None),
            &PipelineHandle::__backend_new(3, 9),
            &[],
            &[],
            &BufferHandle::__backend_new(1, 99, 1, 64, BufferUsage::INDIRECT),
            20,
            [7, 11, 13],
            &[],
        )
        .unwrap();
    assert_eq!(*ops.borrow(), ["dispatch_indirect_ex"]);
    assert_eq!(*args.borrow(), [99, 20, 7, 11, 13]);
}

/// 記録先と名前は、層を通しても変わらずに中へ届く。
#[test]
fn an_encoder_label_passes_through_the_layer_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    let mut encoder = CommandEncoder::__backend_new(77, None);
    assert_eq!(device.queue().set_encoder_label(&mut encoder, "ab"), Ok(()));
    assert_eq!(*ops.borrow(), ["set_encoder_label"]);
    assert_eq!(*args.borrow(), [77, 97, 98]);
}

/// 検証の層は、ヒープに置いたバッファの用途を覚え、用途に無い書き込みを中へ渡さずに拒む（TASK-1817 のポインタ）。
#[test]
fn the_layer_remembers_the_usage_of_a_heap_placed_buffer() {
    let (inner, ops, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    let heap = scoped_device::heap_handle();
    let buffer = device
        .memory()
        .place_buffer(&heap, 0, 8, BufferUsage::DOWNLOAD)
        .unwrap();
    assert!(matches!(
        device.memory().upload(&buffer, 0, &[1]),
        Err(ContractError::ValidationFailed { .. })
    ));
    assert_eq!(*ops.borrow(), ["place_buffer"]);
}

/// 中の device が作った組はそのまま返り、`dispatch_prechecked` の組と大きさは変わらずに中へ届く。
#[test]
fn a_checked_set_passes_through_the_layer_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    let pipeline = PipelineHandle::__backend_new(3, 9);
    let buffer = BufferHandle::__backend_new(1, 99, 1, 64, BufferUsage::STORAGE);
    let bindings = [Binding::new(2, &buffer, 4)];
    let bytes = [7u8; 4];
    let consts = [ConstantBinding::new(5, &bytes)];
    let declared = [2, 5].map(|slot| OperandSpec {
        slot,
        dtype: DType::U32,
        shape: &[1],
        stride: &[1],
        alignment: 0,
    });
    let Ok(checked) = device
        .queue()
        .check_bindings(&pipeline, &bindings, &consts, &declared)
    else {
        panic!("the set passes the checks");
    };
    assert!(std::ptr::eq(checked.pipeline(), &pipeline));
    assert!(std::ptr::eq(checked.bindings(), &bindings[..]));
    assert!(std::ptr::eq(checked.constants(), &consts[..]));
    assert_eq!(checked.__backend_capacity(0), Some(CHECKED_CAPACITY));
    assert_eq!(checked.__backend_max_buffer_bytes(), CHECKED_LIMIT);
    device
        .queue()
        .dispatch_prechecked(
            &mut CommandEncoder::__backend_new(1, None),
            &checked,
            [2, 3, 5],
            [7, 11, 13],
            &[],
        )
        .unwrap();
    assert_eq!(*ops.borrow(), ["check_bindings", "dispatch_prechecked"]);
    assert_eq!(
        *args.borrow(),
        [CHECKED_LIMIT, CHECKED_CAPACITY, 2, 3, 5, 7, 11, 13]
    );
}

/// 起動の属性と大きさは、層を通しても変わらずに中へ届く。
#[test]
fn launch_attributes_pass_through_the_layer_unchanged() {
    use fandhe_silicon_core::launch_attributes::LaunchAttributes;

    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    device
        .queue()
        .dispatch_with_attributes(
            &mut CommandEncoder::__backend_new(1, None),
            &PipelineHandle::__backend_new(3, 9),
            &[],
            &[],
            [2, 3, 5],
            [7, 11, 13],
            &[],
            &LaunchAttributes::new()
                .with_cluster_size([17, 19, 23])
                .with_cooperative(),
        )
        .unwrap();
    assert_eq!(*ops.borrow(), ["dispatch_with_attributes"]);
    assert_eq!(*args.borrow(), [2, 3, 5, 7, 11, 13, 17, 19, 23, 1]);
}

/// スレッドの総数とグループの大きさは、層を通しても変わらずに中へ届く。
#[test]
fn a_thread_grid_passes_through_the_layer_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    device
        .queue()
        .dispatch_threads_ex(
            &mut CommandEncoder::__backend_new(1, None),
            &PipelineHandle::__backend_new(3, 9),
            &[],
            &[],
            [1001, 3, 5],
            [7, 11, 13],
            &[],
        )
        .unwrap();
    assert_eq!(*ops.borrow(), ["dispatch_threads_ex"]);
    assert_eq!(*args.borrow(), [1001, 3, 5, 7, 11, 13]);
}

/// dispatch に添えた指定は、3 つの口のどれでも、層を通しても変わらずに中へ届く。
#[test]
fn dispatch_options_pass_through_the_layer_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    let queue = device.queue();
    let mut encoder = CommandEncoder::__backend_new(1, None);
    let pipeline = PipelineHandle::__backend_new(3, 9);
    let Ok(checked) = CheckedBindings::__backend_check(&pipeline, &[], &[], &[], |_| Ok(8), 8)
    else {
        panic!("the set passes the checks");
    };
    let set = QuerySetHandle::__backend_new(1, 71, 1, QueryType::Timestamp, 4);
    let (dims, threads) = ([2, 3, 5], [7, 11, 13]);
    for (options, tail) in [
        (timed(&set), &[71, 2, 3][..]),
        (DispatchOptions::new(), &[]),
    ] {
        queue
            .dispatch_with_options(
                &mut encoder,
                &pipeline,
                &[],
                &[],
                dims,
                threads,
                &[],
                &options,
            )
            .unwrap();
        queue
            .dispatch_checked_with_options(
                &mut encoder,
                &pipeline,
                &[],
                &[],
                &[],
                dims,
                threads,
                &[],
                &options,
            )
            .unwrap();
        queue
            .dispatch_prechecked_with_options(&mut encoder, &checked, dims, threads, &[], &options)
            .unwrap();
        assert_eq!(
            ops.take(),
            [
                "dispatch_with_options",
                "dispatch_checked_with_options",
                "dispatch_prechecked_with_options"
            ]
        );
        assert_eq!(
            args.take(),
            [&[2, 3, 5, 7, 11, 13], tail].concat().repeat(3)
        );
    }
}

/// 束縛の組の番号・組・動的なオフセットは、値も順も変わらずに中へ届く。
#[cfg(feature = "graphics")]
#[test]
fn a_bind_group_and_its_offsets_pass_through_the_layer_unchanged() {
    use fandhe_silicon_core::binding::{BindGroup, BindGroupLayout, BindGroupLayoutDescriptor};
    use fandhe_silicon_core::graphics::RenderEncoder;

    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    let layout = BindGroupLayout::__backend_new(17, &BindGroupLayoutDescriptor::new(&[]));
    let group = BindGroup::__backend_new(17, &layout, &[]);
    let gfx = device.graphics().expect("graphics");
    gfx.set_bind_group(
        &mut RenderEncoder::__backend_new(1, 1, 1),
        3,
        &group,
        &[512, 256],
    )
    .unwrap();
    assert_eq!(*ops.borrow(), ["set_bind_group"]);
    assert_eq!(*args.borrow(), [3, 17, 512, 256]);
}

/// 描画パイプラインの印は変わらずに中へ届き、中の配置がそのまま返る。
#[cfg(feature = "graphics")]
#[test]
fn a_binding_layout_query_passes_through_the_layer_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    let gfx = device.graphics().expect("graphics");
    let layout = gfx
        .render_pipeline_binding_layout(&PipelineHandle::__backend_new(73, 1))
        .unwrap();
    assert_eq!(layout.slots, [7, 5]);
    assert_eq!(*ops.borrow(), ["render_pipeline_binding_layout"]);
    assert_eq!(*args.borrow(), [73]);
}

// DEV-174
#[test]
fn an_inner_error_is_returned_unchanged() {
    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = ValidationLayer::new(Box::new(inner));
    for (name, call) in failable() {
        assert_eq!(call(&device), Err(alloc_failed()), "returned by {name}");
    }
}

// DEV-173
#[test]
fn the_query_set_port_follows_the_inner_device() {
    let (inner, _, _) = Counted::with_ports(None, Ports::Nothing);
    let device = ValidationLayer::new(Box::new(inner));
    assert!(device.query_sets().is_none());

    let (inner, _, _) = Counted::with_ports(None, Ports::FirstOnly);
    let device = ValidationLayer::new(Box::new(inner));
    let sets = device.query_sets().expect("first call has the port");
    assert!(matches!(
        sets.timestamp_period(),
        Err(ContractError::Unsupported {
            op: "timestamp_period",
            ..
        })
    ));
}

/// 口が途中で無くなる試験で使う、描画と外部連携の `Result` を返す操作の表。ほかの口の操作は除く。
#[cfg(any(feature = "ext-interop", feature = "graphics"))]
fn interop_and_graphics_failable() -> Vec<scoped_device::Failable> {
    const OTHER_PORTS: [&str; 35] = [
        "replace_pipeline",
        "replace_pipeline_checked",
        "create_pipeline_with_validation",
        "create_pipeline_checked_with_validation",
        "create_pipeline",
        "compute_pipeline_extension_values",
        "create_pipeline_checked",
        "create_pipeline_with_requirements",
        "create_pipeline_checked_with_requirements",
        "create_pipeline_reported",
        "create_cache",
        "pipeline_cache_data",
        "create_pipeline_with_group_memory",
        "create_pipeline_with_subgroup_size",
        "create_pipeline_with_options",
        "create_pipeline_checked_with_options",
        "compile_diagnostics",
        "begin_create_pipeline",
        "pipeline_compile_info",
        "pipeline_occupancy",
        "pipeline_max_threads",
        "pipeline_binding_layout",
        "create_texture",
        "create_view",
        "create_external_texture",
        "create_sampler",
        "record_complex",
        "create_query_set",
        "create_bind_group_layout",
        "create_pipeline_layout",
        "create_bind_group",
        "QuerySetOps::write_timestamp",
        "resolve_query_set",
        "timestamp_period",
        "run",
    ];
    scoped_device::port_failable()
        .into_iter()
        .filter(|(name, _)| !OTHER_PORTS.contains(name))
        .collect()
}

// DEV-173
#[cfg(any(feature = "ext-interop", feature = "graphics"))]
#[test]
fn interop_and_graphics_ports_that_disappear_return_unsupported() {
    let (inner, ops, gets) = Counted::with_ports(None, Ports::FirstOnly);
    let device = ValidationLayer::new(Box::new(inner));
    let rows = interop_and_graphics_failable();
    let expected_rows = 13 * usize::from(cfg!(feature = "ext-interop"))
        + 3 * usize::from(cfg!(all(feature = "ext-interop", unix)))
        + 32 * usize::from(cfg!(feature = "graphics"));
    assert_eq!(rows.len(), expected_rows);
    for (name, call) in rows {
        gets.borrow_mut().clear();
        let op = name.rsplit("::").next().unwrap();
        let expected = ContractError::Unsupported {
            op,
            backend: BackendKind::Vulkan,
        };
        let scope = device.errors().push_error_scope(ErrorFilter::Validation);
        assert_eq!(call(&device), Err(expected.clone()), "returned by {name}");
        assert_eq!(scope.pop(), Ok(Some(expected)), "copied by {name}");
    }
    assert!(ops.borrow().is_empty());
}

// DEV-173
#[cfg(feature = "graphics")]
#[test]
fn render_encoders_are_rejected_when_the_graphics_port_disappears() {
    use fandhe_silicon_core::render_target::RenderTargetHandle;
    let (inner, ops, gets) = Counted::with_ports(None, Ports::FirstOnly);
    let device = ValidationLayer::new(Box::new(inner));
    let target = RenderTargetHandle::__backend_new(1, 1, 1);
    for (op, make) in [
        (
            "create_render_encoder",
            (|d: &dyn Device, t: &RenderTargetHandle| {
                d.graphics().unwrap().create_render_encoder(t)
            }) as fn(&dyn Device, &RenderTargetHandle) -> _,
        ),
        ("create_render_encoder_with_depth", |d, t| {
            d.graphics()
                .unwrap()
                .create_render_encoder_with_depth(t, t, [0.0; 4])
        }),
    ] {
        gets.borrow_mut().clear();
        let expected = ContractError::Unsupported {
            op,
            backend: BackendKind::Vulkan,
        };
        let scope = device.errors().push_error_scope(ErrorFilter::Validation);
        let encoder = make(&device, &target);
        assert_eq!(encoder.__backend_generation(), 7, "generation of {op}");
        assert_eq!(encoder.__backend_id(), 0, "id of {op}");
        assert_eq!(encoder.__backend_device_id(), 0, "device id of {op}");
        assert_eq!(encoder.__backend_rejected(), Some(&expected), "{op}");
        assert_eq!(scope.pop(), Ok(Some(expected)), "copied by {op}");
    }

    gets.borrow_mut().clear();
    let scope = device.errors().push_error_scope(ErrorFilter::Validation);
    device.graphics().unwrap().destroy_offscreen_target(target);
    assert_eq!(scope.pop(), Ok(None));
    assert!(ops.borrow().is_empty());
}

/// 範囲つきの描画の引数は、層を通しても変わらずに中へ届く。
#[cfg(feature = "graphics")]
#[test]
fn draw_ranges_pass_through_the_layer_unchanged() {
    use fandhe_silicon_core::graphics::{DrawRange, IndexedDrawRange, RenderEncoder};

    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    let graphics = device.graphics().expect("graphics");
    let mut encoder = RenderEncoder::__backend_new(1, 1, 1);
    graphics
        .draw_range(
            &mut encoder,
            DrawRange {
                first_vertex: 2,
                vertex_count: 3,
                first_instance: 4,
                instance_count: 5,
            },
        )
        .unwrap();
    graphics
        .draw_indexed(
            &mut encoder,
            IndexedDrawRange {
                first_index: 6,
                index_count: 7,
                base_vertex: -8,
                first_instance: 9,
                instance_count: 10,
            },
        )
        .unwrap();
    assert_eq!(*ops.borrow(), ["draw_range", "draw_indexed"]);
    let base_vertex = u64::from((-8i32).cast_unsigned());
    assert_eq!(*args.borrow(), [2, 3, 4, 5, 6, 7, base_vertex, 9, 10]);
}

/// 層を通しても、記述子の値は中の口へそのまま届く。
#[cfg(feature = "graphics")]
#[test]
fn a_render_pipeline_descriptor_passes_through_the_layer_unchanged() {
    use fandhe_silicon_core::graphics::{
        ColorTargetState, FragmentState, RenderPipelineDescriptor, ShaderModuleSource, VertexState,
    };
    use fandhe_silicon_core::texture_format::TextureFormat;

    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = ValidationLayer::new(Box::new(inner));
    let targets = [Some(ColorTargetState::new(TextureFormat::Rgba8Unorm))];
    let mut fragment = FragmentState::new(ShaderModuleSource::Wgsl { source: "fsx" });
    fragment.targets = &targets;
    let mut desc =
        RenderPipelineDescriptor::new(VertexState::new(ShaderModuleSource::Wgsl { source: "vs" }));
    desc.fragment = Some(fragment);
    let pipeline = device
        .graphics()
        .expect("graphics")
        .create_render_pipeline_with_descriptor(&desc)
        .unwrap();
    assert_eq!(pipeline.__backend_id(), 75);
    assert_eq!(*ops.borrow(), ["create_render_pipeline_with_descriptor"]);
    assert_eq!(*args.borrow(), [2, 3, 1]);
}

// ERR-71・ERR-74
#[test]
fn diagnostic_ports_reach_the_inner_device() {
    let (inner, ops, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    let messages = device.diagnostic_messages().expect("diagnostic_messages");
    messages.set_diagnostic_message_callback(Box::new(|_| {}));
    assert!(messages.take_diagnostic_messages().messages().is_empty());
    let dropped = device.dropped_logs().expect("dropped_logs");
    assert_eq!(dropped.dropped_log_count(), DroppedLogCount::Counted(31));
    assert_eq!(
        *ops.borrow(),
        [
            "set_diagnostic_message_callback",
            "take_diagnostic_messages",
            "dropped_log_count"
        ]
    );
}

#[cfg(feature = "ext-interop")]
#[test]
fn drm_queries_reach_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    scoped_device::check_drm_queries(&ValidationLayer::new(Box::new(inner)));
}

#[cfg(all(feature = "ext-interop", unix))]
#[test]
fn dma_buf_exports_reach_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    let layer = ValidationLayer::new(Box::new(inner));
    let buffer = layer
        .memory()
        .allocate(8, BufferUsage::EXPORTABLE_DMA_BUF)
        .expect("allocate");
    scoped_device::check_dma_buf_exports(&layer, &buffer);
}

/// 層を通しても、検証の指定は中の口へそのまま届く。
#[cfg(feature = "shader-validation")]
#[test]
fn an_enabled_shader_validation_reaches_the_inner_port() {
    use fandhe_silicon_core::execution::{BindingLayout, PipelineInput, PipelineShaderValidation};

    let (inner, ops, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    let compute = device.compute().unwrap();
    let input = || PipelineInput::Msl {
        source: "s",
        entry_point: "main",
    };
    let layout = BindingLayout::new(vec![0]);
    let enabled = PipelineShaderValidation::Enabled;
    let made = compute.create_pipeline_with_validation(input(), &layout, enabled);
    assert_eq!(made.unwrap().__backend_id(), 60);
    let made = compute.create_pipeline_checked_with_validation(input(), &layout, &[], enabled);
    assert_eq!(made.unwrap().__backend_id(), 61);
    assert_eq!(
        *ops.borrow(),
        vec![
            "create_pipeline_with_validation",
            "create_pipeline_checked_with_validation"
        ]
    );
}

/// 層を通しても、差し替えの 3 つの操作は中の口へそのまま届く。
#[cfg(feature = "hot-reload")]
#[test]
fn a_replacement_reaches_the_inner_port() {
    use fandhe_silicon_core::execution::{PipelineHandle, PipelineInput};

    let (inner, ops, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    let compute = device.compute().unwrap();
    let input = || PipelineInput::Msl {
        source: "s",
        entry_point: "main",
    };
    let mut pipeline = PipelineHandle::__backend_new(51, 11);
    assert_eq!(compute.replace_pipeline(&mut pipeline, input()), Ok(()));
    assert_eq!(
        compute.replace_pipeline_checked(&mut pipeline, input(), &[]),
        Ok(())
    );
    assert_eq!(compute.pending_pipeline_release_count(), Some(63));
    assert_eq!(
        *ops.borrow(),
        vec![
            "replace_pipeline",
            "replace_pipeline_checked",
            "pending_pipeline_release_count"
        ]
    );
}

#[cfg(feature = "ext-interop")]
#[test]
fn process_exports_reach_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    let layer = ValidationLayer::new(Box::new(inner));
    let buffer = layer
        .memory()
        .allocate(8, BufferUsage::EXPORTABLE)
        .expect("allocate");
    scoped_device::check_process_exports(&layer, &buffer);
}

#[cfg(feature = "ext-interop")]
#[test]
fn shared_events_reach_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    scoped_device::check_shared_events(&ValidationLayer::new(Box::new(inner)));
}
