//! 検証の層のバッファの用途の検査の公開テスト（TASK-1563 のポインタのみ）。
//!
//! 試験用の device を `ValidationLayer` で包み、確保の時の用途と食い違う操作が中を呼ばずに
//! `ValidationFailed` で拒まれること、用途を知らない handle は中へ渡ることを確かめる。機材には触れない。

#[macro_use]
#[path = "common/memory_report_ops_stub.rs"]
mod memory_report_ops_stub;

#[macro_use]
#[path = "common/placement_ops.rs"]
mod placement_ops;

mod scoped_device;

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes};
use fandhe_silicon_core::execution::{
    Binding, CheckedBindings, CommandEncoder, DType, DispatchOptions, OperandSpec, PipelineHandle,
};
use fandhe_silicon_core::memory::{
    __BackendStagingRegion, BufferHandle, BufferUsage, MapMode, MappedRange, MappedRangeMut,
    MemoryOps, StagingWrite,
};
use fandhe_silicon_core::query_set::{QuerySetHandle, QueryType};
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::validation_layer::ValidationLayer;

use scoped_device::{Counted, Log};

/// 1 つのバッファを受ける操作の呼び出し。
type Run = fn(&ValidationLayer, &BufferHandle) -> Result<(), ContractError>;

/// 試験用の device を包んだ層と、中が受けた操作の記録。
fn layer() -> (ValidationLayer, Log) {
    let (inner, ops, _) = Counted::new(None);
    (ValidationLayer::new(Box::new(inner)), ops)
}

/// 層を通して確保する。試験用の device はいつも同じ番号の handle を返す。
fn alloc(layer: &ValidationLayer, usage: BufferUsage) -> BufferHandle {
    layer.memory().allocate(8, usage).unwrap()
}

/// 層の表に無い番号の handle。
fn unknown() -> BufferHandle {
    BufferHandle::__backend_new(1, 12, 1, 8, BufferUsage::VERTEX)
}

fn count(ops: &Log, name: &str) -> usize {
    ops.borrow().iter().filter(|n| **n == name).count()
}

fn encoder() -> CommandEncoder {
    CommandEncoder::__backend_new(1, None)
}

fn pipeline() -> PipelineHandle {
    PipelineHandle::__backend_new(1, 1)
}

fn failed_message(result: Result<(), ContractError>) -> String {
    match result {
        Err(ContractError::ValidationFailed(m)) => m,
        other => panic!("expected ValidationFailed, got {other:?}"),
    }
}

/// 操作の名前・要る用途・用途の名前・呼び出し。
fn single_buffer_cases() -> Vec<(&'static str, BufferUsage, &'static str, Run)> {
    #[cfg_attr(not(feature = "native-blocking-wait"), allow(unused_mut))]
    let mut cases: Vec<(&'static str, BufferUsage, &'static str, Run)> = vec![
        ("upload", BufferUsage::UPLOAD, "UPLOAD", |l, b| {
            l.memory().upload(b, 0, &[0; 4])
        }),
        (
            "write_buffer_with",
            BufferUsage::UPLOAD,
            "UPLOAD",
            |l, b| l.memory().write_buffer_with(b, 0, 4).map(drop),
        ),
        (
            "resolve_query_set",
            BufferUsage::QUERY_RESOLVE,
            "QUERY_RESOLVE",
            |l, b| {
                let set = QuerySetHandle::__backend_new(1, 1, 1, QueryType::Timestamp, 4);
                l.query_sets()
                    .unwrap()
                    .resolve_query_set(&mut encoder(), &set, 0, 1, b, 0)
            },
        ),
    ];
    #[cfg(feature = "native-blocking-wait")]
    cases.push((
        "download_blocking",
        BufferUsage::DOWNLOAD,
        "DOWNLOAD",
        |l, b| l.memory().download_blocking(b, 0, 4).map(drop),
    ));
    cases
}

// ERR-78
#[test]
fn a_mismatched_usage_is_rejected_before_the_inner_call() {
    for (name, _, usage_name, run) in single_buffer_cases() {
        let (layer, ops) = layer();
        let buffer = alloc(&layer, BufferUsage::VERTEX);
        let message = failed_message(run(&layer, &buffer));
        assert!(message.contains(name), "{name}: {message}");
        assert!(message.contains(usage_name), "{name}: {message}");
        assert_eq!(count(&ops, name), 0, "{name} reached the inner device");
    }
}

// ERR-78
#[test]
fn a_matching_usage_reaches_the_inner_device_once() {
    for (name, usage, _, run) in single_buffer_cases() {
        let (layer, ops) = layer();
        let buffer = alloc(&layer, usage);
        assert_eq!(run(&layer, &buffer), Ok(()), "{name}");
        assert_eq!(count(&ops, name), 1, "{name}");
    }
}

// ERR-78
#[test]
fn download_async_reports_a_mismatch_through_its_callback_once() {
    let (layer, ops) = layer();
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    layer.memory().download_async(
        &buffer,
        0,
        4,
        Box::new(move |r| sink.lock().unwrap().push(r)),
    );
    {
        let got = got.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert!(matches!(
            &got[0],
            Err(ContractError::ValidationFailed(m)) if m.contains("download_async") && m.contains("DOWNLOAD")
        ));
    }
    assert_eq!(count(&ops, "download_async"), 0);

    let buffer = alloc(&layer, BufferUsage::DOWNLOAD);
    let sink = Arc::clone(&got);
    layer.memory().download_async(
        &buffer,
        0,
        4,
        Box::new(move |r| sink.lock().unwrap().push(r)),
    );
    assert_eq!(count(&ops, "download_async"), 1);
    assert_eq!(got.lock().unwrap()[1], Ok(vec![9]));
}

