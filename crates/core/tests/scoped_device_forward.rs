//! device を包む型の転送の公開テスト（TASK-140 のポインタのみ）。
//!
//! 全 method を自分で持つ試験用の device を `__backend_scoped` で包み、中の同じ method へ 1 回ずつ届くこと、
//! 値が変わらないこと、`Err` の複製が範囲へ入ること、包みを外せること、`destroy` が中へ届くことを確かめる。機材には触れない。

mod scoped_device;

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::compute_extension::ComputeExtensionValues;
use fandhe_silicon_core::device::{Device, DeviceOwnership, as_custom};
use fandhe_silicon_core::diagnostic_message::DroppedLogCount;
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes, UncapturedErrorNotify};
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CheckedBindings, CommandEncoder, ComputePipelineOptions,
    ConstantBinding, DType, DispatchOptions, OperandSpec, PipelineHandle, PipelineInput,
};
use fandhe_silicon_core::memory::{
    AllocationDescriptor, BufferHandle, BufferUsage, HeldMemory, MemoryPlacement,
};
use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
use fandhe_silicon_core::scoped_device::{__backend_scoped, __backend_unscoped};

use scoped_device::{
    CHECKED_CAPACITY, CHECKED_LIMIT, Counted, Ports, TRACE_STATUS, complex_codes, failable, others,
    port_failable, port_others, timed,
};

/// 全操作の件数。feature で増える method を足す。
fn all_ops() -> usize {
    114 + 3 * usize::from(cfg!(feature = "native-blocking-wait"))
        + 14 * usize::from(cfg!(feature = "ext-interop"))
        + 3 * usize::from(cfg!(all(feature = "ext-interop", unix)))
        + 35 * usize::from(cfg!(feature = "graphics"))
        + 2 * usize::from(cfg!(feature = "shader-validation"))
        + 3 * usize::from(cfg!(feature = "hot-reload"))
}

/// `Result` を返す操作の件数。
fn failable_ops() -> usize {
    82 + 2 * usize::from(cfg!(feature = "shader-validation"))
        + 2 * usize::from(cfg!(feature = "hot-reload"))
        + 3 * usize::from(cfg!(feature = "native-blocking-wait"))
        + 14 * usize::from(cfg!(feature = "ext-interop"))
        + 3 * usize::from(cfg!(all(feature = "ext-interop", unix)))
        + 32 * usize::from(cfg!(feature = "graphics"))
}

fn alloc_failed() -> ContractError {
    ContractError::AllocationFailed { requested_bytes: 8 }
}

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
    let wrapper = include_str!("../src/scoped_device.rs");
    let ops_src = include_str!("../src/scoped_device/ops.rs");
    let ported: Vec<(&str, &str, &str)> = vec![
        (
            "ComputeOps",
            include_str!("../src/execution/compute.rs"),
            ops_src,
        ),
        ("TextureOps", include_str!("../src/texture/ops.rs"), ops_src),
        ("BindingOps", include_str!("../src/binding/ops.rs"), ops_src),
        ("QuerySetOps", include_str!("../src/query_set.rs"), ops_src),
        ("ComplexOps", include_str!("../src/complex/ops.rs"), ops_src),
        (
            "PipelineCacheOps",
            include_str!("../src/pipeline_cache.rs"),
            ops_src,
        ),
        ("MatrixOps", include_str!("../src/matrix/ops.rs"), ops_src),
        #[cfg(feature = "ext-interop")]
        (
            "ExternalInterop",
            include_str!("../src/interop.rs"),
            ops_src,
        ),
        #[cfg(feature = "native-blocking-wait")]
        (
            "NativeKernelOps",
            include_str!("../src/native_kernel.rs"),
            ops_src,
        ),
        #[cfg(feature = "graphics")]
        (
            "GraphicsOps",
            include_str!("../src/graphics.rs"),
            include_str!("../src/scoped_device/graphics.rs"),
        ),
    ];
    for (name, src, impl_src) in ported {
        let squeezed = squeeze(impl_body(impl_src, name, "ScopedDevice"));
        let methods = declared_methods(src, name);
        assert!(!methods.is_empty(), "no methods found in {name}");
        for method in &methods {
            assert_eq!(
                squeezed.matches(&format!("fn{method}(")).count()
                    + squeezed.matches(&format!("fn{method}<")).count(),
                1,
                "{name}::{method} version count"
            );
            // `run` は包み自身の `self.run(` と区別するため、中の口から引いた値への呼び出しを数える。
            let reaches = squeezed.contains(&format!("ops.{method}("))
                || (method != "run" && squeezed.contains(&format!(".{method}(")));
            assert!(reaches, "{name}::{method} does not reach the inner method");
        }
        if name == "GraphicsOps" {
            // `write_timestamp` は `QuerySetOps` にもあるので、描画の口から引くこと。
            assert!(
                !squeezed.contains("query_sets()"),
                "GraphicsOps reads the query set port"
            );
        }
    }
    let traits = [
        ("Device", include_str!("../src/device.rs")),
        ("Capabilities", include_str!("../src/capability.rs")),
        ("MemoryOps", include_str!("../src/memory/ops.rs")),
    ];
    for (name, src) in traits {
        let body = impl_body(wrapper, name, "ScopedDevice");
        let squeezed = squeeze(body);
        let methods = declared_methods(src, name);
        assert!(!methods.is_empty(), "no methods found in {name}");
        let mut distinct = methods.clone();
        distinct.dedup();
        for method in &distinct {
            let expected = methods.iter().filter(|m| *m == method).count();
            let wrapped = squeezed.matches(&format!("fn{method}(")).count()
                + squeezed.matches(&format!("fn{method}<")).count();
            assert_eq!(wrapped, expected, "{name}::{method} version count");
            let reaches = if matches!(method.as_str(), "memory" | "queue") {
                squeezed.contains(&format!("fn{method}(&self)->&dyn"))
                    && squeezed.contains("{self}")
            } else {
                squeezed.contains(&format!(".{method}("))
            };
            assert!(reaches, "{name}::{method} does not reach the inner method");
        }
    }
    // 列の操作は、`ScopedQueue` が中の列へ渡し、`ScopedDevice` は既定の列の `ScopedQueue` に委ねる。
    let src = include_str!("../src/execution/submit.rs");
    let methods = declared_methods(src, "CommandQueue");
    assert!(!methods.is_empty(), "no methods found in CommandQueue");
    for (ty, call) in [
        ("ScopedQueue<'_>", "."),
        ("ScopedDevice", "self.default_queue()."),
    ] {
        let squeezed = squeeze(impl_body(wrapper, "CommandQueue", ty));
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
fn each_call_reaches_the_same_method_once() {
    let (inner, ops, _) = Counted::new(None);
    let device = __backend_scoped(Box::new(inner));
    let mut seen = 0;
    for (name, call) in failable() {
        ops.borrow_mut().clear();
        let _ = call(&*device);
        assert_eq!(*ops.borrow(), vec![name], "failable {name}");
        seen += 1;
    }
    assert_eq!(seen, failable_ops());
    for (name, call) in others() {
        ops.borrow_mut().clear();
        call(&*device);
        assert_eq!(*ops.borrow(), vec![name], "other {name}");
        seen += 1;
    }
    assert_eq!(seen, all_ops());
}

#[test]
fn residency_arguments_reach_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    scoped_device::check_residency_arguments(&*__backend_scoped(Box::new(inner)), &args);
}

