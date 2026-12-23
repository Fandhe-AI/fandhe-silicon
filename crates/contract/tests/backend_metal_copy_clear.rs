//! Metal の公開の device から、バッファのコピーとクリアだけの投入が製品のビルドで通り、ほかの記録が 1 件でも混ざる投入が
//! `Unsupported` になる確認（TASK-610・TASK-2968 のポインタ）。
//!
//! どの試験も Metal の device に触るので `#[ignore]` を付け、専用の device の回でだけ流す。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CommandEncoder, PipelineHandle, PipelineInput, SubmitToken,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};

const FILL_KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void fill(device uint *dst [[buffer(0)]], uint gid [[thread_position_in_grid]]) {\n\
        dst[gid] = 0x55555555u;\n\
    }\n";

fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// `bytes` を書いたバッファ。
fn buffer_with(device: &dyn Device, bytes: &[u8]) -> BufferHandle {
    let memory = device.memory();
    let handle = memory
        .allocate(bytes.len() as u64, usage())
        .expect("allocate");
    memory.upload(&handle, 0, bytes).expect("upload");
    handle
}

fn read(device: &dyn Device, handle: &BufferHandle, len: u64) -> Vec<u8> {
    device
        .memory()
        .download_blocking(handle, 0, len)
        .expect("download")
}

fn fill_pipeline(device: &dyn Device) -> PipelineHandle {
    device
        .compute()
        .expect("compute")
        .create_pipeline(
            PipelineInput::Msl {
                source: FILL_KERNEL,
                entry_point: "fill",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("create_pipeline")
}

fn assert_refused(r: &Result<SubmitToken, ContractError>, what: &str) {
    assert!(
        matches!(
            r,
            Err(ContractError::Unsupported {
                op: "submit",
                backend: BackendKind::Metal
            })
        ),
        "{what}: {r:?}"
    );
}

/// 公開の `Device` の記録先に記録したコピーとクリアが、投入の後に記録の順で効く。別の device のバッファは `DeviceMismatch` で、
/// 記録に入らない。元のバッファの内容は変わらない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn copies_and_clears_through_the_public_device_are_submitted_and_take_effect() {
    let device = new_device();
    let other = new_device();
    let memory = device.memory();
    let ramp: Vec<u8> = (1..=16).collect();
    let src = buffer_with(device.as_ref(), &ramp);
    let dst = buffer_with(device.as_ref(), &[0xEE; 16]);
    let foreign = buffer_with(other.as_ref(), &[0; 16]);

    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    memory
        .copy_buffer_to_buffer(&mut encoder, &src, 4, &dst, 0, 12)
        .expect("copy");
    memory
        .clear_buffer(&mut encoder, &dst, 4, 4)
        .expect("clear");

    let r = memory.copy_buffer_to_buffer(&mut encoder, &foreign, 0, &dst, 0, 4);
    assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");
    let r = memory.copy_buffer_to_buffer(&mut encoder, &src, 0, &foreign, 0, 4);
    assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");
    let r = memory.clear_buffer(&mut encoder, &foreign, 0, 4);
    assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{r:?}");

    let token = queue.submit(encoder, &[]).expect("submit");
    assert_eq!(token.sequence, 1);
    queue.wait_blocking(token, None).expect("wait_blocking");
    assert_eq!(
        read(device.as_ref(), &dst, 16),
        [
            5, 6, 7, 8, 0, 0, 0, 0, 13, 14, 15, 16, 0xEE, 0xEE, 0xEE, 0xEE
        ]
    );
    assert_eq!(read(device.as_ref(), &src, 16), ramp);
}

/// 複数の記録先のコピーとクリアが渡した順に効き、投入の直後に元のバッファを `free` しても結果が変わらない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn submitted_copies_keep_their_source_after_free_and_run_in_the_given_order() {
    const LEN: usize = 1 << 20;
    let device = new_device();
    let memory = device.memory();
    let ramp: Vec<u8> = (0..LEN).map(|i| (i % 251) as u8).collect();
    let src = buffer_with(device.as_ref(), &ramp);
    let dst = buffer_with(device.as_ref(), &vec![0xEE; LEN]);

    let queue = device.queue();
    let mut encoders: Vec<CommandEncoder> = (0..2).map(|_| queue.create_encoder()).collect();
    memory
        .clear_buffer(&mut encoders[0], &dst, 0, LEN as u64)
        .expect("clear");
    memory
        .copy_buffer_to_buffer(&mut encoders[1], &src, 0, &dst, 0, LEN as u64 / 2)
        .expect("copy");
    let token = queue.submit_many(encoders, &[], &[]).expect("submit_many");
    memory.free(src);
    queue.wait_blocking(token, None).expect("wait_blocking");

    let mut expected = vec![0; LEN];
    expected[..LEN / 2].copy_from_slice(&ramp[..LEN / 2]);
    assert!(read(device.as_ref(), &dst, LEN as u64) == expected);
}

