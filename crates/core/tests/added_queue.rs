//! 追加の列を作る口と、包む型の転送の公開テスト（TASK-326 のポインタのみ）。
//!
//! 全 method を自分で持つ試験用の device の追加の列は、呼び出しを `added` の後に控える。
//! 包みの追加の列の操作が中の追加の列へ 1 回ずつ届き、既定の列へ流れないことを確かめる。機材には触れない。

mod scoped_device;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::capture::CaptureDestination;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::{ContractError, RetryPolicy};
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes, UncapturedErrorNotify};
#[cfg(feature = "api-validation")]
use fandhe_silicon_core::execution::Binding;
use fandhe_silicon_core::execution::{CommandQueue, QueueDescriptor};
use fandhe_silicon_core::instance_flags::InstanceFlags;
use fandhe_silicon_core::launch_attributes::LaunchAttributes;
#[cfg(feature = "api-validation")]
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::scoped_device::{__backend_scoped, __backend_with_flags};
#[cfg(feature = "api-validation")]
use fandhe_silicon_core::validation_layer::ValidationLayer;

use scoped_device::*;

type Row = (
    &'static str,
    fn(&dyn CommandQueue) -> Result<(), ContractError>,
);

/// 追加の列の操作の表。`CommandQueue` の全 method を 1 行ずつ持つ。
fn rows() -> Vec<Row> {
    vec![
        ("submit", |q| q.submit(encoder(), &[]).map(drop)),
        ("submit_many", |q| {
            q.submit_many(vec![encoder()], &[], &[]).map(drop)
        }),
        ("submit_with_residency_sets", |q| {
            q.submit_with_residency_sets(vec![encoder()], &[], &[], &[&residency_set()])
                .map(drop)
        }),
        ("submit_ex", |q| {
            q.submit_ex(encoder(), &[], RetryPolicy::NotIdempotent)
                .map(drop)
        }),
        ("dispatch_ex", |q| {
            q.dispatch_ex(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
        }),
        ("dispatch", |q| {
            q.dispatch(&mut encoder(), &pipeline(), &[], [1, 1, 1])
        }),
        ("dispatch_indirect_ex", |q| {
            q.dispatch_indirect_ex(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                &buffer(),
                0,
                [1, 1, 1],
                &[],
            )
        }),
        ("begin_capture", |q| {
            q.begin_capture(&CaptureDestination::DeveloperTools)
                .map(drop)
        }),
        ("set_encoder_label", |q| {
            q.set_encoder_label(&mut encoder(), "secret pass")
        }),
        ("dispatch_threads_ex", |q| {
            q.dispatch_threads_ex(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
        }),
        ("dispatch_checked", |q| {
            q.dispatch_checked(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
        }),
        ("check_bindings", |q| {
            q.check_bindings(&pipeline(), &[], &[], &[]).map(drop)
        }),
        ("dispatch_prechecked", |q| {
            let pipeline = pipeline();
            let checked = empty_checked(&pipeline);
            q.dispatch_prechecked(&mut encoder(), &checked, [1, 1, 1], [1, 1, 1], &[])
        }),
        ("dispatch_with_attributes", |q| {
            q.dispatch_with_attributes(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                [2, 1, 1],
                [1, 1, 1],
                &[],
                &LaunchAttributes::new().with_cluster_size([2, 1, 1]),
            )
        }),
        ("dispatch_with_options", |q| {
            let set = query_set();
            q.dispatch_with_options(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &timed(&set),
            )
        }),
        ("dispatch_checked_with_options", |q| {
            let set = query_set();
            q.dispatch_checked_with_options(
                &mut encoder(),
                &pipeline(),
                &[],
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &timed(&set),
            )
        }),
        ("dispatch_prechecked_with_options", |q| {
            let (pipeline, set) = (pipeline(), query_set());
            let checked = empty_checked(&pipeline);
            q.dispatch_prechecked_with_options(
                &mut encoder(),
                &checked,
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &timed(&set),
            )
        }),
        #[cfg(feature = "native-blocking-wait")]
        ("wait_blocking", |q| q.wait_blocking(token(), None)),
        #[cfg(feature = "ext-interop")]
        ("submit_exportable", |q| {
            q.submit_exportable(encoder(), &[], true).map(drop)
        }),
        ("create_encoder", |q| {
            let _ = q.create_encoder();
            Ok(())
        }),
        ("poll", |q| {
            let _ = q.poll(token());
            Ok(())
        }),
        ("poll_ex", |q| {
            let _ = q.poll_ex(token());
            Ok(())
        }),
        ("on_complete", |q| {
            q.on_complete(token(), Box::new(|_| {}));
            Ok(())
        }),
        ("gpu_timing", |q| {
            let _ = q.gpu_timing(token());
            Ok(())
        }),
        ("max_buffer_bytes", |q| {
            let _ = q.max_buffer_bytes();
            Ok(())
        }),
    ]
}

/// feature の裏の method を含めて、表が `CommandQueue` の全 method を持つ。
#[test]
fn the_table_covers_every_declared_method() {
    let src = include_str!("../src/execution/submit.rs");
    let start = src.find("pub trait CommandQueue").expect("trait");
    let body = &src[start..start + src[start..].find("\n}\n").expect("end")];
    let mut declared: Vec<&str> = body
        .lines()
        .filter_map(|line| line.strip_prefix("    fn "))
        .map(|tail| &tail[..tail.find(['(', '<']).expect("name end")])
        .filter(|name| {
            (cfg!(feature = "native-blocking-wait") || *name != "wait_blocking")
                && (cfg!(feature = "ext-interop") || *name != "submit_exportable")
        })
        .collect();
    declared.sort_unstable();
    declared.dedup();
    let mut covered: Vec<&str> = rows().into_iter().map(|(name, _)| name).collect();
    covered.sort_unstable();
    assert_eq!(covered, declared);
}

/// 包みの追加の列を 1 本作り、表の操作が中の追加の列へ 1 回ずつ届くことを見る。
fn check_added(device: &dyn Device, ops: &Log) {
    ops.borrow_mut().clear();
    let queue = device
        .create_queue(&QueueDescriptor::default())
        .expect("the test device opens a queue");
    assert_eq!(*ops.borrow(), ["create_queue"]);
    for (name, call) in rows() {
        ops.borrow_mut().clear();
        assert_eq!(call(&*queue), Ok(()), "{name}");
        assert_eq!(*ops.borrow(), ["added", name], "{name}");
    }
}

#[test]
fn the_scoped_queue_reaches_the_added_queue() {
    let (inner, ops, _) = Counted::new(None);
    check_added(&*__backend_scoped(Box::new(inner)), &ops);
}

#[cfg(feature = "api-validation")]
#[test]
fn the_validation_queue_reaches_the_added_queue() {
    let (inner, ops, _) = Counted::new(None);
    check_added(&ValidationLayer::new(Box::new(inner)), &ops);
}

#[test]
fn create_queue_errors_reach_the_scope() {
    let lost = ContractError::AllocationFailed { requested_bytes: 8 };
    let (inner, _, _) = Counted::new(Some(lost.clone()));
    let device = __backend_scoped(Box::new(inner));
    let scope = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
    let result = device.create_queue(&QueueDescriptor::default()).map(drop);
    assert_eq!(result, Err(lost.clone()));
    assert!(scope.pop().unwrap().is_some());
}

#[test]
fn errors_of_the_added_queue_reach_the_scope() {
    let lost = ContractError::AllocationFailed { requested_bytes: 8 };
    let (mut inner, _, _) = Counted::new(Some(lost.clone()));
    inner.added_opens = true;
    let device = __backend_scoped(Box::new(inner));
    let queue = device
        .create_queue(&QueueDescriptor::default())
        .expect("opens");
    let scope = device.errors().push_error_scope(ErrorFilter::OutOfMemory);
    assert_eq!(queue.submit(encoder(), &[]).map(drop), Err(lost.clone()));
    assert!(scope.pop().unwrap().is_some());
    assert_eq!(device.errors().take_uncaptured_errors(), (vec![], 0));
}

#[test]
fn the_strict_flag_applies_to_the_added_queue() {
    let (inner, ops, _) = Counted::new(None);
    let device = __backend_with_flags(Box::new(inner), InstanceFlags::STRICT_WEBGPU_COMPLIANCE);
    let queue = device
        .create_queue(&QueueDescriptor::default())
        .expect("create_queue itself is passed through");
    for (name, call) in rows() {
        let gated = matches!(
            name,
            "submit_with_residency_sets"
                | "submit_exportable"
                | "begin_capture"
                | "dispatch_with_attributes"
        );
        if !gated {
            continue;
        }
        ops.borrow_mut().clear();
        assert_eq!(
            call(&*queue),
            Err(ContractError::Unsupported {
                op: name,
                backend: BackendKind::Vulkan,
            }),
            "{name}"
        );
        assert!(ops.borrow().is_empty(), "{name} reached the inner queue");
    }
}

#[cfg(feature = "api-validation")]
#[test]
fn the_validation_layer_checks_usage_on_the_added_queue() {
    let (inner, ops, _) = Counted::new(None);
    let device = ValidationLayer::new(Box::new(inner));
    let buffer = device
        .memory()
        .allocate(8, BufferUsage::MAP_READ)
        .expect("allocate");
    let queue = device
        .create_queue(&QueueDescriptor::default())
        .expect("opens");
    ops.borrow_mut().clear();
    let bindings = [Binding::new(0, &buffer, 0)];
    let result = queue.dispatch(&mut encoder(), &pipeline(), &bindings, [1, 1, 1]);
    assert!(matches!(result, Err(ContractError::ValidationFailed(_))));
    assert!(ops.borrow().is_empty(), "the inner queue was reached");
}