/// TASK-2965 のポインタ。
#[test]
fn staging_arguments_reach_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    scoped_device::check_staging_arguments(&*__backend_scoped(Box::new(inner)), &args);
}

/// TASK-1817 のポインタ。
#[test]
fn heap_arguments_reach_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    scoped_device::check_heap_arguments(&*__backend_scoped(Box::new(inner)), &args);
}

// DEV-173
#[test]
fn values_are_returned_unchanged() {
    let (inner, _, gets) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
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
    assert_eq!(report.held(), HeldMemory::new(1, 2, 3, Some(4)));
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
    assert_eq!(device.query(FeatureId("k")), CapabilityLevel::S1);
    assert_eq!(device.limits().max_buffer_bytes, 1 << 20);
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
    assert!(gets.borrow().contains(&"backend"));
    assert_eq!(
        device.registry_entry_id(),
        Ok(fandhe_silicon_core::device::RegistryEntryId::from_u64(41))
    );
    assert_eq!(
        device.fingerprint(),
        Ok(fandhe_silicon_core::device_fingerprint::DeviceFingerprint::from_u64(43))
    );

    port_values(&*device, &buffer, &args);
    #[cfg(feature = "graphics")]
    graphics_values(&*device, &buffer, &args);

    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    device.memory().download_async(
        &buffer,
        0,
        4,
        Box::new(move |r| sink.lock().unwrap().push(r)),
    );
    assert_eq!(*got.lock().unwrap(), vec![Ok(vec![9])]);
    let states = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&states);
    device
        .queue()
        .on_complete(token, Box::new(move |s| sink.lock().unwrap().push(s)));
    assert_eq!(*states.lock().unwrap(), vec![CompletionState::Complete]);

    let (failing, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(failing));
    assert_eq!(
        device.memory().allocate(7, BufferUsage::STORAGE).err(),
        Some(alloc_failed())
    );
    let sink = Arc::new(Mutex::new(Vec::new()));
    let out = Arc::clone(&sink);
    device.memory().download_async(
        &buffer,
        0,
        4,
        Box::new(move |r| out.lock().unwrap().push(r)),
    );
    assert_eq!(*sink.lock().unwrap(), vec![Err(alloc_failed())]);
    #[cfg(feature = "ext-interop")]
    assert_eq!(
        device.physical_gpu_id().map(|id| id.device_uuid),
        Some([3; 16])
    );
}

/// 間接の dispatch の引数のバッファ・開始位置・大きさは、包みを通しても変わらずに中へ届く。
#[test]
fn an_indirect_dispatch_passes_through_the_wrapper_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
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

/// 記録先と名前は、包みを通しても変わらずに中へ届く。空の名前と途中に NUL のある名前も包みは拒まない。
#[test]
fn an_encoder_label_passes_through_the_wrapper_unchanged() {
    for label in ["", "copy", "a\0b"] {
        let (inner, ops, _) = Counted::new(None);
        let args = std::rc::Rc::clone(&inner.args);
        let device = __backend_scoped(Box::new(inner));
        let mut encoder = CommandEncoder::__backend_new(77, None);
        assert_eq!(
            device.queue().set_encoder_label(&mut encoder, label),
            Ok(())
        );
        assert_eq!(*ops.borrow(), ["set_encoder_label"]);
        let want: Vec<u64> = [77]
            .into_iter()
            .chain(label.bytes().map(u64::from))
            .collect();
        assert_eq!(*args.borrow(), want);
    }
}

/// 中の device が作った組はそのまま返り、`dispatch_prechecked` の組と大きさは変わらずに中へ届く。
#[test]
fn a_checked_set_passes_through_the_wrapper_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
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

