//! `dispatch_ex` を含む投入の `gpu_timing` を確かめる device の要る試験（TASK-596 のポインタ）。
//!
//! 投入の門は単体試験のビルドでだけ開くので、試験は統合の試験ではなく lib に置く。
//! device の要る試験は `#[ignore]` を付け、専用の回でだけ流す。device に触らない試験は参照の関数だけを確かめる。
//! どの試験も、投入の印を `wait_blocking(token, None)` で待った後の `gpu_timing` を照らし、
//! 出力のバッファを CPU の参照とバイトで比べる。時刻の大きさは固定しない。

use crate::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, GpuTiming, PipelineHandle, PipelineInput, SubmitToken,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

/// 入力の各要素に 1 を足して出力へ書くカーネル。
const KERNEL: &str = "#include <metal_stdlib>\n\
using namespace metal;\n\
kernel void add_one(device const uint* src [[buffer(0)]],\n\
                    device uint* dst [[buffer(1)]],\n\
                    uint gid [[thread_position_in_grid]]) {\n\
    dst[gid] = src[gid] + 1;\n\
}\n";

/// 入力の要素数。groups × threads をこの数と同じにして、出力の外へ書かない。
const LEN: usize = 16;

/// 0 と `u32::MAX` を含む入力の列。
fn input() -> Vec<u32> {
    let mut v: Vec<u32> = (0..LEN as u32).map(|i| i * 3 + 7).collect();
    v[0] = 0;
    v[LEN - 1] = u32::MAX;
    v
}

/// カーネルと同じ計算（`u32` の加算のあふれは回り込む）をする CPU の参照。
fn add_one_reference(input: &[u32]) -> Vec<u32> {
    input.iter().map(|v| v.wrapping_add(1)).collect()
}

fn to_bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn open() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    }
}

fn pipeline(device: &dyn Device) -> PipelineHandle {
    device
        .compute()
        .expect("compute")
        .create_pipeline(
            PipelineInput::Msl {
                source: KERNEL,
                entry_point: "add_one",
            },
            &BindingLayout::new(vec![0, 1]),
        )
        .expect("create_pipeline")
}

/// 入力を載せて `dispatch_ex` を 1 回記録し、投入して印と 2 つのバッファを返す。
fn submit_add_one(
    device: &dyn Device,
    pipeline: &PipelineHandle,
    input: &[u32],
) -> (SubmitToken, BufferHandle, BufferHandle) {
    let memory = device.memory();
    let byte_len = u64::try_from(input.len() * 4).expect("byte_len");
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let src = memory.allocate(byte_len, usage).expect("allocate src");
    let dst = memory.allocate(byte_len, usage).expect("allocate dst");
    memory.upload(&src, 0, &to_bytes(input)).expect("upload");
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    let threads = u32::try_from(input.len()).expect("threads");
    queue
        .dispatch_ex(
            &mut encoder,
            pipeline,
            &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
            &[],
            [1, 1, 1],
            [threads, 1, 1],
            &[],
        )
        .expect("dispatch_ex");
    let token = queue.submit(encoder, &[]).expect("submit");
    (token, src, dst)
}

/// 出力のバッファの中身を取り出し、2 つのバッファを解放する。
fn take_output_and_free(
    device: &dyn Device,
    src: BufferHandle,
    dst: BufferHandle,
    len: usize,
) -> Vec<u8> {
    let memory = device.memory();
    let byte_len = u64::try_from(len * 4).expect("byte_len");
    let bytes = memory
        .download_blocking(&dst, 0, byte_len)
        .expect("download_blocking");
    memory.free(src);
    memory.free(dst);
    bytes
}

fn expect_available(timing: GpuTiming) -> (f64, f64) {
    match timing {
        GpuTiming::Available {
            start_seconds,
            end_seconds,
        } => {
            println!("gpu_timing start_seconds={start_seconds} end_seconds={end_seconds}");
            (start_seconds, end_seconds)
        }
        other => panic!("expected Available, got {other:?}"),
    }
}

/// TASK-596 のポインタ。CPU の参照は各要素に 1 を足し、`u32::MAX` は 0 へ回り込む。
#[test]
fn metal_gpu_timing_dispatch_reference_wraps_and_handles_empty() {
    assert_eq!(add_one_reference(&[]), Vec::<u32>::new());
    assert_eq!(
        add_one_reference(&[0, 1, u32::MAX - 1, u32::MAX]),
        vec![1, 2, u32::MAX, 0]
    );
    let v = input();
    let r = add_one_reference(&v);
    assert_eq!(r.len(), v.len());
    assert_eq!(r[0], 1);
    assert_eq!(r[LEN - 1], 0);
}

/// CMD-44 のポインタ。待った直後の `gpu_timing` は `Available` で、続けて取り出しても同じ値。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_gpu_timing_dispatch_is_available_after_wait_blocking() {
    let device = open();
    let p = pipeline(device.as_ref());
    let v = input();
    let (token, src, dst) = submit_add_one(device.as_ref(), &p, &v);
    let queue = device.queue();
    queue.wait_blocking(token, None).expect("wait_blocking");
    let (start, end) = expect_available(queue.gpu_timing(token));
    assert!(start > 0.0);
    assert!(end >= start);
    assert_eq!(queue.gpu_timing(token), queue.gpu_timing(token));
    let bytes = take_output_and_free(device.as_ref(), src, dst, v.len());
    assert_eq!(bytes, to_bytes(&add_one_reference(&v)));
}

/// CMD-45 のポインタ。投入の後に 50 ms 置いてから待っても、`gpu_timing` は `Available`。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_gpu_timing_dispatch_is_available_after_a_sleep_then_wait_blocking() {
    let device = open();
    let p = pipeline(device.as_ref());
    let v = input();
    let (token, src, dst) = submit_add_one(device.as_ref(), &p, &v);
    std::thread::sleep(std::time::Duration::from_millis(50));
    let queue = device.queue();
    queue.wait_blocking(token, None).expect("wait_blocking");
    let (start, end) = expect_available(queue.gpu_timing(token));
    assert!(end >= start);
    let bytes = take_output_and_free(device.as_ref(), src, dst, v.len());
    assert_eq!(bytes, to_bytes(&add_one_reference(&v)));
}

/// CMD-47 のポインタ。1025 回の投入の後、最初の印は `Reclaimed`、最後の印は `Available`。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn metal_gpu_timing_dispatch_drops_the_oldest_after_1025_waits() {
    let device = open();
    let p = pipeline(device.as_ref());
    let v = input();
    let expected = to_bytes(&add_one_reference(&v));
    let queue = device.queue();
    let mut tokens = Vec::with_capacity(1025);
    for _ in 0..1025 {
        let (token, src, dst) = submit_add_one(device.as_ref(), &p, &v);
        queue.wait_blocking(token, None).expect("wait_blocking");
        let bytes = take_output_and_free(device.as_ref(), src, dst, v.len());
        assert_eq!(bytes, expected);
        tokens.push(token);
    }
    let first = tokens[0];
    let last = tokens[tokens.len() - 1];
    assert_eq!(queue.gpu_timing(first), GpuTiming::Reclaimed);
    let (start, end) = expect_available(queue.gpu_timing(last));
    assert!(end >= start);
}
