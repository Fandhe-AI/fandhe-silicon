//! device を包む型の転送の公開テスト（TASK-140 のポインタのみ）。
//!
//! 全 method を自分で持つ試験用の device を `__backend_scoped` で包み、中の同じ method へ 1 回ずつ届くこと、
//! 値が変わらないこと、`Err` の複製が範囲へ入ること、包みを外せること、`destroy` が中へ届くことを確かめる。機材には触れない。

mod scoped_device;

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::device::{Device, DeviceOwnership, as_custom};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes, UncapturedErrorNotify};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::scoped_device::{__backend_scoped, __backend_unscoped};

use scoped_device::{Counted, failable, others};

/// 全操作の件数。feature で増える method を足す。
fn all_ops() -> usize {
    25 + 2 * usize::from(cfg!(feature = "native-blocking-wait"))
        + usize::from(cfg!(feature = "ext-interop"))
}

/// `Result` を返す操作の件数。
fn failable_ops() -> usize {
    10 + 2 * usize::from(cfg!(feature = "native-blocking-wait"))
        + usize::from(cfg!(feature = "ext-interop"))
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
