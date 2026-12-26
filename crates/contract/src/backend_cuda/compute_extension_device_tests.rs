//! 共有メモリの上限の宣言と起動の属性の、device の要る試験（TASK-2066 のポインタ）。

use super::*;
use fandhe_silicon_core::compute_extension::{DYNAMIC_SHARED_MEMORY_OPT_IN, LaunchAttributeKind};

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

/// 指定した属性の種類は、宣言の順に見て、device の値の集合に無い最初の 1 件の鍵を載せた `CapabilityInsufficient` で、ほかの
/// 引数を見る前に断る。どれも集合にあれば `dispatch_ex` と同じ返しになる。何も指定しない組も同じ。
#[test]
#[ignore = "requires a CUDA device"]
fn unusable_attributes_are_refused_and_the_empty_set_matches_dispatch_ex() {
    use fandhe_silicon_core::launch_attributes::launch_attribute_feature;

    let d = device();
    let accepted = d.compute_extension_values().launch_attribute_kinds();
    // この device が作っていない印。
    let pipeline = PipelineHandle::__backend_new(u64::MAX, 0);
    let mut encoder = d.create_encoder();
    let plain = d.dispatch_ex(&mut encoder, &pipeline, &[], &[], [1; 3], [1; 3], &[]);
    assert!(plain.is_err());
    let none = LaunchAttributes::new();
    for attributes in [
        none,
        none.with_cluster_size([1, 1, 1]),
        none.with_cooperative(),
        none.with_cluster_size([0, 0, 0]).with_cooperative(),
    ] {
        let refused = attributes
            .kinds()
            .iter()
            .find(|kind| !accepted.contains(*kind));
        let expected = match refused {
            Some(kind) => {
                let feature = launch_attribute_feature(kind).expect("feature");
                Err(ContractError::CapabilityInsufficient {
                    feature,
                    required: CapabilityLevel::S1,
                    actual: d.query(feature),
                })
            }
            None => plain.clone(),
        };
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
        assert_eq!(got, expected, "{attributes:?}");
    }
}

/// 前半の 4 語に cluster の大きさ × 100 と cluster の中の番号の和、後半の 4 語に、同じ cluster の相手のグループの共有メモリから
/// 読んだ値を書く。
const CLUSTER_PEER: &str = r#"
extern "C" __global__ void cluster_peer(unsigned int* out) {
    __shared__ unsigned int slot;
    unsigned int rank, size, local, peer, seen;
    asm volatile("mov.u32 %0, %%cluster_ctarank;" : "=r"(rank));
    asm volatile("mov.u32 %0, %%cluster_nctarank;" : "=r"(size));
    *(volatile unsigned int*)&slot = 100u + blockIdx.x;
    asm volatile("{ .reg .u64 a; cvta.to.shared.u64 a, %1; cvt.u32.u64 %0, a; }" : "=r"(local) : "l"(&slot));
    asm volatile("barrier.cluster.arrive.aligned; barrier.cluster.wait.aligned;" ::: "memory");
    asm volatile("mapa.shared::cluster.u32 %0, %1, %2;" : "=r"(peer) : "r"(local), "r"(rank ^ 1u));
    asm volatile("ld.shared::cluster.u32 %0, [%1];" : "=r"(seen) : "r"(peer) : "memory");
    asm volatile("barrier.cluster.arrive.aligned; barrier.cluster.wait.aligned;" ::: "memory");
    out[blockIdx.x] = size * 100u + rank;
    out[4 + blockIdx.x] = seen;
}
"#;

/// cluster の大きさを付けた起動が反映され、相手の共有メモリが読める。値の誤りは記録の前に断られる。使えない device では鍵を載せて断る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_cluster_size_reaches_the_kernel_and_bad_values_are_rejected() {
    let d = device();
    let layout = BindingLayout::new(vec![0]);
    let input = PipelineInput::CudaC {
        source: CLUSTER_PEER,
        entry_point: "cluster_peer",
    };
    let usable = d.query_ex(WORKGROUP_CLUSTER) == runtime_decided(true);
    let kinds = d.compute_extension_values().launch_attribute_kinds();
    assert_eq!(kinds.contains(LaunchAttributeKind::ClusterSize), usable);
    if !usable {
        return;
    }
    let pipeline = d.create_pipeline(input, &layout).expect("pipeline");
    let values = d
        .compute_pipeline_extension_values(&pipeline, [1, 1, 1], &[])
        .expect("values");
    let max = values.max_cluster_size().expect("cluster limit");
    assert!((2..=8).contains(&max), "{max}");
    let out = d
        .allocate(32, BufferUsage::STORAGE | BufferUsage::DOWNLOAD)
        .expect("buffer");
    let mut encoder = d.create_encoder();
    let mut run = |size: [u32; 3]| {
        d.dispatch_with_attributes(
            &mut encoder,
            &pipeline,
            &[Binding::new(0, &out, 0)],
            &[],
            [4, 1, 1],
            [1, 1, 1],
            &[],
            &LaunchAttributes::new().with_cluster_size(size),
        )
    };
    for bad in [[0, 1, 1], [3, 1, 1], [1, 2, 1]] {
        assert!(
            matches!(run(bad), Err(ContractError::InvalidArgument(_))),
            "{bad:?}"
        );
    }
    run([2, 1, 1]).expect("record");
    d.submit(encoder, &[]).expect("submit");
    let expected: Vec<u8> = [200_u32, 201, 200, 201, 101, 100, 103, 102]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    assert_eq!(
        d.download_blocking(&out, 0, 32).expect("download"),
        expected
    );
}