/// 起動の属性・大きさ・共有メモリの宣言は、包みを通しても変わらずに中へ届く。
#[test]
fn launch_attributes_and_the_declared_group_memory_pass_through_the_wrapper_unchanged() {
    use fandhe_silicon_core::capability::CapabilityLevel;
    use fandhe_silicon_core::capability_requirement::Requirement;
    use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
    use fandhe_silicon_core::launch_attributes::LaunchAttributes;

    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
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
    assert_eq!(*args.borrow(), [2, 3, 5, 7, 11, 13, 17, 19, 23, 1]);
    args.borrow_mut().clear();
    let requirement = Requirement {
        feature: FeatureId("k"),
        required: CapabilityLevel::S1,
    };
    let made = device
        .compute()
        .unwrap()
        .create_pipeline_with_group_memory(
            PipelineInput::Msl {
                source: "s",
                entry_point: "main",
            },
            &BindingLayout::new(vec![]),
            &[requirement],
            70_000,
        )
        .unwrap();
    assert_eq!(made.__backend_id(), 57);
    assert_eq!(*args.borrow(), [1, 70_000]);
    assert_eq!(
        *ops.borrow(),
        [
            "dispatch_with_attributes",
            "create_pipeline_with_group_memory"
        ]
    );
}

/// 幅は、使えない値の 0 も含めて、包みを通しても変わらずに中へ届く。
#[test]
fn a_subgroup_size_passes_through_the_wrapper_unchanged() {
    use fandhe_silicon_core::capability_requirement::Requirement;

    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
    let requirement = Requirement {
        feature: FeatureId("k"),
        required: CapabilityLevel::S1,
    };
    for size in [0, 1, 32, u32::MAX] {
        let made = device
            .compute()
            .unwrap()
            .create_pipeline_with_subgroup_size(
                PipelineInput::Msl {
                    source: "s",
                    entry_point: "main",
                },
                &BindingLayout::new(vec![4, 5]),
                &[requirement],
                size,
            )
            .unwrap();
        assert_eq!(made.__backend_id(), 62);
        assert_eq!(args.take(), [2, 1, u64::from(size)]);
        assert_eq!(ops.take(), ["create_pipeline_with_subgroup_size"]);
    }
}

/// スレッドの総数とグループの大きさは、包みを通しても変わらずに中へ届く。
#[test]
fn a_thread_grid_passes_through_the_wrapper_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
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

/// dispatch に添えた指定と作成の指定は、包みを通しても変わらずに中へ届く。
#[test]
fn options_pass_through_the_wrapper_unchanged() {
    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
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
    let compute = device.compute().unwrap();
    let input = || PipelineInput::Msl {
        source: "s",
        entry_point: "main",
    };
    let layout = BindingLayout::new(vec![4]);
    for filled in [true, false] {
        let options = ComputePipelineOptions::new(filled);
        let made = compute.create_pipeline_with_options(input(), &layout, &options);
        assert_eq!(made.unwrap().__backend_id(), 58);
        let made = compute.create_pipeline_checked_with_options(input(), &layout, &[], &options);
        assert_eq!(made.unwrap().__backend_id(), 59);
        assert_eq!(args.take(), [1, u64::from(filled), 1, 0, u64::from(filled)]);
    }
}

#[cfg(feature = "shader-validation")]
#[test]
fn the_validation_creations_reach_the_inner_device_with_their_arguments() {
    use fandhe_silicon_core::execution::{BindingLayout, PipelineShaderValidation};

    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
    let compute = device.compute().unwrap();
    let input = || PipelineInput::Msl {
        source: "s",
        entry_point: "main",
    };
    let layout = BindingLayout::new(vec![4]);
    for (validation, flag) in [
        (PipelineShaderValidation::Default, 0),
        (PipelineShaderValidation::Enabled, 1),
    ] {
        ops.borrow_mut().clear();
        args.borrow_mut().clear();
        let made = compute.create_pipeline_with_validation(input(), &layout, validation);
        assert_eq!(made.unwrap().__backend_id(), 60);
        let made =
            compute.create_pipeline_checked_with_validation(input(), &layout, &[], validation);
        assert_eq!(made.unwrap().__backend_id(), 61);
        assert_eq!(args.take(), [1, flag, 1, 0, flag]);
        assert_eq!(
            *ops.borrow(),
            vec![
                "create_pipeline_with_validation",
                "create_pipeline_checked_with_validation"
            ]
        );
    }
}

#[cfg(feature = "hot-reload")]
#[test]
fn the_replacements_reach_the_inner_device_with_their_arguments() {
    use fandhe_silicon_core::execution::{DType, OperandSpec, PipelineHandle};

    let (inner, ops, _) = Counted::new(None);
    let args = std::rc::Rc::clone(&inner.args);
    let device = __backend_scoped(Box::new(inner));
    let compute = device.compute().unwrap();
    let input = || PipelineInput::Wgsl {
        source: "four",
        entry_point: "main",
    };
    let declared = [OperandSpec {
        slot: 4,
        dtype: DType::F32,
        shape: &[4],
        stride: &[1],
        alignment: 4,
    }];
    let mut pipeline = PipelineHandle::__backend_new(51, 11);
    assert_eq!(compute.replace_pipeline(&mut pipeline, input()), Ok(()));
    assert_eq!(args.take(), [51, 4]);
    assert_eq!(
        compute.replace_pipeline_checked(&mut pipeline, input(), &declared),
        Ok(())
    );
    assert_eq!(args.take(), [51, 4, 1]);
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

// DEV-174
#[test]
fn a_failed_call_is_copied_into_the_matching_scope() {
    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(inner));
    let mut seen = 0;
    for (name, call) in failable() {
        let scope = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
        assert_eq!(call(&*device), Err(alloc_failed()), "returned by {name}");
        assert_eq!(scope.pop(), Ok(Some(alloc_failed())), "copied by {name}");
        seen += 1;
    }
    assert_eq!(seen, failable_ops());
}

// DEV-173
#[test]
fn wrapping_hides_the_concrete_type() {
    let (inner, _, _) = Counted::new(None);
    let device = __backend_scoped(Box::new(inner));
    assert!(as_custom::<Counted>(&*device).is_none());
    assert!(as_custom::<Counted>(__backend_unscoped(&*device)).is_some());

    let (plain, _, _) = Counted::new(None);
    let plain: &dyn Device = &plain;
    assert!(std::ptr::addr_eq(__backend_unscoped(plain), plain));
}

