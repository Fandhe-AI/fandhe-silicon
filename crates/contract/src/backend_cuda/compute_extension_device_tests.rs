//! 共有メモリの上限の宣言・dispatch の照らし・起動の属性の断りの、device の要る試験（TASK-2066 のポインタ）。

use super::*;
use fandhe_silicon_core::compute_extension::DYNAMIC_SHARED_MEMORY_OPT_IN;
use fandhe_silicon_core::launch_attributes::LaunchAttributes;

/// 渡された動的な共有メモリの末尾の 1 語に書き、読み戻して出力に置く。
const LAST_WORD: &str = "extern \"C\" __global__ void last_word(unsigned int* out, unsigned int words) { extern __shared__ unsigned int scratch[]; if (threadIdx.x == 0) { scratch[words - 1] = 41u + blockIdx.x; out[blockIdx.x] = scratch[words - 1] + 1u; } }";

fn device() -> CudaDevice {
    open_device(DeviceRequest {
        backend: BACKEND,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("CUDA device")
}

fn input() -> PipelineInput<'static> {
    PipelineInput::CudaC {
        source: LAST_WORD,
        entry_point: "last_word",
    }
}

fn record(
    d: &CudaDevice,
    encoder: &mut CommandEncoder,
    pipeline: &PipelineHandle,
    out: &BufferHandle,
    bytes: u32,
) -> Result<(), ContractError> {
    let words = (bytes / 4).to_le_bytes();
    d.dispatch_ex(
        encoder,
        pipeline,
        &[Binding::new(0, out, 0)],
        &[ConstantBinding::new(1, &words)],
        [2, 1, 1],
        [4, 1, 1],
        &[ThreadgroupMemory::new(0, bytes)],
    )
}

/// 上限いっぱいを宣言したパイプラインは走り、宣言を 4 バイト超える dispatch は記録の前に断られる。
/// 宣言しないパイプラインは既定の上限まで走り、4 バイト超えると断られる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_declared_pipeline_uses_the_opt_in_memory_and_others_stop_at_the_default() {
    let d = device();
    let limits = d.extensions.shared_memory.expect("shared memory limits");
    let query = d.query_ex(DYNAMIC_SHARED_MEMORY_OPT_IN);
    assert_eq!(query, runtime_decided(true));
    assert_eq!(
        d.compute_extension_values()
            .max_opt_in_dynamic_shared_memory_bytes(),
        Some(limits.opt_in_bytes)
    );
    let layout = BindingLayout::new(vec![0, 1]);
    let plain = d.create_pipeline(input(), &layout).expect("pipeline");
    let declared = d
        .create_pipeline_with_group_memory(input(), &layout, &[], limits.opt_in_bytes)
        .expect("declared pipeline");
    for (pipeline, max) in [
        (&plain, limits.default_bytes),
        (&declared, limits.opt_in_bytes),
    ] {
        let max = u32::try_from(max).expect("limit");
        let usage = BufferUsage::STORAGE | BufferUsage::DOWNLOAD;
        let out = d.allocate(8, usage).expect("buffer");
        let mut encoder = d.create_encoder();
        assert!(matches!(
            record(&d, &mut encoder, pipeline, &out, max + 4),
            Err(ContractError::InvalidArgument(_))
        ));
        record(&d, &mut encoder, pipeline, &out, max).expect("record");
        d.submit(encoder, &[]).expect("submit");
        let expected: Vec<u8> = [42_u32, 43].iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(d.download_blocking(&out, 0, 8).expect("download"), expected);
    }
}

/// device の上限を超える宣言は、NVRTC を呼ぶ前に断られる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_declaration_above_the_device_limit_is_rejected_before_compiling() {
    let d = device();
    let limits = d.extensions.shared_memory.expect("shared memory limits");
    let before = d.nvrtc_calls.load(Ordering::SeqCst);
    let made = d.create_pipeline_with_group_memory(
        input(),
        &BindingLayout::new(vec![0, 1]),
        &[],
        limits.opt_in_bytes + 1,
    );
    assert!(matches!(made, Err(ContractError::InvalidArgument(_))));
    assert_eq!(d.nvrtc_calls.load(Ordering::SeqCst), before);
}

/// 属性を指定した記録は、ほかの引数を見る前に `Unsupported`。何も指定しない組は `dispatch_ex` と同じ返し。
#[test]
#[ignore = "requires a CUDA device"]
fn attributes_are_refused_and_the_empty_set_matches_dispatch_ex() {
    let d = device();
    // この device が作っていない印。
    let pipeline = PipelineHandle::__backend_new(u64::MAX, 0);
    let mut encoder = d.create_encoder();
    let none = LaunchAttributes::new();
    for attributes in [
        none.with_cluster_size([1, 1, 1]),
        none.with_cooperative(),
        none.with_cluster_size([0, 0, 0]).with_cooperative(),
    ] {
        let got = d.dispatch_with_attributes(
            &mut encoder,
            &pipeline,
            &[],
            &[],
            [1; 3],
            [1; 3],
            &[],
            &attributes,
        );
        assert_eq!(
            got,
            Err(ContractError::Unsupported {
                op: "dispatch_with_attributes",
                backend: BACKEND,
            }),
            "{attributes:?}"
        );
    }
    let plain = d.dispatch_ex(&mut encoder, &pipeline, &[], &[], [1; 3], [1; 3], &[]);
    let empty = d.dispatch_with_attributes(
        &mut encoder,
        &pipeline,
        &[],
        &[],
        [1; 3],
        [1; 3],
        &[],
        &none,
    );
    assert!(plain.is_err());
    assert_eq!(empty, plain);
}