// ERR-78
#[test]
fn copy_buffer_to_buffer_checks_the_source_then_the_destination() {
    let (layer, ops) = layer();
    let copy = |l: &ValidationLayer, src: &BufferHandle, dst: &BufferHandle| {
        l.memory()
            .copy_buffer_to_buffer(&mut encoder(), src, 0, dst, 0, 4)
    };

    let src = alloc(&layer, BufferUsage::UPLOAD);
    let message = failed_message(copy(&layer, &src, &unknown()));
    assert!(message.contains("copy_buffer_to_buffer") && message.contains("DOWNLOAD"));

    let dst = alloc(&layer, BufferUsage::DOWNLOAD);
    let message = failed_message(copy(&layer, &unknown(), &dst));
    assert!(message.contains("copy_buffer_to_buffer") && message.contains("UPLOAD"));
    assert_eq!(count(&ops, "copy_buffer_to_buffer"), 0);

    let src = alloc(&layer, BufferUsage::DOWNLOAD);
    assert_eq!(copy(&layer, &src, &unknown()), Ok(()));
    let dst = alloc(&layer, BufferUsage::UPLOAD);
    assert_eq!(copy(&layer, &unknown(), &dst), Ok(()));
    assert_eq!(count(&ops, "copy_buffer_to_buffer"), 2);
}

