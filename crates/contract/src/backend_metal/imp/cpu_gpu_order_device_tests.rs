//! CPU の演算と GPU の処理が同じバッファを順に使う動きを Metal の device で照らす試験（TASK-1814 のポインタ）。
//! どの試験も ignore 属性付き。

use super::buffer_map_device_tests::{
    LEN, complete, finish, hold, invalid, map, map_now, new_device,
};
use super::*;
use crate::cpu_ops::{CpuOps, DefaultCpuOps, UnaryElementwiseOp};
use fandhe_silicon_core::execution::Binding;
use fandhe_silicon_core::memory::MemoryPlacement;

/// 束縛の先の各要素をその場で 2 倍にする。
const DOUBLE: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void double_in_place(device float* x [[buffer(0)]],\n\
                                uint gid [[thread_position_in_grid]]) {\n\
        x[gid] = x[gid] * 2.0f;\n\
    }\n";

/// バッファに入る f32 の数。
const COUNT: u32 = (LEN / 4) as u32;

fn double_pipeline(device: &MetalDevice) -> PipelineHandle {
    device
        .create_pipeline(
            PipelineInput::Msl {
                source: DOUBLE,
                entry_point: "double_in_place",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("create_pipeline")
}

/// 両方の向きで対応付けられる、統合の置き場のバッファを 1 本作る。
fn unified_buffer(device: &MetalDevice) -> BufferHandle {
    let usage = BufferUsage::STORAGE
        | BufferUsage::UPLOAD
        | BufferUsage::DOWNLOAD
        | BufferUsage::MAP_READ
        | BufferUsage::MAP_WRITE;
    device
        .allocate_placed(&AllocationDescriptor::new(
            LEN,
            usage,
            MemoryPlacement::Unified,
        ))
        .expect("allocate_placed")
}

fn record(
    device: &MetalDevice,
    encoder: &mut CommandEncoder,
    pipeline: &PipelineHandle,
    buffer: &BufferHandle,
) -> Result<(), ContractError> {
    let bindings = [Binding::new(0, buffer, 0)];
    device.dispatch(encoder, pipeline, &bindings, [COUNT, 1, 1])
}

fn ramp_floats() -> Vec<f32> {
    (0..u16::try_from(COUNT).expect("small"))
        .map(f32::from)
        .collect()
}

fn bytes_of(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    let (words, _) = bytes.as_chunks::<4>();
    words.iter().map(|word| f32::from_le_bytes(*word)).collect()
}

/// 書きで対応付けて全体を書く。解除はしない。
fn map_and_write(device: &MetalDevice, buffer: &mut BufferHandle, values: &[f32]) {
    map_now(device, buffer, MapMode::Write);
    device
        .mapped_range_mut(buffer, 0, LEN)
        .expect("view")
        .copy_from_slice(&bytes_of(values))
        .expect("copy");
}

/// 読みで対応付けたバッファの全体を写す。解除はしない。
fn mapped_bytes(device: &MetalDevice, buffer: &BufferHandle) -> Vec<u8> {
    device.mapped_range(buffer, 0, LEN).expect("view").to_vec()
}

fn add_half(values: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0; values.len()];
    DefaultCpuOps
        .elementwise_scalar(UnaryElementwiseOp::AddScalar(0.5), values, &mut out)
        .expect("elementwise");
    out
}

/// 対応付け・CPU の演算・解除・投入の順で、CPU と GPU が同じ 1 本のバッファの結果を受け渡す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn cpu_and_gpu_work_take_turns_on_one_unified_buffer() {
    let device = new_device();
    assert_eq!(device.unified_memory(), Some(true));
    let pipeline = double_pipeline(&device);
    let mut buffer = unified_buffer(&device);
    let mut expected = ramp_floats();
    map_and_write(&device, &mut buffer, &expected);
    assert_eq!(device.unmap(&mut buffer), Ok(()));
    for _ in 0..3 {
        let held = hold(&device);
        let mut encoder = device.create_encoder();
        record(&device, &mut encoder, &pipeline, &buffer).expect("record");
        let token = device.submit(encoder, &[]).expect("submit");
        let mapped = map(&device, &buffer, MapMode::Read, 0, LEN);
        assert!(mapped.try_recv().is_err());
        assert!(invalid(&device.mapped_range(&buffer, 0, LEN).map(drop)));
        finish(&device, token);
        drop(held);
        assert_eq!(mapped.try_recv(), Ok(Ok(())));
        for value in &mut expected {
            *value *= 2.0;
        }
        let seen = floats(&mapped_bytes(&device, &buffer));
        assert_eq!(bytes_of(&seen), bytes_of(&expected));
        assert_eq!(device.unmap(&mut buffer), Ok(()));
        let next = add_half(&seen);
        expected = add_half(&expected);
        map_and_write(&device, &mut buffer, &next);
        assert_eq!(device.unmap(&mut buffer), Ok(()));
    }
    let mut encoder = device.create_encoder();
    record(&device, &mut encoder, &pipeline, &buffer).expect("record");
    let token = device.submit(encoder, &[]).expect("submit");
    complete(&device, token);
    for value in &mut expected {
        *value *= 2.0;
    }
    map_now(&device, &buffer, MapMode::Read);
    assert_eq!(mapped_bytes(&device, &buffer), bytes_of(&expected));
    assert_eq!(device.unmap(&mut buffer), Ok(()));
}

/// 解除の前の投入と記録は拒まれて何も動かさず、解除の後に記録し直した仕事だけが 1 回動く。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn work_that_skips_the_unmap_changes_nothing_until_the_mapping_ends() {
    let device = new_device();
    let pipeline = double_pipeline(&device);
    let mut buffer = unified_buffer(&device);
    let values = ramp_floats();
    let mut recorded = device.create_encoder();
    record(&device, &mut recorded, &pipeline, &buffer).expect("record before the mapping");
    map_and_write(&device, &mut buffer, &values);
    assert!(invalid(&device.submit(recorded, &[]).map(drop)));
    let mut during = device.create_encoder();
    assert!(invalid(&record(&device, &mut during, &pipeline, &buffer)));
    assert_eq!(device.unmap(&mut buffer), Ok(()));
    let mut encoder = device.create_encoder();
    record(&device, &mut encoder, &pipeline, &buffer).expect("record");
    let token = device.submit(encoder, &[]).expect("submit");
    complete(&device, token);
    let doubled: Vec<f32> = values.iter().map(|v| v * 2.0).collect();
    map_now(&device, &buffer, MapMode::Read);
    assert_eq!(mapped_bytes(&device, &buffer), bytes_of(&doubled));
    assert_eq!(device.unmap(&mut buffer), Ok(()));
}