// DEV-173
#[test]
fn destroy_reaches_the_inner_device() {
    let (inner, ops, _) = Counted::new(None);
    let device = __backend_scoped(Box::new(inner));
    device.destroy();
    assert_eq!(*ops.borrow(), vec!["destroy"]);
}

/// 保留のエラーを 1 件積み、登録済みの関数へまだ渡っていない状態の device と受け口を返す。
fn device_with_pending() -> (Box<dyn Device>, Arc<Mutex<Vec<ContractError>>>) {
    let (inner, _, _) = Counted::new(Some(alloc_failed()));
    let device = __backend_scoped(Box::new(inner));
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    device
        .errors()
        .set_uncaptured_error_callback(Box::new(move |e| sink.lock().unwrap().push(e)));
    let scope = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
    let _ = device.memory().allocate(1, BufferUsage::STORAGE);
    drop(scope);
    assert!(got.lock().unwrap().is_empty());
    (device, got)
}

// DEV-173
#[test]
fn a_returning_call_delivers_pending_errors_first() {
    for (name, call) in failable() {
        let (device, got) = device_with_pending();
        let _ = call(&*device);
        assert_eq!(*got.lock().unwrap(), vec![alloc_failed()], "by {name}");
    }
}

// DEV-173
#[test]
fn poll_and_poll_ex_deliver_pending_errors_first() {
    let (device, got) = device_with_pending();
    let _ = device
        .queue()
        .poll(fandhe_silicon_core::execution::SubmitToken::__backend_new(
            1, 101, 1,
        ));
    assert_eq!(*got.lock().unwrap(), vec![alloc_failed()], "by poll");

    let (device, got) = device_with_pending();
    let _ = device
        .queue()
        .poll_ex(fandhe_silicon_core::execution::SubmitToken::__backend_new(
            1, 101, 1,
        ));
    assert_eq!(*got.lock().unwrap(), vec![alloc_failed()], "by poll_ex");
}

// DEV-173
#[test]
fn optional_ports_follow_the_inner_device() {
    let (inner, _, _) = Counted::new(None);
    let device = __backend_scoped(Box::new(inner));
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
    let device = __backend_scoped(Box::new(inner));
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
fn a_port_that_disappears_returns_unsupported() {
    let (inner, ops, gets) = Counted::with_ports(None, Ports::FirstOnly);
    let device = __backend_scoped(Box::new(inner));
    let mut seen = 0;
    for (name, call) in port_failable() {
        gets.borrow_mut().clear();
        let op = name.rsplit("::").next().unwrap();
        let expected = ContractError::Unsupported {
            op,
            backend: BackendKind::Vulkan,
        };
        let scope = device.errors().push_error_scope(ErrorFilter::Validation);
        assert_eq!(call(&*device), Err(expected.clone()), "returned by {name}");
        assert_eq!(scope.pop(), Ok(Some(expected)), "copied by {name}");
        seen += 1;
    }
    assert_eq!(seen, failable_ops() - failable_ops_without_ports(),);
    assert!(ops.borrow().is_empty());
    for (name, call) in port_others() {
        gets.borrow_mut().clear();
        let scope = device.errors().push_error_scope(ErrorFilter::Validation);
        call(&*device);
        assert_eq!(scope.pop(), Ok(None), "scope of {name}");
    }
    assert!(ops.borrow().is_empty());
    #[cfg(feature = "graphics")]
    rejected_encoders_when_port_disappears(&*device, &gets);

    // 値を返す 3 つの操作は、中が `None` のときの値を返す。
    let input = || PipelineInput::Wgsl {
        source: "s",
        entry_point: "main",
    };
    gets.borrow_mut().clear();
    assert_eq!(
        device.compute().unwrap().compute_extension_values(),
        ComputeExtensionValues::new()
    );
    gets.borrow_mut().clear();
    assert_eq!(
        device.compute().unwrap().pipeline_cache_key(&input(), true),
        None
    );
    gets.borrow_mut().clear();
    assert_eq!(
        device.compute().unwrap().build_parallelism(),
        std::num::NonZeroU32::MIN
    );
}

/// 記録先を作る 2 操作は、口が無くなると拒否つきの記録先を返す。
#[cfg(feature = "graphics")]
fn rejected_encoders_when_port_disappears(
    device: &dyn Device,
    gets: &std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>,
) {
    use fandhe_silicon_core::render_target::RenderTargetHandle;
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
        let encoder = make(device, &target);
        assert_eq!(encoder.__backend_generation(), 7, "generation of {op}");
        assert_eq!(encoder.__backend_id(), 0, "id of {op}");
        assert_eq!(encoder.__backend_device_id(), 0, "device id of {op}");
        assert_eq!(
            encoder.__backend_rejected(),
            Some(&ContractError::Unsupported {
                op,
                backend: BackendKind::Vulkan,
            }),
            "rejection of {op}"
        );
    }
}

/// 複素数の演算の引数が、値を変えずに中へ届くこと。
fn port_complex_values(device: &dyn Device, args: &std::rc::Rc<std::cell::RefCell<Vec<u64>>>) {
    use fandhe_silicon_core::complex::{ComplexBuffer, ComplexOp, ComplexPrecision};
    use fandhe_silicon_core::execution::CommandEncoder;
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

    let [a, b, out] =
        [31, 32, 33].map(|id| BufferHandle::__backend_new(1, id, 1, 64, BufferUsage::STORAGE));
    let at = |buffer, offset| ComplexBuffer { buffer, offset };
    args.borrow_mut().clear();
    device
        .complex()
        .unwrap()
        .record_complex(
            &mut CommandEncoder::__backend_new(1, None),
            ComplexOp::Div,
            ComplexPrecision::Bf16,
            2,
            &[at(&a, 8), at(&b, 16)],
            at(&out, 24),
        )
        .unwrap();
    let mut expected = complex_codes(ComplexOp::Div, ComplexPrecision::Bf16).to_vec();
    expected.extend([2, 31, 8, 32, 16, 33, 24]);
    assert_eq!(*args.borrow(), expected);
}

