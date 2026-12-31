//! 検証の層を試験用の device の上で層の有無で比べる公開テスト（TASK-1563 のポインタのみ）。
//!
//! 同じ呼び出しの列を、層なしの device と層で包んだ device へ流し、結果の値が同じこと、
//! 誤用が層つきのときだけ拒まれ、層の検査が常時の検査より先に当たることを確かめる。機材には触れない。

use std::sync::{Arc, Mutex};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{Binding, PipelineHandle, QUERY_SIZE};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_core::validation_layer::ValidationLayer;

/// 試験用の device。作るたびに識別子が変わるので、handle の番号は比べない。
fn stub() -> Box<dyn Device> {
    Box::new(StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }))
}

fn layered() -> Box<dyn Device> {
    Box::new(ValidationLayer::new(stub()))
}

/// 値を `Debug` の字にして段の記録へ積む。handle は成否だけを積む。
fn note<T>(log: &mut Vec<String>, label: &str, result: &Result<T, ContractError>) {
    let shown = result.as_ref().map(|_| ());
    log.push(format!("{label}: {shown:?}"));
}

/// `download_async` の結果を取り出す。
fn fetch(
    device: &dyn Device,
    buffer: &BufferHandle,
    offset: u64,
    len: u64,
) -> Result<Vec<u8>, ContractError> {
    let slot = Arc::new(Mutex::new(None));
    let sink = Arc::clone(&slot);
    device.memory().download_async(
        buffer,
        offset,
        len,
        Box::new(move |r| *sink.lock().unwrap() = Some(r)),
    );
    slot.lock().unwrap().take().expect("callback ran")
}

/// 正しい呼び出しの列を流し、段ごとの結果を字にして返す。
fn correct_run(device: &dyn Device) -> Vec<String> {
    let mut log = Vec::new();
    let memory = device.memory();
    let queue = device.queue();

    let data = memory.allocate(16, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD);
    note(&mut log, "allocate data", &data);
    let resolved = memory.allocate(
        2 * QUERY_SIZE,
        BufferUsage::QUERY_RESOLVE | BufferUsage::DOWNLOAD,
    );
    note(&mut log, "allocate resolved", &resolved);
    let (data, resolved) = (data.unwrap(), resolved.unwrap());

    note(&mut log, "upload", &memory.upload(&data, 4, &[1, 2, 3, 4]));
    let back = fetch(device, &data, 4, 4);
    assert_eq!(back, Ok(vec![1, 2, 3, 4]));
    note(&mut log, "download data", &back);
    log.push(format!("bytes: {back:?}"));

    let ops = device.query_sets().expect("query sets");
    let set = ops.create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 2));
    note(&mut log, "create_query_set", &set);
    let set = set.unwrap();

    let mut encoder = queue.create_encoder();
    note(
        &mut log,
        "write 0",
        &ops.write_timestamp(&mut encoder, &set, 0),
    );
    note(
        &mut log,
        "write 1",
        &ops.write_timestamp(&mut encoder, &set, 1),
    );
    note(
        &mut log,
        "resolve",
        &ops.resolve_query_set(&mut encoder, &set, 0, 2, &resolved, 0),
    );
    let token = queue.submit(encoder, &[]);
    note(&mut log, "submit", &token);
    let state = queue.poll(token.unwrap());
    assert_eq!(state, CompletionState::Complete);
    log.push(format!("poll: {state:?}"));

    let times = fetch(device, &resolved, 0, 2 * QUERY_SIZE);
    note(&mut log, "download resolved", &times);
    log.push(format!("resolved len: {:?}", times.map(|b| b.len())));

    ops.destroy(set);
    memory.free(resolved);
    let stale = BufferHandle::__backend_new(
        data.__backend_generation(),
        data.__backend_id(),
        data.__backend_device_id(),
        16,
        BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
    );
    memory.free(data);
    note(
        &mut log,
        "upload after free",
        &memory.upload(&stale, 0, &[1; 4]),
    );
    log
}

// ERR-78
#[test]
fn correct_calls_return_the_same_values() {
    let bare = correct_run(&*stub());
    let layer = correct_run(&*layered());
    assert!(bare.len() > 10);
    assert_eq!(bare, layer);
}

/// 用途が足りていて、試験用の device が `Unsupported` を返す操作を呼び、結果を並べる。
fn unsupported_run(device: &dyn Device) -> Vec<Result<(), ContractError>> {
    let memory = device.memory();
    let queue = device.queue();
    let source = memory.allocate(8, BufferUsage::DOWNLOAD).unwrap();
    let target = memory.allocate(8, BufferUsage::UPLOAD).unwrap();
    let storage = memory.allocate(8, BufferUsage::STORAGE).unwrap();
    let pipeline = PipelineHandle::__backend_new(1, 1);
    let bindings = [Binding::new(0, &storage, 0)];
    vec![
        memory.copy_buffer_to_buffer(&mut queue.create_encoder(), &source, 0, &target, 0, 4),
        memory.clear_buffer(&mut queue.create_encoder(), &target, 0, 4),
        device
            .query_sets()
            .expect("query sets")
            .create_query_set(&QuerySetDescriptor::new(QueryType::Occlusion, 2))
            .map(drop),
        queue.dispatch_ex(
            &mut queue.create_encoder(),
            &pipeline,
            &bindings,
            &[],
            [1, 1, 1],
            [1, 1, 1],
            &[],
        ),
    ]
}

// ERR-78
#[test]
fn unsupported_calls_return_the_same_errors() {
    let bare = unsupported_run(&*stub());
    let layer = unsupported_run(&*layered());
    assert_eq!(bare, layer);
    assert_eq!(bare.len(), 4);
    for result in &bare {
        assert!(
            matches!(result, Err(ContractError::Unsupported { .. })),
            "{result:?}"
        );
    }
}

/// `DOWNLOAD` だけを申告したバッファへ `upload` し、結果と取り出した中身を返す。
fn misuse_run(device: &dyn Device) -> (Result<(), ContractError>, Vec<u8>) {
    let buffer = device.memory().allocate(8, BufferUsage::DOWNLOAD).unwrap();
    let result = device.memory().upload(&buffer, 0, &[7, 7, 7, 7]);
    let content = fetch(device, &buffer, 0, 8).unwrap();
    (result, content)
}

// ERR-78
#[test]
fn misuse_is_caught_only_with_the_layer() {
    let (bare, bare_content) = misuse_run(&*stub());
    assert_eq!(bare, Ok(()));
    assert_eq!(bare_content, vec![7, 7, 7, 7, 0, 0, 0, 0]);

    let (layer, layer_content) = misuse_run(&*layered());
    match layer {
        Err(ContractError::ValidationFailed(m)) => {
            assert!(m.starts_with("upload:"), "{m}");
            assert!(m.contains("UPLOAD"), "{m}");
        }
        other => panic!("expected ValidationFailed, got {other:?}"),
    }
    assert_eq!(layer_content, vec![0; 8]);
}

/// 用途も範囲も食い違う `upload` の結果。
fn both_wrong(device: &dyn Device) -> Result<(), ContractError> {
    let buffer = device.memory().allocate(8, BufferUsage::DOWNLOAD).unwrap();
    device.memory().upload(&buffer, 8, &[1, 2, 3, 4])
}

// ERR-78
#[test]
fn layer_is_checked_before_the_always_on_checks() {
    assert!(matches!(
        both_wrong(&*stub()),
        Err(ContractError::InvalidArgument(_))
    ));
    assert!(matches!(
        both_wrong(&*layered()),
        Err(ContractError::ValidationFailed(_))
    ));
}
