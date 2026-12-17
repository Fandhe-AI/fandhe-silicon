//! device を包む型の転送の公開テスト（TASK-140 のポインタのみ）。
//!
//! 全 method を自分で持つ試験用の device を `__backend_scoped` で包み、中の同じ method へ 1 回ずつ届くこと、
//! 値が変わらないこと、`Err` の複製が範囲へ入ること、包みを外せること、`destroy` が中へ届くことを確かめる。機材には触れない。

mod scoped_device;

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::compute_extension::ComputeExtensionValues;
use fandhe_silicon_core::device::{Device, DeviceOwnership, as_custom};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes, UncapturedErrorNotify};
use fandhe_silicon_core::execution::PipelineInput;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::scoped_device::{__backend_scoped, __backend_unscoped};

use scoped_device::{Counted, Ports, failable, others, port_failable, port_others};

/// 全操作の件数。feature で増える method を足す。
fn all_ops() -> usize {
    42 + 3 * usize::from(cfg!(feature = "native-blocking-wait"))
        + 9 * usize::from(cfg!(feature = "ext-interop"))
}

/// `Result` を返す操作の件数。
fn failable_ops() -> usize {
    22 + 3 * usize::from(cfg!(feature = "native-blocking-wait"))
        + 9 * usize::from(cfg!(feature = "ext-interop"))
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
    let ported: Vec<(&str, &str)> = vec![
        ("ComputeOps", include_str!("../src/execution/compute.rs")),
        ("TextureOps", include_str!("../src/texture/ops.rs")),
        ("QuerySetOps", include_str!("../src/query_set.rs")),
        #[cfg(feature = "ext-interop")]
        ("ExternalInterop", include_str!("../src/interop.rs")),
        #[cfg(feature = "native-blocking-wait")]
        ("NativeKernelOps", include_str!("../src/native_kernel.rs")),
    ];
    for (name, src) in ported {
        let squeezed = squeeze(impl_body(ops_src, name, "ScopedDevice"));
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
    }
    let traits = [
        ("Device", include_str!("../src/device.rs")),
        ("Capabilities", include_str!("../src/capability.rs")),
        ("MemoryOps", include_str!("../src/memory/ops.rs")),
        ("CommandQueue", include_str!("../src/execution/submit.rs")),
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
    assert_eq!(device.query(FeatureId("k")), CapabilityLevel::S1);
    assert_eq!(device.limits().max_buffer_bytes, 1 << 20);
    assert_eq!(device.backend(), BackendKind::Vulkan);
    assert_eq!(device.generation(), 7);
    assert!(matches!(device.ownership(), DeviceOwnership::Shared));
    assert_eq!(device.diagnostics().adapter_name, "counted-adapter");
    assert!(gets.borrow().contains(&"backend"));

    port_values(&*device, &buffer, &args);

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

// DEV-174
#[test]
fn a_returning_call_delivers_pending_errors_first() {
    for (name, call) in failable() {
        let (device, got) = device_with_pending();
        let _ = call(&*device);
        assert_eq!(*got.lock().unwrap(), vec![alloc_failed()], "by {name}");
    }
}

// DEV-174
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
    assert!(device.query_sets().is_some());
    #[cfg(feature = "ext-interop")]
    assert!(device.external_interop().is_some());
    #[cfg(feature = "native-blocking-wait")]
    assert!(device.native_kernels().is_some());

    let (inner, _, _) = Counted::with_ports(None, Ports::Nothing);
    let device = __backend_scoped(Box::new(inner));
    assert!(device.compute().is_none());
    assert!(device.textures().is_none());
    assert!(device.query_sets().is_none());
    #[cfg(feature = "ext-interop")]
    assert!(device.external_interop().is_none());
    #[cfg(feature = "native-blocking-wait")]
    assert!(device.native_kernels().is_none());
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

    // 値を返す 2 つの操作は、中が `None` のときの値を返す。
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
}

/// ports を持たない操作（メモリ・投入）の件数。
fn failable_ops_without_ports() -> usize {
    10 + 2 * usize::from(cfg!(feature = "native-blocking-wait"))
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
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QueryType};
    use fandhe_silicon_core::sampler::SamplerDescriptor;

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

    let textures = device.textures().unwrap();
    assert_eq!(
        textures
            .create_texture(&scoped_device::texture_desc())
            .unwrap()
            .__backend_id(),
        61
    );
    assert_eq!(
        textures
            .create_sampler(&SamplerDescriptor::default())
            .unwrap()
            .__backend_id(),
        62
    );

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