/// ports を持たない操作（メモリ・投入）の件数。
fn failable_ops_without_ports() -> usize {
    52 + 2 * usize::from(cfg!(feature = "native-blocking-wait"))
        + usize::from(cfg!(feature = "ext-interop"))
}

/// 任意の口の操作の戻り値と引数の並びが変わらないこと。
fn port_values(
    device: &dyn Device,
    buffer: &fandhe_silicon_core::memory::BufferHandle,
    args: &std::rc::Rc<std::cell::RefCell<Vec<u64>>>,
) {
    use fandhe_silicon_core::compile_diagnostic::{CompileDiagnostic, DiagnosticSeverity};
    use fandhe_silicon_core::compute_extension::PipelineExtensionValues;
    use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, PipelineHandle};
    use fandhe_silicon_core::pipeline_cache::{PipelineCacheDescriptor, PipelineCreationOptions};
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QueryType};
    use fandhe_silicon_core::sampler::SamplerDescriptor;
    use fandhe_silicon_core::texture::{
        ExternalTextureDescriptor, ExternalTextureFormat, TextureViewDescriptor,
    };

    let input = || PipelineInput::Wgsl {
        source: "s",
        entry_point: "main",
    };
    let layout = BindingLayout::new(vec![0]);
    let pipeline = PipelineHandle::__backend_new(1, 1);
    let compute = device.compute().unwrap();
    assert_eq!(
        compute
            .create_pipeline(input(), &layout)
            .unwrap()
            .__backend_id(),
        51
    );
    assert_eq!(
        compute
            .begin_create_pipeline(input(), &layout)
            .unwrap()
            .run()
            .unwrap()
            .__backend_id(),
        55
    );
    assert_eq!(compute.build_parallelism().get(), 3);
    assert_eq!(
        compute.compute_extension_values(),
        ComputeExtensionValues::new().with_max_cluster_size(8)
    );
    assert_eq!(
        compute
            .compute_pipeline_extension_values(&pipeline, [1, 1, 1], &[])
            .unwrap(),
        PipelineExtensionValues::new().with_max_cluster_size(4)
    );
    assert_eq!(
        compute
            .create_pipeline_checked(input(), &layout, &[])
            .unwrap()
            .__backend_id(),
        52
    );
    assert_eq!(
        compute
            .create_pipeline_with_requirements(input(), &layout, &[])
            .unwrap()
            .__backend_id(),
        53
    );
    assert_eq!(
        compute
            .create_pipeline_checked_with_requirements(input(), &layout, &[], &[])
            .unwrap()
            .__backend_id(),
        54
    );
    assert_eq!(
        compute.pipeline_cache_key(&input(), true),
        Some(scoped_device::cache_key(true))
    );
    assert_eq!(
        compute.compile_diagnostics(input(), &layout).unwrap(),
        vec![CompileDiagnostic::new(DiagnosticSeverity::Warning, "w")]
    );
    assert_eq!(
        compute.pipeline_compile_info(&pipeline).unwrap(),
        scoped_device::compile_info()
    );
    assert_eq!(compute.pipeline_occupancy(&pipeline, 64, 0).unwrap(), 7);
    args.borrow_mut().clear();
    let asked = PipelineHandle::__backend_new(29, 1);
    assert_eq!(compute.pipeline_max_threads(&asked).unwrap(), 896);
    assert_eq!(*args.borrow(), [29]);
    args.borrow_mut().clear();
    assert_eq!(
        compute.pipeline_binding_layout(&asked).unwrap().slots,
        [3, 1, 1]
    );
    assert_eq!(*args.borrow(), [29]);

    let caches = device.pipeline_caches().unwrap();
    let mut desc = PipelineCacheDescriptor::new();
    desc.label = Some("four");
    let mut cache = caches.create_cache(&desc).unwrap();
    assert_eq!(cache.__backend_device_id(), 11);
    assert_eq!(cache.__backend_contents::<u64>(), Some(&4));
    assert_eq!(
        caches.pipeline_cache_data(&mut cache).unwrap(),
        4u64.to_le_bytes()
    );
    args.borrow_mut().clear();
    let mut options = PipelineCreationOptions::new();
    for expected in [vec![], vec![4]] {
        let (made, report) = compute
            .create_pipeline_reported(input(), &layout, &options)
            .unwrap();
        assert_eq!(made.__backend_id(), 56);
        assert_eq!(report, scoped_device::creation_report());
        assert_eq!(*args.borrow(), expected);
        options.cache = Some(&cache);
    }

    let textures = device.textures().unwrap();
    let texture = textures
        .create_texture(&scoped_device::texture_desc())
        .unwrap();
    assert_eq!(texture.__backend_id(), 61);
    let view = textures
        .create_view(&texture, &TextureViewDescriptor::new())
        .unwrap();
    assert_eq!(view.__backend_id(), 64);
    assert!(std::ptr::eq(view.texture(), &texture));
    let external_desc = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
    let external = textures
        .create_external_texture(&external_desc, &[&view])
        .unwrap();
    assert_eq!(external.__backend_id(), 65);
    assert_eq!(
        textures
            .create_sampler(&SamplerDescriptor::default())
            .unwrap()
            .__backend_id(),
        62
    );

    port_binding_values(device, buffer, args);
    port_complex_values(device, args);

    let queries = device.query_sets().unwrap();
    let set = queries
        .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 4))
        .unwrap();
    assert_eq!(set.__backend_id(), 63);
    assert_eq!(queries.timestamp_period(), Ok(1.5));
    args.borrow_mut().clear();
    let set = QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 4);
    let mut encoder = CommandEncoder::__backend_new(1, None);
    queries.write_timestamp(&mut encoder, &set, 2).unwrap();
    queries
        .resolve_query_set(&mut encoder, &set, 1, 3, buffer, 16)
        .unwrap();
    assert_eq!(*args.borrow(), vec![2, 1, 3, 16]);

    #[cfg(feature = "ext-interop")]
    port_interop_values(device);
    #[cfg(feature = "native-blocking-wait")]
    {
        use fandhe_silicon_core::memory::BufferUsage;
        args.borrow_mut().clear();
        let output = fandhe_silicon_core::memory::BufferHandle::__backend_new(
            1,
            31,
            1,
            8,
            BufferUsage::STORAGE,
        );
        let marker = fandhe_silicon_core::memory::BufferHandle::__backend_new(
            1,
            32,
            1,
            8,
            BufferUsage::STORAGE,
        );
        device
            .native_kernels()
            .unwrap()
            .run(
                &scoped_device::native_request(),
                &[buffer],
                &output,
                &marker,
            )
            .unwrap();
        assert_eq!(*args.borrow(), vec![31, 32]);
    }
}