/// 束縛を受ける 11 の操作を、束縛の並びを変えて呼ぶ。`dispatch_prechecked` の組は層を通さずに作り、
/// `dispatch_indirect_ex` の引数のバッファは層が用途を知らないものを渡す。
fn dispatch_all(
    layer: &ValidationLayer,
    bindings: &[Binding<'_>],
) -> Vec<(&'static str, Result<(), ContractError>)> {
    let queue = layer.queue();
    let made_for = pipeline();
    let declared: Vec<_> = bindings
        .iter()
        .map(|b| OperandSpec {
            slot: b.slot,
            dtype: DType::U32,
            shape: &[1],
            stride: &[1],
            alignment: 0,
        })
        .collect();
    let checked =
        CheckedBindings::__backend_check(&made_for, bindings, &[], &declared, |_| Ok(8), 8);
    let Ok(checked) = checked else {
        panic!("the set passes the checks");
    };
    let options = DispatchOptions::new();
    vec![
        (
            "dispatch_with_options",
            queue.dispatch_with_options(
                &mut encoder(),
                &pipeline(),
                bindings,
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &options,
            ),
        ),
        (
            "dispatch_checked_with_options",
            queue.dispatch_checked_with_options(
                &mut encoder(),
                &pipeline(),
                bindings,
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &options,
            ),
        ),
        (
            "dispatch_prechecked_with_options",
            queue.dispatch_prechecked_with_options(
                &mut encoder(),
                &checked,
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &options,
            ),
        ),
        (
            "check_bindings",
            queue
                .check_bindings(&made_for, bindings, &[], &declared)
                .map(drop),
        ),
        (
            "dispatch_prechecked",
            queue.dispatch_prechecked(&mut encoder(), &checked, [1, 1, 1], [1, 1, 1], &[]),
        ),
        (
            "dispatch",
            queue.dispatch(&mut encoder(), &pipeline(), bindings, [1, 1, 1]),
        ),
        (
            "dispatch_with_attributes",
            queue.dispatch_with_attributes(
                &mut encoder(),
                &pipeline(),
                bindings,
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
                &fandhe_silicon_core::launch_attributes::LaunchAttributes::new(),
            ),
        ),
        (
            "dispatch_threads_ex",
            queue.dispatch_threads_ex(
                &mut encoder(),
                &pipeline(),
                bindings,
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
        ),
        (
            "dispatch_ex",
            queue.dispatch_ex(
                &mut encoder(),
                &pipeline(),
                bindings,
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
        ),
        (
            "dispatch_checked",
            queue.dispatch_checked(
                &mut encoder(),
                &pipeline(),
                bindings,
                &[],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            ),
        ),
        (
            "dispatch_indirect_ex",
            queue.dispatch_indirect_ex(
                &mut encoder(),
                &pipeline(),
                bindings,
                &[],
                &unknown(),
                0,
                [1, 1, 1],
                &[],
            ),
        ),
    ]
}

/// 間接の dispatch は、束縛の用途を照らした後に、引数のバッファの `INDIRECT` を照らす。
#[test]
fn dispatch_indirect_ex_checks_the_bindings_then_the_arguments_buffer() {
    let (layer, ops) = layer();
    let run = |binding: &BufferHandle, indirect: &BufferHandle| {
        layer.queue().dispatch_indirect_ex(
            &mut encoder(),
            &pipeline(),
            &[Binding::new(0, binding, 0)],
            &[],
            indirect,
            0,
            [1, 1, 1],
            &[],
        )
    };
    // 試験用の device は毎回同じ識別子を返すので、1 本ずつ確保して使う。
    let neither = alloc(&layer, BufferUsage::VERTEX);
    let message = failed_message(run(&neither, &neither));
    assert!(message.contains("STORAGE"), "{message}");
    let storage = alloc(&layer, BufferUsage::STORAGE);
    let message = failed_message(run(&storage, &storage));
    assert!(
        message.contains("dispatch_indirect_ex") && message.contains("INDIRECT"),
        "{message}"
    );
    assert_eq!(count(&ops, "dispatch_indirect_ex"), 0);

    let both = alloc(&layer, BufferUsage::STORAGE | BufferUsage::INDIRECT);
    assert_eq!(run(&both, &both), Ok(()));
    let indirect = alloc(&layer, BufferUsage::INDIRECT);
    assert_eq!(run(&unknown(), &indirect), Ok(()));
    assert_eq!(count(&ops, "dispatch_indirect_ex"), 2);
}

// ERR-78
#[test]
fn dispatch_checks_every_binding_in_order() {
    for target_first in [true, false] {
        let (layer, ops) = layer();
        let bad = alloc(&layer, BufferUsage::VERTEX);
        let other = unknown();
        let bindings = if target_first {
            [Binding::new(0, &bad, 0), Binding::new(1, &other, 0)]
        } else {
            [Binding::new(0, &other, 0), Binding::new(1, &bad, 0)]
        };
        for (name, result) in dispatch_all(&layer, &bindings) {
            let message = failed_message(result);
            assert!(
                message.contains(name) && message.contains("STORAGE"),
                "{message}"
            );
            assert_eq!(count(&ops, name), 0, "{name} reached the inner device");
        }

        let good = alloc(&layer, BufferUsage::STORAGE);
        let bindings = if target_first {
            [Binding::new(0, &good, 0), Binding::new(1, &other, 0)]
        } else {
            [Binding::new(0, &other, 0), Binding::new(1, &good, 0)]
        };
        for (name, result) in dispatch_all(&layer, &bindings) {
            assert_eq!(result, Ok(()), "{name}");
            assert_eq!(count(&ops, name), 1, "{name}");
        }
    }
}

// ERR-78
#[test]
fn a_freed_handle_and_a_handle_from_before_wrapping_pass_through() {
    let (layer, ops) = layer();
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    assert!(layer.memory().upload(&buffer, 0, &[0; 4]).is_err());
    layer.memory().free(buffer);
    let same_number = BufferHandle::__backend_new(1, 11, 1, 8, BufferUsage::VERTEX);
    assert_eq!(layer.memory().upload(&same_number, 0, &[0; 4]), Ok(()));
    assert_eq!(count(&ops, "upload"), 1);

    let (inner, ops, _) = Counted::new(None);
    let before = inner.allocate(8, BufferUsage::VERTEX).unwrap();
    let layer = ValidationLayer::new(Box::new(inner));
    assert_eq!(layer.memory().upload(&before, 0, &[0; 4]), Ok(()));
    assert_eq!(count(&ops, "upload"), 1);
}

/// 一時資源の用途も、ふつうの確保と同じに覚えて照らす（TASK-326 のポインタ）。
#[test]
fn a_transient_is_checked_like_an_ordinary_buffer() {
    let (layer, ops) = layer();
    let buffer = layer
        .memory()
        .allocate_transient(8, BufferUsage::VERTEX)
        .unwrap();
    assert_eq!(count(&ops, "allocate_transient"), 1);
    assert_eq!(count(&ops, "allocate"), 0);
    failed_message(layer.memory().upload(&buffer, 0, &[0; 4]));
    assert_eq!(count(&ops, "upload"), 0);
}

// ERR-78
#[test]
fn destroy_forwards_and_drops_the_recorded_usage() {
    let (layer, ops) = layer();
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    assert!(layer.memory().upload(&buffer, 0, &[0; 4]).is_err());
    layer.memory().destroy(buffer);
    assert_eq!(count(&ops, "MemoryOps::destroy"), 1);
    // 用途の記録が消えたので、同じ番号の handle は検査されず中へ渡る。
    let same_number = BufferHandle::__backend_new(1, 11, 1, 8, BufferUsage::VERTEX);
    assert_eq!(layer.memory().upload(&same_number, 0, &[0; 4]), Ok(()));
    // 未登録の handle の destroy も中へ渡り、落ちない。
    layer.memory().destroy(unknown());
    assert_eq!(count(&ops, "MemoryOps::destroy"), 2);
}

// ERR-78
#[test]
fn clear_buffer_reaches_the_inner_device_whatever_the_usage() {
    let (layer, ops) = layer();
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    let cleared = layer.memory().clear_buffer(&mut encoder(), &buffer, 0, 4);
    assert_eq!(cleared, Ok(()));
    assert_eq!(count(&ops, "clear_buffer"), 1);
}

// ERR-78
#[test]
fn the_recorded_usage_decides_not_the_handle_usage() {
    let (layer, ops) = layer();
    let _ = alloc(&layer, BufferUsage::VERTEX);
    let claims_upload = BufferHandle::__backend_new(1, 11, 1, 8, BufferUsage::UPLOAD);
    assert!(layer.memory().upload(&claims_upload, 0, &[0; 4]).is_err());
    assert_eq!(count(&ops, "upload"), 0);

    let _ = alloc(&layer, BufferUsage::UPLOAD);
    let claims_vertex = BufferHandle::__backend_new(1, 11, 1, 8, BufferUsage::VERTEX);
    assert_eq!(layer.memory().upload(&claims_vertex, 0, &[0; 4]), Ok(()));
    assert_eq!(count(&ops, "upload"), 1);
}

// ERR-78
#[test]
fn a_rejection_is_copied_into_the_open_scope_once() {
    let (layer, _) = layer();
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    let scope = layer.errors().push_error_scope(ErrorFilter::Validation);
    let returned = layer.memory().upload(&buffer, 0, &[0; 4]).unwrap_err();
    assert_eq!(scope.pop(), Ok(Some(returned)));

    let scope = layer.errors().push_error_scope(ErrorFilter::Validation);
    layer
        .memory()
        .download_async(&buffer, 0, 4, Box::new(|_| {}));
    assert_eq!(scope.pop(), Ok(None));

    let scope = layer.errors().push_error_scope(ErrorFilter::Validation);
    failed_message(map(&layer, &buffer, MapMode::Read));
    assert_eq!(scope.pop(), Ok(None));
}

/// `map_async` を 1 回呼び、コールバックが受けた値を返す。呼ばれた回数が 1 回でなければ失敗する。
fn map(layer: &ValidationLayer, buffer: &BufferHandle, mode: MapMode) -> Result<(), ContractError> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    let callback = Box::new(move |r| sink.lock().unwrap().push(r));
    layer.memory().map_async(buffer, mode, 0, 8, callback);
    let mut got = got.lock().unwrap();
    assert_eq!(got.len(), 1);
    got.remove(0)
}

#[test]
fn map_async_checks_the_usage_of_its_direction() {
    let (read, write) = (BufferUsage::MAP_READ, BufferUsage::MAP_WRITE);
    let rows = [
        (
            MapMode::Read,
            read,
            write | BufferUsage::DOWNLOAD,
            "MAP_READ",
        ),
        (
            MapMode::Write,
            write,
            read | BufferUsage::UPLOAD,
            "MAP_WRITE",
        ),
    ];
    for (mode, needed, other, name) in rows {
        let (layer, ops) = layer();
        let buffer = alloc(&layer, needed);
        assert_eq!(map(&layer, &buffer, mode), Ok(()));
        assert_eq!(count(&ops, "map_async"), 1);

        let (layer, ops) = self::layer();
        let buffer = alloc(&layer, other);
        let message = failed_message(map(&layer, &buffer, mode));
        assert!(message.starts_with("map_async: "), "{message}");
        assert!(message.contains(name), "{message}");
        assert_eq!(count(&ops, "map_async"), 0);
        // 層の表に無い handle は照らさない。
        assert_eq!(map(&layer, &unknown(), mode), Ok(()));
        assert_eq!(count(&ops, "map_async"), 1);
    }
}

#[test]
fn a_loss_reported_by_unmap_or_a_view_stops_the_checks() {
    type Call = fn(&ValidationLayer, &mut BufferHandle) -> Result<(), ContractError>;
    let calls: [Call; 3] = [
        |l, b| l.memory().unmap(b),
        |l, b| l.memory().mapped_range(b, 0, 8).map(drop),
        |l, b| l.memory().mapped_range_mut(b, 0, 8).map(drop),
    ];
    for call in calls {
        let (layer, switches, ops) = switchable();
        let mut buffer = alloc(&layer, BufferUsage::UPLOAD);
        failed_message(map(&layer, &buffer, MapMode::Read));
        switches.lost.set(true);
        let lost = ContractError::DeviceLost { generation: 7 };
        assert_eq!(call(&layer, &mut buffer), Err(lost));
        switches.lost.set(false);
        assert_eq!(map(&layer, &buffer, MapMode::Read), Ok(()));
        assert_eq!(count(&ops, "map_async"), 1);
    }
}

/// 層がロストを覚えるのは、返った値の確定がこの層を通るときだけ。
#[test]
fn finishing_a_staging_write_goes_through_the_layer() {
    let (layer, switches, ops) = switchable();
    let buffer = alloc(&layer, BufferUsage::UPLOAD);
    let write = layer.memory().write_buffer_with(&buffer, 0, 4).unwrap();
    failed_message(map(&layer, &buffer, MapMode::Read));
    switches.lost.set(true);
    let lost = ContractError::DeviceLost { generation: 7 };
    assert_eq!(write.finish(), Err(lost));
    switches.lost.set(false);
    assert_eq!(map(&layer, &buffer, MapMode::Read), Ok(()));
    assert_eq!(count(&ops, "finish_buffer_write"), 0);
}

/// 層と `ScopedDevice` を重ねても、断りと確定の失敗は範囲へ 1 回だけ入る。
#[test]
fn a_staging_write_through_two_wrappers_copies_each_failure_once() {
    let (inner, ops, _) = Counted::new(None);
    let finish_fail = Rc::clone(&inner.finish_fail);
    let layer = ValidationLayer::new(__backend_scoped(Box::new(inner)));

    let buffer = alloc(&layer, BufferUsage::VERTEX);
    let scope = layer.errors().push_error_scope(ErrorFilter::Validation);
    let rejected = layer.memory().write_buffer_with(&buffer, 0, 4).unwrap_err();
    assert_eq!(count(&ops, "write_buffer_with"), 0);
    assert_eq!(scope.suppressed_count(), 0);
    assert_eq!(scope.pop(), Ok(Some(rejected)));

    let buffer = alloc(&layer, BufferUsage::UPLOAD);
    let write = layer.memory().write_buffer_with(&buffer, 0, 4).unwrap();
    let error = ContractError::InvalidArgument("x".into());
    *finish_fail.borrow_mut() = Some(error.clone());
    let scope = layer.errors().push_error_scope(ErrorFilter::Validation);
    assert_eq!(write.finish(), Err(error.clone()));
    assert_eq!(count(&ops, "finish_buffer_write"), 1);
    assert_eq!(scope.suppressed_count(), 0);
    assert_eq!(scope.pop(), Ok(Some(error)));
}

/// 中へ渡ったかを見るため、用途が食い違う `download_async` を 1 回呼び、中の呼び出しの数を返す。
fn download_async_reaches_inner(layer: &ValidationLayer, ops: &Log, buffer: &BufferHandle) -> bool {
    layer
        .memory()
        .download_async(buffer, 0, 4, Box::new(|_| {}));
    count(ops, "download_async") == 1
}

// ERR-78
#[test]
fn checks_stop_after_the_inner_device_reports_its_loss() {
    let (inner, ops, _) = Counted::new(None);
    let upload_fail = std::rc::Rc::clone(&inner.upload_fail);
    let layer = ValidationLayer::new(Box::new(inner));
    let buffer = alloc(&layer, BufferUsage::UPLOAD);
    assert!(!download_async_reaches_inner(&layer, &ops, &buffer));

    let lost = ContractError::DeviceLost { generation: 7 };
    *upload_fail.borrow_mut() = Some(lost.clone());
    assert_eq!(layer.memory().upload(&buffer, 0, &[0; 4]), Err(lost));
    *upload_fail.borrow_mut() = None;

    assert!(download_async_reaches_inner(&layer, &ops, &buffer));
}

// ERR-78
#[test]
fn a_loss_of_another_generation_does_not_stop_the_checks() {
    let (inner, ops, _) = Counted::new(None);
    let upload_fail = std::rc::Rc::clone(&inner.upload_fail);
    let layer = ValidationLayer::new(Box::new(inner));
    let buffer = alloc(&layer, BufferUsage::UPLOAD);
    let other = ContractError::DeviceLost { generation: 3 };
    *upload_fail.borrow_mut() = Some(other.clone());
    assert_eq!(layer.memory().upload(&buffer, 0, &[0; 4]), Err(other));
    *upload_fail.borrow_mut() = None;

    assert!(!download_async_reaches_inner(&layer, &ops, &buffer));
}

// ERR-78
#[test]
fn checks_stop_once_the_inner_generation_differs_from_wrapping() {
    let (inner, ops, _) = Counted::new(None);
    let generation = std::rc::Rc::clone(&inner.generation_now);
    let layer = ValidationLayer::new(Box::new(inner));
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    assert!(layer.memory().upload(&buffer, 0, &[0; 4]).is_err());
    assert_eq!(count(&ops, "upload"), 0);

    generation.set(8);
    assert_eq!(layer.memory().upload(&buffer, 0, &[0; 4]), Ok(()));
    assert_eq!(count(&ops, "upload"), 1);
}

/// 描画・外部連携の操作の呼び出し。記録先は呼び元が持つので、同じ物で続けて呼べる。
#[cfg(any(feature = "graphics", feature = "ext-interop"))]
type UsageRun =
    fn(&ValidationLayer, &mut Recorders, &BufferHandle, &BufferHandle) -> Result<(), ContractError>;

/// 操作が受ける 2 種の記録先。
#[cfg(any(feature = "graphics", feature = "ext-interop"))]
struct Recorders {
    #[cfg(feature = "graphics")]
    render: fandhe_silicon_core::graphics::RenderEncoder,
    #[cfg(feature = "graphics")]
    command: CommandEncoder,
}

#[cfg(any(feature = "graphics", feature = "ext-interop"))]
impl Recorders {
    fn new() -> Self {
        Self {
            #[cfg(feature = "graphics")]
            render: fandhe_silicon_core::graphics::RenderEncoder::__backend_new(1, 1, 1),
            #[cfg(feature = "graphics")]
            command: encoder(),
        }
    }
}

/// 操作の名前・足りない用途・足りる用途・要る用途の名前・呼び出し。呼び出しの 2 つ目のバッファは、層の表に無い handle を渡す。
#[cfg(any(feature = "graphics", feature = "ext-interop"))]
type UsageCase = (
    &'static str,
    BufferUsage,
    BufferUsage,
    &'static str,
    UsageRun,
);

#[cfg(any(feature = "graphics", feature = "ext-interop"))]
#[allow(clippy::vec_init_then_push)]
fn usage_cases() -> Vec<UsageCase> {
    let mut cases: Vec<UsageCase> = Vec::new();
    #[cfg(feature = "graphics")]
    {
        use fandhe_silicon_core::graphics::IndexFormat;
        use fandhe_silicon_core::render_target::RenderTargetHandle;
        let vertex = BufferUsage::VERTEX;
        let index = BufferUsage::INDEX;
        let indirect = BufferUsage::INDIRECT;
        cases.push(("draw", index, vertex, "VERTEX", |l, r, b, _| {
            l.graphics().unwrap().draw(&mut r.render, &pipeline(), b, 3)
        }));
        cases.push(("draw_ex", index, vertex, "VERTEX", |l, r, b, _| {
            l.graphics()
                .unwrap()
                .draw_ex(&mut r.render, &pipeline(), b, 3, &[])
        }));
        cases.push((
            "set_vertex_buffer",
            index,
            vertex,
            "VERTEX",
            |l, r, b, _| {
                l.graphics()
                    .unwrap()
                    .set_vertex_buffer(&mut r.render, 0, b, 0, None)
            },
        ));
        cases.push(("set_index_buffer", vertex, index, "INDEX", |l, r, b, _| {
            l.graphics()
                .unwrap()
                .set_index_buffer(&mut r.render, b, IndexFormat::Uint32, 0, None)
        }));
        cases.push((
            "draw_mesh_tasks_indirect",
            vertex,
            indirect,
            "INDIRECT",
            |l, r, b, _| {
                l.graphics()
                    .unwrap()
                    .draw_mesh_tasks_indirect(&mut r.render, b, 0)
            },
        ));
        cases.push((
            "multi_draw_mesh_tasks_indirect",
            vertex,
            indirect,
            "INDIRECT",
            |l, r, b, _| {
                l.graphics()
                    .unwrap()
                    .multi_draw_mesh_tasks_indirect(&mut r.render, b, 0, 2)
            },
        ));
        cases.push((
            "copy_target_to_buffer",
            vertex,
            BufferUsage::UPLOAD,
            "UPLOAD",
            |l, r, b, _| {
                l.graphics().unwrap().copy_target_to_buffer(
                    &mut r.command,
                    &RenderTargetHandle::__backend_new(1, 1, 1),
                    b,
                    0,
                )
            },
        ));
    }
    #[cfg(feature = "ext-interop")]
    cases.push((
        "export_memory",
        BufferUsage::VERTEX,
        BufferUsage::EXPORTABLE,
        "EXPORTABLE",
        |l, _, b, _| l.external_interop().unwrap().export_memory(b).map(drop),
    ));
    // `EXPORTABLE` は dma-buf の export の申告を含まない。
    #[cfg(all(feature = "ext-interop", unix))]
    cases.push((
        "export_memory_dma_buf",
        BufferUsage::EXPORTABLE,
        BufferUsage::EXPORTABLE_DMA_BUF,
        "EXPORTABLE_DMA_BUF",
        |l, _, b, _| {
            l.external_interop()
                .unwrap()
                .export_memory_dma_buf(b)
                .map(drop)
        },
    ));
    // dma-buf の export の申告は `EXPORTABLE` を含まない。
    #[cfg(all(feature = "ext-interop", unix))]
    cases.push((
        "export_memory_shareable",
        BufferUsage::EXPORTABLE_DMA_BUF,
        BufferUsage::EXPORTABLE,
        "EXPORTABLE",
        |l, _, b, _| {
            l.external_interop()
                .unwrap()
                .export_memory_shareable(b)
                .map(drop)
        },
    ));
    cases
}

// ERR-78
#[cfg(any(feature = "graphics", feature = "ext-interop"))]
#[test]
fn render_and_interop_operations_reject_a_mismatched_usage_before_the_inner_call() {
    for (name, bad, _, usage_name, run) in usage_cases() {
        let (layer, ops) = layer();
        let buffer = alloc(&layer, bad);
        let message = failed_message(run(&layer, &mut Recorders::new(), &buffer, &unknown()));
        assert!(
            message.starts_with(&format!("{name}:")),
            "{name}: {message}"
        );
        assert!(message.contains(usage_name), "{name}: {message}");
        assert_eq!(count(&ops, name), 0, "{name} reached the inner device");
    }
}

// ERR-78
#[cfg(any(feature = "graphics", feature = "ext-interop"))]
#[test]
fn render_and_interop_operations_reach_the_inner_device_with_a_matching_usage() {
    for (name, _, good, _, run) in usage_cases() {
        let (layer, ops) = layer();
        let buffer = alloc(&layer, good);
        let result = run(&layer, &mut Recorders::new(), &buffer, &unknown());
        assert_eq!(result, Ok(()), "{name}");
        assert_eq!(count(&ops, name), 1, "{name}");
    }
}

// ERR-78
#[cfg(any(feature = "graphics", feature = "ext-interop"))]
#[test]
fn a_rejected_call_leaves_the_recorders_usable() {
    for (name, bad, good, _, run) in usage_cases() {
        let (layer, ops) = layer();
        let mut recorders = Recorders::new();
        let buffer = alloc(&layer, bad);
        assert!(run(&layer, &mut recorders, &buffer, &unknown()).is_err());
        let buffer = alloc(&layer, good);
        assert_eq!(run(&layer, &mut recorders, &buffer, &unknown()), Ok(()));
        assert_eq!(count(&ops, name), 1, "{name}");
    }
}

// ERR-78
#[cfg(feature = "graphics")]
#[test]
fn the_indirect_count_operation_checks_the_arguments_then_the_count_buffer() {
    use fandhe_silicon_core::graphics::RenderEncoder;
    let name = "multi_draw_mesh_tasks_indirect_count";
    let call = |l: &ValidationLayer, indirect: &BufferHandle, count_buffer: &BufferHandle| {
        l.graphics().unwrap().multi_draw_mesh_tasks_indirect_count(
            &mut RenderEncoder::__backend_new(1, 1, 1),
            indirect,
            0,
            count_buffer,
            0,
            2,
        )
    };

    let (layer, ops) = layer();
    let bad = alloc(&layer, BufferUsage::VERTEX);
    for result in [
        call(&layer, &bad, &unknown()),
        call(&layer, &unknown(), &bad),
    ] {
        let message = failed_message(result);
        assert!(message.starts_with(&format!("{name}:")) && message.contains("INDIRECT"));
    }
    assert_eq!(count(&ops, name), 0);

    let good = alloc(&layer, BufferUsage::INDIRECT);
    assert_eq!(call(&layer, &good, &unknown()), Ok(()));
    assert_eq!(call(&layer, &unknown(), &good), Ok(()));
    assert_eq!(count(&ops, name), 2);
}

// ERR-78
#[cfg(all(feature = "graphics", feature = "ext-interop"))]
#[test]
fn an_imported_buffer_is_checked_with_its_declared_usage() {
    use fandhe_silicon_core::graphics::RenderEncoder;
    use fandhe_silicon_core::interop::ExternalMemoryHandle;
    let import = |usage: BufferUsage| {
        let (layer, ops) = layer();
        let handle = layer
            .external_interop()
            .unwrap()
            .import_memory(
                ExternalMemoryHandle::__backend_new(64, false, None),
                8,
                usage,
            )
            .unwrap();
        let result = layer.graphics().unwrap().draw_mesh_tasks_indirect(
            &mut RenderEncoder::__backend_new(1, 1, 1),
            &handle,
            0,
        );
        (result, count(&ops, "draw_mesh_tasks_indirect"))
    };
    assert_eq!(import(BufferUsage::INDIRECT), (Ok(()), 1));
    let (result, reached) = import(BufferUsage::VERTEX);
    assert!(failed_message(result).contains("INDIRECT"));
    assert_eq!(reached, 0);
}

// ERR-78
#[cfg(feature = "ext-interop")]
#[test]
fn an_imported_buffer_needs_the_export_usage_to_be_exported() {
    use fandhe_silicon_core::interop::ExternalMemoryHandle;
    for (usage, accepted) in [
        (BufferUsage::EXPORTABLE, true),
        (BufferUsage::VERTEX, false),
    ] {
        let (layer, ops) = layer();
        let interop = layer.external_interop().unwrap();
        let handle = interop
            .import_memory(
                ExternalMemoryHandle::__backend_new(64, false, None),
                8,
                usage,
            )
            .unwrap();
        let result = interop.export_memory(&handle).map(drop);
        assert_eq!(result.is_ok(), accepted);
        assert_eq!(count(&ops, "export_memory"), usize::from(accepted));
        assert_eq!(count(&ops, "import_memory"), 1);
    }
}

/// 検査する操作の全部を、食い違う用途の handle で 1 回ずつ呼び、拒否の文字列の先頭の名前を集める。
fn rejected_operation_names() -> Vec<String> {
    let mismatch = BufferUsage::MAP_READ;
    let mut names = Vec::new();
    let mut push = |result: Result<(), ContractError>| {
        let message = failed_message(result);
        names.push(message.split(':').next().unwrap().to_string());
    };
    for (_, _, _, run) in single_buffer_cases() {
        let (layer, _) = layer();
        let buffer = alloc(&layer, mismatch);
        push(run(&layer, &buffer));
    }
    let (layer, _) = layer();
    let buffer = alloc(&layer, mismatch);
    push(
        layer
            .memory()
            .copy_buffer_to_buffer(&mut encoder(), &buffer, 0, &unknown(), 0, 4),
    );
    let bindings = [Binding::new(0, &buffer, 0)];
    for (_, result) in dispatch_all(&layer, &bindings) {
        push(result);
    }
    let got = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    layer.memory().download_async(
        &buffer,
        0,
        4,
        Box::new(move |r| sink.lock().unwrap().push(r)),
    );
    let result = got.lock().unwrap().remove(0).map(drop);
    push(result);
    push(map(&layer, &buffer, MapMode::Write));
    #[cfg(any(feature = "graphics", feature = "ext-interop"))]
    for (_, _, _, _, run) in usage_cases() {
        push(run(&layer, &mut Recorders::new(), &buffer, &unknown()));
    }
    #[cfg(feature = "graphics")]
    {
        use fandhe_silicon_core::graphics::RenderEncoder;
        push(
            layer
                .graphics()
                .unwrap()
                .multi_draw_mesh_tasks_indirect_count(
                    &mut RenderEncoder::__backend_new(1, 1, 1),
                    &buffer,
                    0,
                    &unknown(),
                    0,
                    2,
                ),
        );
    }
    names
}

// ERR-78
#[test]
fn every_checked_operation_is_listed_once() {
    let mut expected = vec![
        "upload",
        "write_buffer_with",
        "download_async",
        "map_async",
        "copy_buffer_to_buffer",
        "dispatch",
        "dispatch_ex",
        "dispatch_indirect_ex",
        "dispatch_threads_ex",
        "dispatch_checked",
        "check_bindings",
        "dispatch_prechecked",
        "dispatch_with_attributes",
        "dispatch_with_options",
        "dispatch_checked_with_options",
        "dispatch_prechecked_with_options",
        "resolve_query_set",
    ];
    #[cfg(feature = "native-blocking-wait")]
    expected.push("download_blocking");
    #[cfg(feature = "ext-interop")]
    expected.push("export_memory");
    #[cfg(all(feature = "ext-interop", unix))]
    expected.extend(["export_memory_dma_buf", "export_memory_shareable"]);
    #[cfg(feature = "graphics")]
    expected.extend([
        "draw",
        "draw_ex",
        "set_vertex_buffer",
        "set_index_buffer",
        "draw_mesh_tasks_indirect",
        "multi_draw_mesh_tasks_indirect",
        "multi_draw_mesh_tasks_indirect_count",
        "copy_target_to_buffer",
    ]);
    let mut actual = rejected_operation_names();
    actual.sort();
    expected.sort();
    assert_eq!(actual, expected);
    let all_features = cfg!(all(
        feature = "native-blocking-wait",
        feature = "ext-interop",
        feature = "graphics"
    ));
    if all_features {
        assert_eq!(actual.len(), 27 + 2 * usize::from(cfg!(unix)));
    }
    assert_eq!(
        actual.len(),
        17 + usize::from(cfg!(feature = "native-blocking-wait"))
            + usize::from(cfg!(feature = "ext-interop"))
            + 2 * usize::from(cfg!(all(feature = "ext-interop", unix)))
            + 8 * usize::from(cfg!(feature = "graphics"))
    );
}

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use fandhe_silicon_core::capability::{
    BackendKind, Capabilities, CapabilityLevel, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{DeviceDiagnostics, DeviceOwnership};
use fandhe_silicon_core::error_scope::{ErrorRouter, UncapturedErrorNotify};
use fandhe_silicon_core::execution::CommandQueue;
use fandhe_silicon_core::validation::ValidationReporter;

/// 途中でロストと世代を切り替えられる device。ロスト中は `Result` の操作が `DeviceLost` を返し、
/// それ以外は中の `Counted` へ渡す。
struct Switchable {
    inner: Counted,
    lost: Rc<Cell<bool>>,
    generation: Rc<Cell<u64>>,
    lost_generation: Rc<Cell<u64>>,
}

/// 試験の側に残す切り替えの口。
struct Switches {
    lost: Rc<Cell<bool>>,
    generation: Rc<Cell<u64>>,
    lost_generation: Rc<Cell<u64>>,
}

fn switchable() -> (ValidationLayer, Switches, Log) {
    let (inner, ops, _) = Counted::new(None);
    let lost = Rc::new(Cell::new(false));
    let generation = Rc::new(Cell::new(7));
    let lost_generation = Rc::new(Cell::new(7));
    let switches = Switches {
        lost: Rc::clone(&lost),
        generation: Rc::clone(&generation),
        lost_generation: Rc::clone(&lost_generation),
    };
    let device = Switchable {
        inner,
        lost,
        generation,
        lost_generation,
    };
    (ValidationLayer::new(Box::new(device)), switches, ops)
}

impl Switchable {
    fn loss(&self) -> Option<ContractError> {
        self.lost.get().then(|| ContractError::DeviceLost {
            generation: self.lost_generation.get(),
        })
    }
}

impl Capabilities for Switchable {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.inner.query(feature)
    }

    fn limits(&self) -> &LimitsTable {
        self.inner.limits()
    }
}

impl Device for Switchable {
    fn backend(&self) -> BackendKind {
        self.inner.backend()
    }

    fn ownership(&self) -> &DeviceOwnership {
        self.inner.ownership()
    }

    fn generation(&self) -> u64 {
        self.generation.get()
    }

    fn memory(&self) -> &dyn MemoryOps {
        self
    }

    fn queue(&self) -> &dyn CommandQueue {
        self.inner.queue()
    }

    fn diagnostics(&self) -> DeviceDiagnostics {
        self.inner.diagnostics()
    }

    fn errors(&self) -> &ErrorRouter {
        self.inner.errors()
    }

    fn internal_counters(&self) -> fandhe_silicon_core::allocator_report::InternalCounters {
        self.inner.internal_counters()
    }

    fn allocator_report(&self) -> fandhe_silicon_core::allocator_report::AllocatorReport {
        self.inner.allocator_report()
    }

    fn destroy(self: Box<Self>) {}
}

impl MemoryOps for Switchable {
    fn allocate(&self, byte_len: u64, usage: BufferUsage) -> Result<BufferHandle, ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.allocate(byte_len, usage),
        }
    }

    fn allocate_transient(
        &self,
        byte_len: u64,
        usage: BufferUsage,
    ) -> Result<BufferHandle, ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.allocate_transient(byte_len, usage),
        }
    }

    fn upload(&self, dst: &BufferHandle, offset: u64, bytes: &[u8]) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.upload(dst, offset, bytes),
        }
    }

    fn write_buffer_with<'a>(
        &'a self,
        dst: &'a BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<StagingWrite<'a>, ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => Ok(self
                .inner
                .write_buffer_with(dst, offset, size)?
                .__backend_rebind(self)),
        }
    }

    fn finish_buffer_write(
        &self,
        dst: &BufferHandle,
        offset: u64,
        region: __BackendStagingRegion,
    ) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.finish_buffer_write(dst, offset, region),
        }
    }

    #[cfg(feature = "native-blocking-wait")]
    fn download_blocking(
        &self,
        src: &BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<Vec<u8>, ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.download_blocking(src, offset, len),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_async(
        &self,
        src: &BufferHandle,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>) + Send>,
    ) {
        match self.loss() {
            Some(e) => callback(Err(e)),
            None => self.inner.download_async(src, offset, len, callback),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn download_async(
        &self,
        src: &BufferHandle,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<Vec<u8>, ContractError>)>,
    ) {
        match self.loss() {
            Some(e) => callback(Err(e)),
            None => self.inner.download_async(src, offset, len, callback),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>) + Send>,
    ) {
        match self.loss() {
            Some(e) => callback(Err(e)),
            None => self.inner.map_async(buffer, mode, offset, len, callback),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn map_async(
        &self,
        buffer: &BufferHandle,
        mode: MapMode,
        offset: u64,
        len: u64,
        callback: Box<dyn FnOnce(Result<(), ContractError>)>,
    ) {
        match self.loss() {
            Some(e) => callback(Err(e)),
            None => self.inner.map_async(buffer, mode, offset, len, callback),
        }
    }

    fn unmap(&self, buffer: &mut BufferHandle) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.unmap(buffer),
        }
    }

    fn mapped_range<'a>(
        &'a self,
        buffer: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.mapped_range(buffer, offset, len),
        }
    }

    fn mapped_range_mut<'a>(
        &'a self,
        buffer: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.mapped_range_mut(buffer, offset, len),
        }
    }

    fn free(&self, buffer: BufferHandle) {
        self.inner.free(buffer);
    }

    fn destroy(&self, buffer: BufferHandle) {
        self.inner.destroy(buffer);
    }

    fn copy_buffer_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        src: &BufferHandle,
        src_offset: u64,
        dst: &BufferHandle,
        dst_offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self
                .inner
                .copy_buffer_to_buffer(encoder, src, src_offset, dst, dst_offset, size),
        }
    }

    fn clear_buffer(
        &self,
        encoder: &mut CommandEncoder,
        buffer: &BufferHandle,
        offset: u64,
        size: u64,
    ) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.clear_buffer(encoder, buffer, offset, size),
        }
    }

    fn create_residency_set(
        &self,
    ) -> Result<fandhe_silicon_core::memory::ResidencySetHandle, ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.create_residency_set(),
        }
    }

    fn residency_set_add(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.residency_set_add(set, buffer),
        }
    }

    fn residency_set_remove(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
        buffer: &BufferHandle,
    ) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.residency_set_remove(set, buffer),
        }
    }

    fn residency_set_commit(
        &self,
        set: &fandhe_silicon_core::memory::ResidencySetHandle,
    ) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.residency_set_commit(set),
        }
    }

    fn release_residency_set(&self, set: fandhe_silicon_core::memory::ResidencySetHandle) {
        self.inner.release_residency_set(set)
    }

    fn set_residency_priority(
        &self,
        buffer: &BufferHandle,
        priority: fandhe_silicon_core::memory::ResidencyPriority,
    ) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.set_residency_priority(buffer, priority),
        }
    }

    fn set_residency_limit(&self, byte_len: Option<u64>) -> Result<(), ContractError> {
        match self.loss() {
            Some(e) => Err(e),
            None => self.inner.set_residency_limit(byte_len),
        }
    }

    memory_report_ops_stub!();

    placement_ops_stub!();
}