/// dispatch が 1 件でも混ざる投入は、位置と記録先によらず全体が `Unsupported` で、コピーとクリアも効かない。
/// 通し番号は使われず、続くコピーだけの投入は通る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_dispatch_mixed_with_copies_and_clears_refuses_the_whole_submission() {
    let device = new_device();
    let memory = device.memory();
    let queue = device.queue();
    let pipeline = fill_pipeline(device.as_ref());
    let src = buffer_with(device.as_ref(), &[7; 16]);
    let dst = buffer_with(device.as_ref(), &[9; 16]);
    let copy = |encoder: &mut CommandEncoder| {
        memory
            .copy_buffer_to_buffer(encoder, &src, 0, &dst, 0, 8)
            .expect("copy");
    };
    let clear = |encoder: &mut CommandEncoder| {
        memory.clear_buffer(encoder, &dst, 8, 8).expect("clear");
    };
    let dispatch = |encoder: &mut CommandEncoder| {
        queue
            .dispatch(encoder, &pipeline, &[Binding::new(0, &dst, 0)], [4, 1, 1])
            .expect("dispatch");
    };

    for position in 0..3 {
        let mut encoder = queue.create_encoder();
        for step in 0..3 {
            if step == position {
                dispatch(&mut encoder);
            } else if step == 0 {
                copy(&mut encoder);
            } else {
                clear(&mut encoder);
            }
        }
        assert_refused(
            &queue.submit(encoder, &[]),
            &format!("dispatch at {position}"),
        );
        assert_eq!(read(device.as_ref(), &dst, 16), [9; 16], "{position}");
    }
    for with_dispatch in 0..2 {
        let mut encoders: Vec<CommandEncoder> = (0..2).map(|_| queue.create_encoder()).collect();
        for (index, encoder) in encoders.iter_mut().enumerate() {
            if index == with_dispatch {
                dispatch(encoder);
            } else {
                copy(encoder);
            }
        }
        assert_refused(
            &queue.submit_many(encoders, &[], &[]),
            &format!("dispatch in encoder {with_dispatch}"),
        );
        assert_eq!(read(device.as_ref(), &dst, 16), [9; 16], "{with_dispatch}");
    }

    let mut encoder = queue.create_encoder();
    copy(&mut encoder);
    let token = queue.submit(encoder, &[]).expect("copies only");
    assert_eq!(token.sequence, 1);
    queue.wait_blocking(token, None).expect("wait_blocking");
    assert_eq!(read(device.as_ref(), &dst, 16), [[7; 8], [9; 8]].concat());
}

/// タイムスタンプの書き込みか解決が混ざる投入は、全体が `Unsupported` で、コピーも解決も効かない。
/// 問合せの組を作れない device（作成が `Unsupported`）では、その旨を印字して終わる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_timestamp_or_a_resolve_mixed_with_a_copy_refuses_the_whole_submission() {
    let device = new_device();
    let memory = device.memory();
    let queue = device.queue();
    let ops = device.query_sets().expect("query_sets");
    let set = match ops.create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 2)) {
        Ok(set) => set,
        Err(ContractError::Unsupported {
            op: "create_query_set",
            ..
        }) => {
            println!("query-sets=unsupported");
            return;
        }
        Err(e) => panic!("create_query_set failed: {e:?}"),
    };
    let src = buffer_with(device.as_ref(), &[7; 16]);
    let dst = buffer_with(device.as_ref(), &[9; 16]);
    let resolved = memory
        .allocate(
            256,
            BufferUsage::QUERY_RESOLVE | BufferUsage::DOWNLOAD | BufferUsage::UPLOAD,
        )
        .expect("allocate");
    memory.upload(&resolved, 0, &[0xAB; 256]).expect("upload");

    for resolve in [false, true] {
        let mut encoder = queue.create_encoder();
        memory
            .copy_buffer_to_buffer(&mut encoder, &src, 0, &dst, 0, 16)
            .expect("copy");
        if resolve {
            ops.resolve_query_set(&mut encoder, &set, 0, 2, &resolved, 0)
                .expect("resolve");
        } else {
            ops.write_timestamp(&mut encoder, &set, 0).expect("write");
        }
        assert_refused(&queue.submit(encoder, &[]), &format!("resolve={resolve}"));
        assert_eq!(read(device.as_ref(), &dst, 16), [9; 16], "{resolve}");
        assert_eq!(
            read(device.as_ref(), &resolved, 256),
            [0xAB; 256],
            "{resolve}"
        );
    }
    println!("query-sets=refused");
}