/// 束縛の 3 操作に渡した記述子の値が、変わらず中へ届くこと。
fn port_binding_values(
    device: &dyn Device,
    buffer: &fandhe_silicon_core::memory::BufferHandle,
    args: &std::rc::Rc<std::cell::RefCell<Vec<u64>>>,
) {
    use fandhe_silicon_core::binding::{
        BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor, BindGroupLayoutFlags,
        BindingDeclaration, BindingResource, BindingType, BufferBinding, BufferBindingType,
        PipelineLayoutDescriptor, ShaderStageSet,
    };
    let bindings = device.bindings().unwrap();
    args.borrow_mut().clear();

    let declarations = [BindingDeclaration::new(
        5,
        ShaderStageSet::COMPUTE,
        BindingType::buffer(BufferBindingType::Uniform),
    )];
    let mut desc = BindGroupLayoutDescriptor::new(&declarations)
        .with_flags(BindGroupLayoutFlags::NON_UNIFORM_INDEXING);
    desc.label = Some("a");
    let layout = bindings.create_bind_group_layout(&desc).unwrap();
    assert_eq!(layout.__backend_device_id(), 11);
    assert_eq!(layout.entries(), declarations);
    assert_eq!(layout.flags(), BindGroupLayoutFlags::NON_UNIFORM_INDEXING);

    let groups = [None, Some(&layout)];
    let mut desc = PipelineLayoutDescriptor::new(&groups, 8);
    desc.label = Some("bb");
    let pipeline_layout = bindings.create_pipeline_layout(&desc).unwrap();
    assert_eq!(
        pipeline_layout.bind_group_layouts(),
        [None, Some(layout.clone())]
    );
    assert_eq!(pipeline_layout.immediate_size(), 8);

    let resource = BindingResource::Buffer(BufferBinding::new(buffer, 4, None));
    let entries = [BindGroupEntry::new(5, resource)];
    let mut desc = BindGroupDescriptor::new(&layout, &entries);
    desc.label = Some("ccc");
    let group = bindings.create_bind_group(&desc).unwrap();
    assert!(std::ptr::eq(group.layout(), &layout));
    assert_eq!(group.entries().len(), 1);
    assert_eq!(group.entries()[0].binding, 5);
    let BindingResource::Buffer(bound) = &group.entries()[0].resource else {
        panic!("a buffer binding");
    };
    assert!(std::ptr::eq(bound.buffer, buffer));
    assert_eq!((bound.offset, bound.size), (4, None));
    assert_eq!(*args.borrow(), [1, 2, 3]);
}

#[cfg(feature = "ext-interop")]
fn port_interop_values(device: &dyn Device) {
    use fandhe_silicon_core::execution::SubmitToken;
    use fandhe_silicon_core::interop::{
        ExternalImageHandle, ExternalMemoryHandle, ExternalSemaphoreHandle,
    };
    let interop = device.external_interop().unwrap();
    let buffer =
        fandhe_silicon_core::memory::BufferHandle::__backend_new(1, 1, 1, 8, BufferUsage::STORAGE);
    let token = || SubmitToken::__backend_new(1, 1, 1);
    assert_eq!(interop.export_memory(&buffer).unwrap().__backend_id(), 64);
    let imported = interop
        .import_memory(
            ExternalMemoryHandle::__backend_new(1, false, None),
            12,
            BufferUsage::STORAGE,
        )
        .unwrap();
    assert_eq!((imported.__backend_id(), imported.size()), (65, 12));
    assert_eq!(
        interop.export_semaphore(token()).unwrap().__backend_id(),
        66
    );
    let sem = || ExternalSemaphoreHandle::__backend_new(1, false);
    assert_eq!(interop.import_semaphore(sem()).unwrap().__backend_id(), 67);
    assert_eq!(
        interop
            .export_image(scoped_device::image_desc())
            .unwrap()
            .__backend_id(),
        68
    );
    assert_eq!(
        interop
            .import_image(
                ExternalImageHandle::__backend_new(1, false),
                scoped_device::image_desc()
            )
            .unwrap()
            .__backend_id(),
        69
    );
    let (exported, value) = interop.export_semaphore_timeline(token()).unwrap();
    assert_eq!((exported.__backend_id(), value), (70, 9));
    assert_eq!(
        interop
            .import_semaphore_timeline(sem(), 5)
            .unwrap()
            .__backend_id(),
        5
    );
}