// ERR-78
#[test]
fn scope_receives_the_error_once() {
    let (mut inner, _, _) = Counted::new(None);
    let reporter = Arc::new(ValidationReporter::new());
    inner.errors = ErrorRouter::with_validation(Arc::clone(&reporter));
    let called = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&called);
    reporter.set_callback(Box::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let layer = ValidationLayer::new(Box::new(inner));
    let buffer = alloc(&layer, BufferUsage::VERTEX);

    let scope = layer.errors().push_error_scope(ErrorFilter::Validation);
    let returned = layer.memory().upload(&buffer, 0, &[0; 4]).unwrap_err();
    assert_eq!(scope.suppressed_count(), 0);
    assert_eq!(scope.pop(), Ok(Some(returned)));

    layer.memory().upload(&buffer, 0, &[0; 4]).unwrap_err();
    assert_eq!(layer.errors().take_uncaptured_errors(), (vec![], 0));
    assert_eq!(reporter.delivered_count(), 0);
    assert_eq!(reporter.undelivered_count(), 0);
    assert_eq!(called.load(Ordering::SeqCst), 0);
}

// ERR-78
#[test]
fn lost_device_with_a_new_generation_goes_to_the_inner_device() {
    let (layer, switches, ops) = switchable();
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    failed_message(layer.memory().upload(&buffer, 0, &[0; 4]));
    assert_eq!(count(&ops, "upload"), 0);

    switches.lost.set(true);
    switches.generation.set(8);
    switches.lost_generation.set(8);
    assert_eq!(
        layer.memory().upload(&buffer, 0, &[0; 4]),
        Err(ContractError::DeviceLost { generation: 8 })
    );
}

// ERR-78
#[test]
fn lost_device_with_the_same_generation_is_remembered() {
    let (layer, switches, _) = switchable();
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    failed_message(layer.memory().upload(&buffer, 0, &[0; 4]));

    // 今の世代と違う `DeviceLost` は覚えない。
    switches.lost.set(true);
    switches.lost_generation.set(3);
    assert_eq!(
        layer.memory().allocate(8, BufferUsage::VERTEX).err(),
        Some(ContractError::DeviceLost { generation: 3 })
    );
    failed_message(layer.memory().upload(&buffer, 0, &[0; 4]));

    // 今の世代と同じ `DeviceLost` を 1 回返した後は、検査を飛ばして中へ渡す。
    switches.lost_generation.set(7);
    assert_eq!(
        layer.memory().allocate(8, BufferUsage::VERTEX).err(),
        Some(ContractError::DeviceLost { generation: 7 })
    );
    assert_eq!(
        layer.memory().upload(&buffer, 0, &[0; 4]),
        Err(ContractError::DeviceLost { generation: 7 })
    );

    // ロストが解けても覚えた状態は戻らない。
    switches.lost.set(false);
    assert_eq!(layer.memory().upload(&buffer, 0, &[0; 4]), Ok(()));
}

// ERR-78
#[test]
fn destroy_does_not_fall_back_to_the_inner_free() {
    let (layer, ops) = layer();
    let buffer = alloc(&layer, BufferUsage::VERTEX);
    layer.memory().destroy(buffer);
    assert_eq!(count(&ops, "free"), 0);
    assert_eq!(count(&ops, "MemoryOps::destroy"), 1);
}