/// 描画の操作の戻り値と、同じ型の引数の並びが変わらないこと。
#[cfg(feature = "graphics")]
fn graphics_values(
    device: &dyn Device,
    buffer: &fandhe_silicon_core::memory::BufferHandle,
    args: &std::rc::Rc<std::cell::RefCell<Vec<u64>>>,
) {
    use fandhe_silicon_core::binding::{BindGroup, BindGroupLayout, BindGroupLayoutDescriptor};
    use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle};
    use fandhe_silicon_core::graphics::{
        ColorTargetState, CompareFunction, DepthConfig, DepthFormat, DrawRange, FragmentState,
        IndexFormat, IndexedDrawRange, PixelFormat, RenderPipelineDescriptor, ScissorRect,
        ShaderModuleSource, VertexState, Viewport,
    };
    use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
    use fandhe_silicon_core::render_target::RenderTargetHandle;
    use fandhe_silicon_core::texture_format::TextureFormat;

    let vs = || PipelineInput::Wgsl {
        source: "vs",
        entry_point: "main",
    };
    let fs = || PipelineInput::Wgsl {
        source: "fsx",
        entry_point: "main",
    };
    let layout = BindingLayout::new(vec![0]);
    let pipeline = PipelineHandle::__backend_new(1, 1);
    let gfx = device.graphics().unwrap();
    let take = || std::mem::take(&mut *args.borrow_mut());

    args.borrow_mut().clear();
    let ids = [
        gfx.create_render_pipeline(vs(), fs(), &layout).unwrap(),
        gfx.create_render_pipeline_with_depth(vs(), fs(), &layout, DepthFormat::Depth32Float)
            .unwrap(),
        gfx.create_render_pipeline_with_requirements(vs(), fs(), &layout, &[])
            .unwrap(),
        gfx.create_render_pipeline_with_depth_and_requirements(
            vs(),
            fs(),
            &layout,
            DepthFormat::Depth32Float,
            &[],
        )
        .unwrap(),
    ]
    .map(|p| p.__backend_id());
    assert_eq!(ids, [71, 72, 73, 74]);
    assert_eq!(take(), vec![2, 3, 2, 3, 2, 3, 2, 3]);

    let targets = [Some(ColorTargetState::new(TextureFormat::Rgba8Unorm))];
    let mut fragment = FragmentState::new(ShaderModuleSource::Wgsl { source: "fsx" });
    fragment.targets = &targets;
    let mut desc =
        RenderPipelineDescriptor::new(VertexState::new(ShaderModuleSource::Wgsl { source: "vs" }));
    desc.fragment = Some(fragment);
    let described = gfx.create_render_pipeline_with_descriptor(&desc).unwrap();
    assert_eq!(described.__backend_id(), 75);
    assert_eq!(take(), vec![2, 3, 1]);

    let made = PipelineHandle::__backend_new(73, 1);
    assert_eq!(
        gfx.render_pipeline_binding_layout(&made),
        Ok(BindingLayout::new(vec![7, 5]))
    );
    assert_eq!(take(), vec![73]);

    let target = gfx
        .create_offscreen_target(5, 3, PixelFormat::Rgba8Unorm)
        .unwrap();
    assert_eq!(target.__backend_id(), 81);
    assert_eq!(take(), vec![5, 3]);
    let depth = DepthConfig {
        format: DepthFormat::Depth32Float,
        clear_value: 1.0,
        compare: CompareFunction::Less,
        write_enabled: true,
    };
    let (color, depth_target) = gfx
        .create_offscreen_target_with_depth(6, 4, PixelFormat::Rgba8Unorm, depth)
        .unwrap();
    assert_eq!(
        (color.__backend_id(), depth_target.__backend_id()),
        (82, 83)
    );
    assert_eq!(take(), vec![6, 4]);

    let mut encoder = gfx.create_render_encoder(&target);
    assert_eq!(encoder.__backend_id(), 91);
    assert_eq!(encoder.__backend_generation(), 1);
    assert_eq!(encoder.__backend_device_id(), 11);
    assert_eq!(encoder.__backend_rejected(), None);
    let deep = gfx.create_render_encoder_with_depth(&color, &depth_target, [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(deep.__backend_id(), 92);
    assert_eq!(take(), vec![82, 83, u64::from(1.0f32.to_bits())]);

    gfx.draw(&mut encoder, &pipeline, buffer, 9).unwrap();
    assert_eq!(take(), vec![buffer.__backend_id(), 9]);
    gfx.draw_ex(&mut encoder, &pipeline, buffer, 9, &[])
        .unwrap();
    assert_eq!(take(), vec![buffer.__backend_id(), 9, 0]);
    gfx.set_pipeline(&mut encoder, &pipeline).unwrap();
    gfx.set_vertex_buffer(&mut encoder, 2, buffer, 16, Some(8))
        .unwrap();
    assert_eq!(take(), vec![2, 16, 8]);
    gfx.set_index_buffer(&mut encoder, buffer, IndexFormat::Uint16, 4, Some(12))
        .unwrap();
    assert_eq!(take(), vec![1, 4, 12]);
    gfx.set_immediates(&mut encoder, 8, &[0; 4]).unwrap();
    assert_eq!(take(), vec![8, 4]);
    let bind_layout = BindGroupLayout::__backend_new(17, &BindGroupLayoutDescriptor::new(&[]));
    let group = BindGroup::__backend_new(17, &bind_layout, &[]);
    gfx.set_bind_group(&mut encoder, 3, &group, &[256, 512])
        .unwrap();
    assert_eq!(take(), vec![3, 17, 256, 512]);
    let bits = |v: f32| u64::from(v.to_bits());
    gfx.set_viewport(
        &mut encoder,
        Viewport {
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
            min_depth: 0.25,
            max_depth: 0.75,
        },
    )
    .unwrap();
    assert_eq!(
        take(),
        vec![
            bits(1.0),
            bits(2.0),
            bits(3.0),
            bits(4.0),
            bits(0.25),
            bits(0.75)
        ]
    );
    gfx.set_scissor_rect(
        &mut encoder,
        ScissorRect {
            x: 1,
            y: 2,
            width: 3,
            height: 4,
        },
    )
    .unwrap();
    assert_eq!(take(), vec![1, 2, 3, 4]);
    gfx.set_blend_constant(&mut encoder, [0.5, 1.5, 2.5, 3.5])
        .unwrap();
    assert_eq!(take(), vec![bits(0.5), bits(1.5), bits(2.5), bits(3.5)]);
    gfx.set_stencil_reference(&mut encoder, 6).unwrap();
    assert_eq!(take(), vec![6]);
    gfx.draw_range(
        &mut encoder,
        DrawRange {
            first_vertex: 2,
            vertex_count: 3,
            first_instance: 4,
            instance_count: 5,
        },
    )
    .unwrap();
    assert_eq!(take(), vec![2, 3, 4, 5]);
    gfx.draw_indexed(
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
    assert_eq!(
        take(),
        vec![6, 7, u64::from((-8i32).cast_unsigned()), 9, 10]
    );
    gfx.draw_mesh_tasks(&mut encoder, [2, 3, 4]).unwrap();
    assert_eq!(take(), vec![2, 3, 4]);
    gfx.draw_mesh_tasks_indirect(&mut encoder, buffer, 32)
        .unwrap();
    assert_eq!(take(), vec![buffer.__backend_id(), 32]);
    gfx.multi_draw_mesh_tasks_indirect(&mut encoder, buffer, 32, 5)
        .unwrap();
    assert_eq!(take(), vec![buffer.__backend_id(), 32, 5]);
    gfx.multi_draw_mesh_tasks_indirect_count(&mut encoder, buffer, 32, buffer, 48, 7)
        .unwrap();
    assert_eq!(
        take(),
        vec![buffer.__backend_id(), 32, buffer.__backend_id(), 48, 7]
    );
    gfx.insert_debug_marker(&mut encoder, "ab").unwrap();
    gfx.push_debug_group(&mut encoder, "abc").unwrap();
    gfx.pop_debug_group(&mut encoder).unwrap();
    assert_eq!(take(), vec![2, 3]);
    let set = QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 4);
    gfx.write_timestamp(&mut encoder, &set, 3).unwrap();
    gfx.begin_pipeline_statistics_query(&mut encoder, &set, 2)
        .unwrap();
    assert_eq!(take(), vec![3, 2]);
    let mut copy = fandhe_silicon_core::execution::CommandEncoder::__backend_new(1, None);
    gfx.copy_target_to_buffer(&mut copy, &target, buffer, 24)
        .unwrap();
    assert_eq!(take(), vec![81, 24]);
    assert_eq!(gfx.submit_render(encoder, &[]).unwrap().sequence, 105);
    gfx.destroy_offscreen_target(RenderTargetHandle::__backend_new(1, 1, 1));
}

// DEV-174
#[cfg(feature = "graphics")]
#[test]
fn a_rejected_encoder_is_copied_when_an_operation_returns() {
    use fandhe_silicon_core::execution::PipelineHandle;
    use fandhe_silicon_core::render_target::RenderTargetHandle;

    let target = RenderTargetHandle::__backend_new(1, 1, 1);
    let pipeline = PipelineHandle::__backend_new(1, 1);
    let buffer =
        fandhe_silicon_core::memory::BufferHandle::__backend_new(1, 1, 1, 8, BufferUsage::STORAGE);
    for make in [
        (|d: &dyn Device, t: &RenderTargetHandle| d.graphics().unwrap().create_render_encoder(t))
            as fn(&dyn Device, &RenderTargetHandle) -> _,
        |d, t| {
            d.graphics()
                .unwrap()
                .create_render_encoder_with_depth(t, t, [0.0; 4])
        },
    ] {
        let (mut inner, _, _) = Counted::new(None);
        inner.reject = Some(alloc_failed());
        let device = __backend_scoped(Box::new(inner));

        let scope = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
        let mut encoder = make(&*device, &target);
        assert_eq!(scope.pop(), Ok(None));

        let scope = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
        let result = device
            .graphics()
            .unwrap()
            .draw(&mut encoder, &pipeline, &buffer, 3);
        assert_eq!(result, Err(alloc_failed()));
        drop(scope);
        assert_eq!(
            device.errors().take_uncaptured_errors(),
            (vec![alloc_failed()], 0)
        );
    }
}

// ERR-71・ERR-74
#[test]
fn diagnostic_ports_reach_the_inner_device() {
    let (inner, ops, _) = Counted::new(None);
    let device = __backend_scoped(Box::new(inner));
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
    scoped_device::check_drm_queries(&*__backend_scoped(Box::new(inner)));
}

#[cfg(all(feature = "ext-interop", unix))]
#[test]
fn dma_buf_exports_reach_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    let buffer = BufferHandle::__backend_new(0, 7, 1, 8, BufferUsage::EXPORTABLE_DMA_BUF);
    scoped_device::check_dma_buf_exports(&*__backend_scoped(Box::new(inner)), &buffer);
}

#[cfg(feature = "ext-interop")]
#[test]
fn process_exports_reach_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    let buffer = BufferHandle::__backend_new(0, 7, 1, 8, BufferUsage::EXPORTABLE);
    scoped_device::check_process_exports(&*__backend_scoped(Box::new(inner)), &buffer);
}

#[cfg(feature = "ext-interop")]
#[test]
fn shared_events_reach_the_wrapped_device() {
    let (inner, _, _) = Counted::new(None);
    scoped_device::check_shared_events(&*__backend_scoped(Box::new(inner)));
}
