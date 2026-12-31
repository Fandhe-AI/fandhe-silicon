//! 共有メモリの上限の宣言・起動の属性・非同期の命令・スレッドの総数の dispatch の、device の要る試験
//! （TASK-2066・TASK-2067・TASK-2070 のポインタ）。

use super::entry_precheck_device_tests::own_header;
use super::wgsl_dispatch_device_tests::{read_words, within, words};
use super::wgsl_input_tests::{CLOCK_CUDA_C, LimitCaps, value_ptx};
use super::*;
use fandhe_silicon_core::compute_extension::{
    ASYNC_MEMORY_BARRIER, ASYNC_MEMORY_CLUSTER_STORE, ASYNC_MEMORY_COPY,
    DYNAMIC_SHARED_MEMORY_OPT_IN, LaunchAttributeKind, SHADER_CLOCK_DEVICE, SHADER_CLOCK_SUBGROUP,
    SUBGROUP_SIZE_CONTROL,
};
use std::time::{Duration, Instant};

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

/// 上限いっぱいを宣言したパイプラインは走り、宣言を 1 バイトか 4 バイト超える dispatch は記録の前に断られる。
/// 宣言しないパイプラインは既定の上限まで走り、同じだけ超えると断られる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_declared_pipeline_uses_the_opt_in_memory_and_others_stop_at_the_default() {
    let d = device();
    let limits = d.extensions.shared_memory;
    let opt_in_bytes = limits.opt_in_bytes.expect("opt-in limit");
    let query = d.query_ex(DYNAMIC_SHARED_MEMORY_OPT_IN);
    assert_eq!(query, runtime_decided(true));
    assert_eq!(
        d.compute_extension_values()
            .max_opt_in_dynamic_shared_memory_bytes(),
        limits.opt_in_bytes
    );
    let layout = BindingLayout::new(vec![0, 1]);
    let plain = d.create_pipeline(input(), &layout).expect("pipeline");
    let declared = d
        .create_pipeline_with_group_memory(input(), &layout, &[], opt_in_bytes)
        .expect("declared pipeline");
    for (pipeline, max) in [(&plain, limits.default_bytes), (&declared, opt_in_bytes)] {
        let max = u32::try_from(max).expect("limit");
        let usage = BufferUsage::STORAGE | BufferUsage::DOWNLOAD;
        let out = d.allocate(8, usage).expect("buffer");
        let mut encoder = d.create_encoder();
        for over in [max + 1, max + 4] {
            assert!(matches!(
                record(&d, &mut encoder, pipeline, &out, over),
                Err(ContractError::InvalidArgument(_))
            ));
        }
        record(&d, &mut encoder, pipeline, &out, max).expect("record");
        d.submit(encoder, &[]).expect("submit");
        let expected: Vec<u8> = [42_u32, 43].iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(d.download_blocking(&out, 0, 8).expect("download"), expected);
    }
}

// TASK-2064
/// 静的な量を読めなかったパイプラインは、動的な共有メモリを求める dispatch を断り、求めない dispatch は記録する。
#[test]
#[ignore = "requires a CUDA device"]
fn an_unread_limit_rejects_dynamic_memory_before_recording() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;

    let d = device();
    // この名前の最初の読みは、関数が静的に使う量。
    d.injection
        .arm("cuFuncGetAttribute", CUDA_ERROR_INVALID_VALUE);
    let pipeline = d
        .create_pipeline(input(), &BindingLayout::new(vec![0, 1]))
        .expect("pipeline");
    let out = d.allocate(8, BufferUsage::STORAGE).expect("buffer");
    let mut encoder = d.create_encoder();
    let id = encoder.__backend_id();
    let got = record(&d, &mut encoder, &pipeline, &out, 4);
    let Err(ContractError::InvalidArgument(message)) = got else {
        panic!("{got:?}");
    };
    assert!(message.contains("could not be read"), "{message}");
    assert_eq!(d.open.lock()[&id].len(), 0);
    assert_eq!(record(&d, &mut encoder, &pipeline, &out, 0), Ok(()));
    assert_eq!(d.open.lock()[&id].len(), 1);
}

/// `bytes` バイトの静的な共有メモリの先頭と末尾の語に書き、和を出力に置く CUDA C。`bytes` は 4 の倍数。
fn static_memory_source(bytes: u64) -> String {
    let words = bytes / 4;
    format!(
        "extern \"C\" __global__ void ends(unsigned int* out) {{ \
        __shared__ unsigned int s[{words}]; volatile unsigned int* v = s; \
        if (threadIdx.x == 0) {{ v[0] = 40u; v[{words} - 1] = 2u; out[0] = v[0] + v[{words} - 1]; }} }}"
    )
}

/// driver がモジュールの読み込みか関数の取得で、カーネルを原因として断った失敗か。
fn driver_rejected_the_kernel(error: &ContractError) -> bool {
    let ContractError::ArtifactRejected { kind, reason } = error else {
        return false;
    };
    [
        ("module", "cuModuleLoadData: "),
        ("function", "cuModuleGetFunction: "),
    ]
    .iter()
    .any(|(k, call)| kind == k && reason.starts_with(call))
}

/// 自前の照らし・能力の不足・ロスト・ほかの失敗は、driver がカーネルを断った失敗に数えない。device に触らない。
#[test]
fn only_a_kernel_rejection_by_the_driver_counts_as_one() {
    let artifact = |kind, call| artifact_failure(kind, call, true, "x");
    assert!(driver_rejected_the_kernel(&artifact(
        "module",
        "cuModuleLoadData"
    )));
    assert!(driver_rejected_the_kernel(&artifact(
        "function",
        "cuModuleGetFunction"
    )));
    for error in [
        ContractError::InvalidArgument("cuModuleLoadData: x".into()),
        ContractError::DeviceLost { generation: 1 },
        ContractError::CapabilityInsufficient {
            feature: DYNAMIC_SHARED_MEMORY_OPT_IN,
            required: CapabilityLevel::S1,
            actual: CapabilityLevel::S0,
        },
        artifact_failure("module", "cuModuleLoadData", false, "x"),
        artifact("cuda-c", "nvrtcCompileProgram"),
        // 入口が無いことを、driver を呼ぶ前に確かめた断り。
        ContractError::ArtifactRejected {
            kind: "function",
            reason: "x".into(),
        },
    ] {
        assert!(!driver_rejected_the_kernel(&error), "{error:?}");
    }
}

// TASK-2064
/// 静的な量が既定の上限ちょうどのカーネルは走り、4 バイト超えるカーネルは、宣言が無くても 0 バイトの宣言でも記録の前に断られる。
/// 超えるカーネルの作成を driver が断る device では、記録まで進まないことを出力の 1 行に出す。ほかの失敗は受けない。
#[test]
#[ignore = "requires a CUDA device"]
fn static_memory_over_the_default_limit_is_rejected_before_recording() {
    let d = device();
    let default_bytes = d.extensions.shared_memory.default_bytes;
    let layout = BindingLayout::new(vec![0]);
    let usage = BufferUsage::STORAGE | BufferUsage::DOWNLOAD;
    let out = d.allocate(4, usage).expect("buffer");
    let create = |bytes, declared| {
        let source = static_memory_source(bytes);
        let input = PipelineInput::CudaC {
            source: &source,
            entry_point: "ends",
        };
        match declared {
            None => d.create_pipeline(input, &layout),
            Some(max) => d.create_pipeline_with_group_memory(input, &layout, &[], max),
        }
    };
    let mut encoder = d.create_encoder();
    let id = encoder.__backend_id();
    let mut run = |pipeline: &PipelineHandle| {
        d.dispatch_ex(
            &mut encoder,
            pipeline,
            &[Binding::new(0, &out, 0)],
            &[],
            [1, 1, 1],
            [1, 1, 1],
            &[],
        )
    };
    for declared in [None, Some(0)] {
        match create(default_bytes + 4, declared) {
            Ok(pipeline) => {
                let got = run(&pipeline);
                let Err(ContractError::InvalidArgument(message)) = got else {
                    panic!("{declared:?} {got:?}");
                };
                assert!(message.contains("static threadgroup memory"), "{message}");
                assert_eq!(d.open.lock()[&id].len(), 0);
                println!("static memory over the limit ({declared:?}): rejected when recording");
            }
            Err(e) => {
                assert!(driver_rejected_the_kernel(&e), "{declared:?} {e:?}");
                println!(
                    "static memory over the limit ({declared:?}): rejected at creation: {e:?}"
                );
            }
        }
    }
    let exact = create(default_bytes, None).expect("exactly the limit");
    assert_eq!(run(&exact), Ok(()));
    d.submit(encoder, &[]).expect("submit");
    assert_eq!(
        d.download_blocking(&out, 0, 4).expect("download"),
        42_u32.to_le_bytes()
    );
}

/// device の上限を超える宣言は、NVRTC を呼ぶ前に断られる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_declaration_above_the_device_limit_is_rejected_before_compiling() {
    let d = device();
    let opt_in_bytes = d.extensions.shared_memory.opt_in_bytes;
    let opt_in_bytes = opt_in_bytes.expect("opt-in limit");
    let before = d.nvrtc_calls.load(Ordering::SeqCst);
    let made = d.create_pipeline_with_group_memory(
        input(),
        &BindingLayout::new(vec![0, 1]),
        &[],
        opt_in_bytes + 1,
    );
    assert!(matches!(made, Err(ContractError::InvalidArgument(_))));
    assert_eq!(d.nvrtc_calls.load(Ordering::SeqCst), before);
}

/// subgroup の幅の指定は、幅の値にも通らない入力にも依らず、問合せの段階を載せた `CapabilityInsufficient` で、NVRTC と
/// driver の呼び出しの回数も、パイプラインの表も変えない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_subgroup_size_compiles_nothing_and_leaves_the_table_unchanged() {
    let d = device();
    let state = || {
        let pipelines = d
            .pipelines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            d.nvrtc_calls.load(Ordering::SeqCst),
            d.pipeline_driver_calls.load(Ordering::SeqCst),
            pipelines.map.len(),
            pipelines.next_id,
        )
    };
    d.create_pipeline(input(), &BindingLayout::new(vec![0, 1]))
        .expect("no subgroup size");
    let before = state();
    assert_eq!(before.2, 1);
    let bad = || PipelineInput::Ptx {
        source: "",
        entry_point: "",
    };
    for (input, slots) in [
        (input as fn() -> PipelineInput<'static>, vec![0, 1]),
        (bad, vec![0, 0]),
    ] {
        for size in [0, 1, 32, u32::MAX] {
            let layout = BindingLayout::new(slots.clone());
            let made = d.create_pipeline_with_subgroup_size(input(), &layout, &[], size);
            assert_eq!(
                made.err(),
                Some(ContractError::CapabilityInsufficient {
                    feature: SUBGROUP_SIZE_CONTROL,
                    required: CapabilityLevel::S1,
                    actual: d.query(SUBGROUP_SIZE_CONTROL),
                }),
                "{size}"
            );
            assert_eq!(state(), before, "{size}");
        }
    }
}

/// 時刻の鍵が使えない device でも、時刻のカウンターを読む CUDA C と PTX からパイプラインを作れる。
/// 読まない PTX は、頭の行が device に合うことの対照。起動はしない。
#[test]
#[ignore = "requires a CUDA device"]
fn native_kernels_that_read_the_clock_are_created() {
    let d = device();
    for key in [SHADER_CLOCK_SUBGROUP, SHADER_CLOCK_DEVICE] {
        assert_eq!(d.query(key), CapabilityLevel::Unsupported, "{key:?}");
    }
    let (version, target) = own_header(&d);
    let create = |input: PipelineInput<'_>| {
        let shown = format!("{input:?}");
        let created = d.create_pipeline(input, &BindingLayout::new(vec![0]));
        assert!(created.is_ok(), "{shown}: {:?}", created.err());
    };
    create(CLOCK_CUDA_C);
    for value in ["0", "%clock64"] {
        let source = value_ptx(&version, &target, value);
        create(PipelineInput::Ptx {
            source: &source,
            entry_point: "k",
        });
    }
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

/// 非同期の barrier の初期化と、到着・待ち。NVRTC がヘッダーの探索先なしでコンパイルできるように PTX を直に書く。
macro_rules! mbarrier_ptx {
    () => {
        r#"
__device__ unsigned int mbar_address(unsigned long long* bar) {
    unsigned int address;
    asm volatile("{ .reg .u64 a; cvta.to.shared.u64 a, %1; cvt.u32.u64 %0, a; }" : "=r"(address) : "l"(bar));
    return address;
}
__device__ void mbar_init(unsigned int bar) {
    asm volatile("mbarrier.init.shared.b64 [%0], 1;" :: "r"(bar) : "memory");
}
__device__ void mbar_arrive_and_wait(unsigned int bar) {
    unsigned long long state;
    unsigned int done = 0;
    asm volatile("mbarrier.arrive.shared.b64 %0, [%1];" : "=l"(state) : "r"(bar) : "memory");
    while (!done) {
        asm volatile("{ .reg .pred p; mbarrier.test_wait.shared.b64 p, [%1], %2; selp.b32 %0, 1, 0, p; }" : "=r"(done) : "r"(bar), "l"(state) : "memory");
    }
}
"#
    };
}

/// 共有メモリに置いた非同期の barrier を 1 スレッドで初期化し、到着と待ちを 1 回ずつ通してから書く。
const ASYNC_BARRIER: &str = concat!(
    mbarrier_ptx!(),
    r#"
extern "C" __global__ void async_barrier(unsigned int* out) {
    __shared__ __align__(8) unsigned long long bar;
    if (threadIdx.x == 0) {
        unsigned int mbar = mbar_address(&bar);
        mbar_init(mbar);
        mbar_arrive_and_wait(mbar);
        out[0] = 77u;
    }
}
"#
);

/// 非同期の barrier の鍵が使える device では、命令を使うカーネルが終わって値を書く。使えない device ではその答えを返す。
#[test]
#[ignore = "requires a CUDA device"]
fn the_async_barrier_key_matches_a_kernel_that_uses_it() {
    let d = device();
    let usable = d.capabilities.compute_capability >= (8, 0);
    assert_eq!(d.query_ex(ASYNC_MEMORY_BARRIER), runtime_decided(usable));
    if !usable {
        return;
    }
    let pipeline = d
        .create_pipeline(
            PipelineInput::CudaC {
                source: ASYNC_BARRIER,
                entry_point: "async_barrier",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("pipeline");
    let out = d
        .allocate(4, BufferUsage::STORAGE | BufferUsage::DOWNLOAD)
        .expect("buffer");
    let mut encoder = d.create_encoder();
    d.dispatch_ex(
        &mut encoder,
        &pipeline,
        &[Binding::new(0, &out, 0)],
        &[],
        [1, 1, 1],
        [1, 1, 1],
        &[],
    )
    .expect("record");
    d.submit(encoder, &[]).expect("submit");
    assert_eq!(
        d.download_blocking(&out, 0, 4).expect("download"),
        77_u32.to_le_bytes()
    );
}

/// 入力の 16 語を非同期のまとめ写しで共有メモリへ移し、終わりを barrier で待ってから、各語に 1 を足して書く。
const BULK_COPY: &str = concat!(
    mbarrier_ptx!(),
    r#"
extern "C" __global__ void bulk_copy(unsigned int* out, const unsigned int* in) {
    __shared__ __align__(16) unsigned int buf[16];
    __shared__ __align__(8) unsigned long long bar;
    unsigned int dst, mbar;
    asm volatile("{ .reg .u64 a; cvta.to.shared.u64 a, %1; cvt.u32.u64 %0, a; }" : "=r"(dst) : "l"(buf));
    mbar = mbar_address(&bar);
    mbar_init(mbar);
    asm volatile("fence.proxy.async.shared::cta;" ::: "memory");
    asm volatile("mbarrier.expect_tx.relaxed.cta.shared.b64 [%0], 64;" :: "r"(mbar) : "memory");
    asm volatile("cp.async.bulk.shared::cluster.global.mbarrier::complete_tx::bytes [%0], [%1], 64, [%2];" :: "r"(dst), "l"(in), "r"(mbar) : "memory");
    mbar_arrive_and_wait(mbar);
    for (int i = 0; i < 16; ++i) { out[i] = buf[i] + 1u; }
}
"#
);

/// 2 つのグループの cluster で、相手の共有メモリへ非同期に 1 語を書き、自分に届いた語を barrier で待ってから書く。
const PEER_STORE: &str = concat!(
    mbarrier_ptx!(),
    r#"
extern "C" __global__ void peer_store(unsigned int* out) {
    __shared__ unsigned int slot;
    __shared__ __align__(8) unsigned long long bar;
    unsigned int rank, dst, mbar, peer_dst, peer_bar;
    asm volatile("mov.u32 %0, %%cluster_ctarank;" : "=r"(rank));
    asm volatile("{ .reg .u64 a; cvta.to.shared.u64 a, %1; cvt.u32.u64 %0, a; }" : "=r"(dst) : "l"(&slot));
    mbar = mbar_address(&bar);
    mbar_init(mbar);
    asm volatile("fence.proxy.async.shared::cta;" ::: "memory");
    asm volatile("mbarrier.expect_tx.relaxed.cta.shared.b64 [%0], 4;" :: "r"(mbar) : "memory");
    asm volatile("barrier.cluster.arrive.aligned; barrier.cluster.wait.aligned;" ::: "memory");
    asm volatile("mapa.shared::cluster.u32 %0, %1, %2;" : "=r"(peer_dst) : "r"(dst), "r"(rank ^ 1u));
    asm volatile("mapa.shared::cluster.u32 %0, %1, %2;" : "=r"(peer_bar) : "r"(mbar), "r"(rank ^ 1u));
    asm volatile("st.async.shared::cluster.mbarrier::complete_tx::bytes.u32 [%0], %1, [%2];" :: "r"(peer_dst), "r"(500u + rank), "r"(peer_bar) : "memory");
    mbar_arrive_and_wait(mbar);
    out[blockIdx.x] = *(volatile unsigned int*)&slot;
    asm volatile("barrier.cluster.arrive.aligned; barrier.cluster.wait.aligned;" ::: "memory");
}
"#
);

/// 非同期のまとめ写しと相手のグループへの非同期の書き込みを使うカーネルの結果が、Rust の側で組んだ期待と一致する。
/// 使えない device では、2 つの鍵がその答えを返す。
#[test]
#[ignore = "requires a CUDA device"]
fn async_copy_and_peer_store_match_the_expected_words() {
    let d = device();
    let usable = d.capabilities.compute_capability >= (9, 0);
    for key in [ASYNC_MEMORY_COPY, ASYNC_MEMORY_CLUSTER_STORE] {
        assert_eq!(d.query_ex(key), runtime_decided(usable), "{key:?}");
    }
    if !usable {
        return;
    }
    let bytes_of =
        |words: &[u32]| -> Vec<u8> { words.iter().flat_map(|w| w.to_le_bytes()).collect() };
    let usage = BufferUsage::STORAGE | BufferUsage::DOWNLOAD | BufferUsage::UPLOAD;
    let words: Vec<u32> = (0..16).map(|i| i * 7 + 3).collect();
    let input = d.allocate(64, usage).expect("input");
    d.upload(&input, 0, &bytes_of(&words)).expect("upload");
    let copied = d.allocate(64, usage).expect("copied");
    let stored = d.allocate(8, usage).expect("stored");
    let copy = d
        .create_pipeline(
            PipelineInput::CudaC {
                source: BULK_COPY,
                entry_point: "bulk_copy",
            },
            &BindingLayout::new(vec![0, 1]),
        )
        .expect("copy pipeline");
    let store = d
        .create_pipeline(
            PipelineInput::CudaC {
                source: PEER_STORE,
                entry_point: "peer_store",
            },
            &BindingLayout::new(vec![0]),
        )
        .expect("store pipeline");
    let mut encoder = d.create_encoder();
    d.dispatch_ex(
        &mut encoder,
        &copy,
        &[Binding::new(0, &copied, 0), Binding::new(1, &input, 0)],
        &[],
        [1, 1, 1],
        [1, 1, 1],
        &[],
    )
    .expect("record the copy");
    d.dispatch_with_attributes(
        &mut encoder,
        &store,
        &[Binding::new(0, &stored, 0)],
        &[],
        [2, 1, 1],
        [1, 1, 1],
        &[],
        &LaunchAttributes::new().with_cluster_size([2, 1, 1]),
    )
    .expect("record the store");
    d.submit(encoder, &[]).expect("submit");
    let expected: Vec<u32> = words.iter().map(|w| w + 1).collect();
    assert_eq!(
        d.download_blocking(&copied, 0, 64).expect("download"),
        bytes_of(&expected)
    );
    assert_eq!(
        d.download_blocking(&stored, 0, 8).expect("download"),
        bytes_of(&[501, 500])
    );
}

/// 最大のスレッド数の属性の読みが失敗した作成は `BackendFailure` で、表に何も残らない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_failed_thread_maximum_read_fails_the_creation() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_INVALID_VALUE;

    const OP: &str = "cuFuncGetAttribute";
    let d = device();
    // 同じ名前の最初の読みは共有メモリの上限で、宣言が無ければ失敗は捨てられる。
    d.injection.arm(OP, CUDA_ERROR_INVALID_VALUE);
    d.injection.arm_next(OP, CUDA_ERROR_INVALID_VALUE);
    let made = d.create_pipeline(input(), &BindingLayout::new(vec![0, 1]));
    assert!(
        matches!(made, Err(ContractError::BackendFailure { op: OP, .. })),
        "{made:?}"
    );
    let pipelines = d
        .pipelines
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert!(pipelines.map.is_empty());
}

/// 最大のスレッド数の問合せは、ロストの前は表に無い印に `InvalidArgument` を、ロストの後は印に依らず `DeviceLost` を返す。
#[test]
#[ignore = "requires a CUDA device"]
fn the_thread_maximum_query_checks_loss_first() {
    use cudarc::driver::sys::CUresult::CUDA_ERROR_ILLEGAL_ADDRESS;

    let d = device();
    let layout = BindingLayout::new(vec![0, 1]);
    let pipeline = d.create_pipeline(input(), &layout).expect("pipeline");
    assert!(d.pipeline_max_threads(&pipeline).is_ok_and(|n| n > 0));
    assert_eq!(
        d.pipeline_max_threads(&PipelineHandle::__backend_new(u64::MAX, d.id)),
        Err(ContractError::InvalidArgument(
            "pipeline_max_threads: unknown pipeline".into()
        ))
    );
    d.injection
        .arm("cuFuncGetAttribute", CUDA_ERROR_ILLEGAL_ADDRESS);
    assert!(d.create_pipeline(input(), &layout).is_err());
    assert!(d.is_lost());
    let lost = Err(ContractError::DeviceLost {
        generation: d.generation(),
    });
    for handle in [
        pipeline,
        PipelineHandle::__backend_new(u64::MAX, d.id),
        PipelineHandle::__backend_new(u64::MAX, 0),
    ] {
        assert_eq!(d.pipeline_max_threads(&handle), lost);
    }
}

/// 総数を渡す dispatch は、CUDA C のカーネルでは倍数の総数だけを、商のグループの数と渡した総数で記録し、拒む入力では記録先を変えない。
/// 作っていない印は、倍数でない総数でも `InvalidArgument`。
#[test]
#[ignore = "requires a CUDA device"]
fn a_thread_grid_is_recorded_only_for_multiples_of_the_group() {
    let d = device();
    let other = device();
    let layout = BindingLayout::new(vec![0, 1]);
    let pipeline = d.create_pipeline(input(), &layout).expect("pipeline");
    let foreign = other.create_pipeline(input(), &layout).expect("pipeline");
    let usage = BufferUsage::STORAGE | BufferUsage::DOWNLOAD;
    let out = d.allocate(8, usage).expect("buffer");
    let words = 0_u32.to_le_bytes();
    let record = |encoder: &mut CommandEncoder, pipeline: &PipelineHandle, grid, group| {
        d.dispatch_threads_ex(
            encoder,
            pipeline,
            &[Binding::new(0, &out, 0)],
            &[ConstantBinding::new(1, &words)],
            grid,
            group,
            &[],
        )
    };
    let mut encoder = d.create_encoder();
    let id = encoder.__backend_id();
    let count = || d.open.lock()[&id].len();

    let mut other_encoder = other.create_encoder();
    assert_eq!(
        record(&mut other_encoder, &foreign, [8, 1, 1], [4, 1, 1]),
        Err(ContractError::InvalidArgument(
            "encoder is not open on this device".into()
        ))
    );
    assert_eq!(
        record(&mut encoder, &foreign, [0; 3], [1; 3]),
        Err(ContractError::DeviceMismatch)
    );
    assert!(matches!(
        record(&mut encoder, &pipeline, [0, 1, 1], [4, 1, 1]),
        Err(ContractError::InvalidArgument(_))
    ));
    assert_eq!(
        record(&mut encoder, &pipeline, [7, 1, 1], [4, 1, 1]),
        Err(ContractError::Unsupported {
            op: "dispatch_threads_ex",
            backend: BACKEND,
        })
    );
    let unknown = PipelineHandle::__backend_new(u64::MAX, d.id);
    assert_eq!(
        record(&mut encoder, &unknown, [7, 1, 1], [4, 1, 1]),
        Err(ContractError::InvalidArgument(
            "dispatch_ex: unknown pipeline".into()
        ))
    );
    let over = d
        .pipeline_max_threads(&pipeline)
        .expect("maximum")
        .checked_add(1)
        .expect("maximum plus one");
    assert!(matches!(
        record(&mut encoder, &pipeline, [over, 1, 1], [over, 1, 1]),
        Err(ContractError::InvalidArgument(_))
    ));
    assert_eq!(count(), 0);

    record(&mut encoder, &pipeline, [8, 1, 1], [4, 1, 1]).expect("record");
    d.dispatch_ex(
        &mut encoder,
        &pipeline,
        &[Binding::new(0, &out, 0)],
        &[ConstantBinding::new(1, &words)],
        [2, 1, 1],
        [4, 1, 1],
        &[],
    )
    .expect("record");
    assert_eq!(
        recorded_grids(&d, id),
        [
            LaunchGrid::Threads {
                groups: [2, 1, 1],
                threads: [8, 1, 1],
            },
            LaunchGrid::Direct([2, 1, 1]),
        ]
    );
}

/// 開いている記録先 `id` の、dispatch のグループの数の持ち方。dispatch のほかの記録があれば失敗する。
fn recorded_grids(d: &CudaDevice, id: u64) -> Vec<LaunchGrid> {
    d.open.lock()[&id]
        .iter()
        .map(|record| match record {
            TransferRecord::Dispatch(r) => r.grid,
            other => panic!("{other:?}"),
        })
        .collect()
}

/// WGSL から変換したカーネルは、倍数でない総数を、切り上げたグループの数と渡した総数で記録する。グループの数の上限は切り上げた数で照らし、
/// 1 グループの大きさの食い違いと 0 も断る。拒む入力は記録先を変えない。起動はしない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_remainder_is_recorded_for_a_translated_kernel() {
    within(|| {
        let mut d = device();
        d.wgsl_translator = Some(translate_to_cuda_c);
        let group = [4, 2, 3];
        let source = counting_wgsl([8, 4, 6], group);
        let input = PipelineInput::Wgsl {
            source: &source,
            entry_point: "k",
        };
        let pipeline = d
            .create_pipeline(input, &BindingLayout::new(vec![0]))
            .expect("pipeline");
        let buffer = counters(&d, 1);
        let mut encoder = d.create_encoder();
        let id = encoder.__backend_id();
        let mut record = |threads, group| {
            d.dispatch_threads_ex(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &buffer, 0)],
                &[],
                threads,
                group,
                &[],
            )
        };
        let [_, most, _] = d.limits.max_dispatch_dims;
        let full = most.checked_mul(2).expect("threads");
        let over = full.checked_add(1).expect("threads plus one");
        assert_eq!(
            record([1, over, 1], group),
            Err(ContractError::InvalidArgument(
                "dispatch_dims exceeds the limit".into()
            ))
        );
        for (threads, group) in [([7, 1, 1], [2, 2, 3]), ([7, 0, 1], group)] {
            let got = record(threads, group);
            assert!(
                matches!(got, Err(ContractError::InvalidArgument(_))),
                "{got:?}"
            );
        }
        assert_eq!(recorded_grids(&d, id), []);
        let accepted = [
            ([9, 5, 7], [3, 3, 3]),
            ([8, 3, 6], [2, 2, 2]),
            ([1, full, 1], [1, most, 1]),
        ];
        for (threads, _) in accepted {
            assert_eq!(record(threads, group), Ok(()), "{threads:?}");
        }
        assert_eq!(
            recorded_grids(&d, id),
            accepted.map(|(threads, groups)| LaunchGrid::Threads { groups, threads })
        );
    });
}

/// 番兵の語の初めの値。1 を足されると変わる。
const SENTINEL: u32 = 0xA5A5_5A5A;

/// 各スレッドが、総数の X・Y から作った通し番号の語に 1 を足す。語の数の外は書かない。
const COUNT_THREADS: &str = r#"
struct Grid { unsigned int x; unsigned int y; unsigned int words; };
extern "C" __global__ void count_threads(unsigned int* data, Grid grid) {
    unsigned long long x = (unsigned long long)blockIdx.x * blockDim.x + threadIdx.x;
    unsigned long long y = (unsigned long long)blockIdx.y * blockDim.y + threadIdx.y;
    unsigned long long z = (unsigned long long)blockIdx.z * blockDim.z + threadIdx.z;
    unsigned long long i = x + grid.x * (y + grid.y * z);
    if (i < grid.words) { atomicAdd(&data[i], 1u); }
}
"#;

/// 倍数の総数と 1 グループの大きさの組。1 次元と 3 次元。
const THREAD_GRIDS: [([u32; 3], [u32; 3]); 2] = [([64, 1, 1], [16, 1, 1]), ([8, 4, 6], [4, 2, 3])];

/// 総数のスレッド数と、番兵を足した語の数。
fn thread_words(grid: [u32; 3]) -> (u32, u32) {
    let threads = grid[0]
        .checked_mul(grid[1])
        .and_then(|n| n.checked_mul(grid[2]))
        .expect("thread count");
    (threads, threads.checked_add(1).expect("word count"))
}

/// `COUNT_THREADS` と同じ数え方の WGSL。束縛は番号 0 のバッファだけ。
fn counting_wgsl(grid: [u32; 3], group: [u32; 3]) -> String {
    let [x, y, _] = grid;
    let [gx, gy, gz] = group;
    let (_, len) = thread_words(grid);
    format!(
        "@group(0) @binding(0) var<storage, read_write> data: array<u32>;\n\
        @compute @workgroup_size({gx}, {gy}, {gz}) fn k(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
        let i = id.x + {x}u * (id.y + {y}u * id.z);\n\
        if (i < {len}u) {{ data[i] += 1u; }}\n\
        }}"
    )
}

/// 0 の語の後に番兵を 1 語置いたバッファ。
fn counters(d: &CudaDevice, threads: u32) -> BufferHandle {
    let mut values = vec![0; usize::try_from(threads).expect("thread count")];
    values.push(SENTINEL);
    words(d, &values)
}

/// 全スレッドが 1 回ずつ書き、番兵が変わらないことを確かめる。
fn check_counted(d: &CudaDevice, buffer: &BufferHandle, threads: u32) {
    let got = read_words(d, buffer);
    let (last, counted) = got.split_last().expect("sentinel");
    assert_eq!(*last, SENTINEL);
    assert_eq!(
        counted.len(),
        usize::try_from(threads).expect("thread count")
    );
    assert!(counted.iter().all(|w| *w == 1), "{counted:?}");
}

/// `COUNT_THREADS` の定数の引数。
fn grid_bytes(grid: [u32; 3]) -> Vec<u8> {
    let (_, len) = thread_words(grid);
    [grid[0], grid[1], len]
        .iter()
        .flat_map(|w| w.to_ne_bytes())
        .collect()
}

fn count_threads_pipeline(d: &CudaDevice) -> PipelineHandle {
    d.create_pipeline(
        PipelineInput::CudaC {
            source: COUNT_THREADS,
            entry_point: "count_threads",
        },
        &BindingLayout::new(vec![0, 1]),
    )
    .expect("pipeline")
}

/// パイプラインの最大のスレッド数ちょうどのグループは走り、1 つ超えると 2 つの操作とも記録の前に断られる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_threadgroup_of_exactly_the_maximum_runs_and_one_more_is_rejected() {
    within(|| {
        let d = device();
        let pipeline = count_threads_pipeline(&d);
        let max = d.pipeline_max_threads(&pipeline).expect("maximum");
        let over = [max.checked_add(1).expect("maximum plus one"), 1, 1];
        let grid = [max, 1, 1];
        let buffer = counters(&d, max);
        let bindings = [Binding::new(0, &buffer, 0)];
        let bytes = grid_bytes(grid);
        let consts = [ConstantBinding::new(1, &bytes)];
        let mut encoder = d.create_encoder();
        let refused = [
            d.dispatch_ex(
                &mut encoder,
                &pipeline,
                &bindings,
                &consts,
                [1, 1, 1],
                over,
                &[],
            ),
            d.dispatch_threads_ex(&mut encoder, &pipeline, &bindings, &consts, over, over, &[]),
        ];
        for got in refused {
            let Err(ContractError::InvalidArgument(message)) = got else {
                panic!("{got:?}");
            };
            assert!(message.contains(&format!("{over:?}")), "{message}");
            assert!(message.contains(&format!("maximum of {max} ")), "{message}");
        }
        d.dispatch_ex(
            &mut encoder,
            &pipeline,
            &bindings,
            &consts,
            [1, 1, 1],
            grid,
            &[],
        )
        .expect("record");
        d.submit(encoder, &[]).expect("submit");
        check_counted(&d, &buffer, max);
    });
}

// TASK-2064
/// 0 を含む大きさ、軸ごとの上限か積の上限を超える大きさは、3 つの操作とも `InvalidArgument` で断り、記録が増えない。
/// 軸ごとの上限ちょうどの大きさは、3 つとも記録される。
#[test]
#[ignore = "requires a CUDA device"]
fn a_threadgroup_outside_the_device_limits_is_rejected_on_every_path() {
    within(|| {
        let d = device();
        let pipeline = count_threads_pipeline(&d);
        let WorkgroupLimits {
            invocations,
            size: [x, y, z],
        } = d.workgroup_limits;
        let over = |n: u32| n.checked_add(1).expect("limit plus one");
        let buffer = counters(&d, 1);
        let groups = d
            .allocate(12, BufferUsage::INDIRECT | BufferUsage::UPLOAD)
            .expect("indirect buffer");
        let bytes = grid_bytes([1, 1, 1]);
        let mut encoder = d.create_encoder();
        let id = encoder.__backend_id();
        let count = || d.open.lock()[&id].len();
        let mut record = |threads: [u32; 3]| {
            let bindings = [Binding::new(0, &buffer, 0)];
            let consts = [ConstantBinding::new(1, &bytes)];
            [
                d.dispatch_ex(
                    &mut encoder,
                    &pipeline,
                    &bindings,
                    &consts,
                    [1, 1, 1],
                    threads,
                    &[],
                ),
                d.dispatch_with_attributes(
                    &mut encoder,
                    &pipeline,
                    &bindings,
                    &consts,
                    [1, 1, 1],
                    threads,
                    &[],
                    &LaunchAttributes::new(),
                ),
                d.dispatch_indirect_ex(
                    &mut encoder,
                    &pipeline,
                    &bindings,
                    &consts,
                    &groups,
                    0,
                    threads,
                    &[],
                ),
            ]
        };
        for threads in [
            [0, 1, 1],
            [1, 0, 1],
            [1, 1, 0],
            [0; 3],
            [over(x), 1, 1],
            [1, over(y), 1],
            [1, 1, over(z)],
            [over(invocations.div_ceil(2)), 2, 1],
        ] {
            for got in record(threads) {
                let Err(ContractError::InvalidArgument(message)) = got else {
                    panic!("{threads:?} {got:?}");
                };
                assert!(message.contains(&format!("{threads:?}")), "{message}");
            }
            assert_eq!(count(), 0, "{threads:?}");
        }
        for got in record([1, 1, z]) {
            assert_eq!(got, Ok(()));
        }
        assert_eq!(count(), 3);
    });
}

// TASK-2064
/// 共有メモリの合計の超過、静的な量を読めていないこと、静的な量の超過を、4 つの操作とも `InvalidArgument` で断り、記録が増えない。
/// 上限ちょうどの合計は、4 つとも記録される。後の 2 つは、作った後のパイプラインの上限を書き換えて作る。
#[test]
#[ignore = "requires a CUDA device"]
fn shared_memory_outside_the_limits_is_rejected_on_every_path() {
    use compute_extension::DynamicMemoryLimit;

    within(|| {
        let d = device();
        let pipeline = d
            .create_pipeline(input(), &BindingLayout::new(vec![0, 1]))
            .expect("pipeline");
        let max = u32::try_from(d.extensions.shared_memory.default_bytes).expect("limit");
        let set_limit = |limit| {
            let mut pipelines = d
                .pipelines
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let entry = pipelines.map.get_mut(&pipeline.__backend_id());
            entry.expect("pipeline entry").dynamic_memory_limit = limit;
        };
        let out = d.allocate(8, BufferUsage::STORAGE).expect("buffer");
        let groups = d
            .allocate(12, BufferUsage::INDIRECT | BufferUsage::UPLOAD)
            .expect("indirect buffer");
        let mut encoder = d.create_encoder();
        let id = encoder.__backend_id();
        let count = || d.open.lock()[&id].len();
        let mut record = |memory: &[u32]| {
            let memory: Vec<_> = memory
                .iter()
                .map(|bytes| ThreadgroupMemory::new(0, *bytes))
                .collect();
            let bindings = [Binding::new(0, &out, 0)];
            let words = 1_u32.to_le_bytes();
            let consts = [ConstantBinding::new(1, &words)];
            let (dims, threads) = ([2, 1, 1], [4, 1, 1]);
            let e = &mut encoder;
            [
                d.dispatch_ex(e, &pipeline, &bindings, &consts, dims, threads, &memory),
                d.dispatch_threads_ex(
                    e,
                    &pipeline,
                    &bindings,
                    &consts,
                    [8, 1, 1],
                    threads,
                    &memory,
                ),
                d.dispatch_indirect_ex(
                    e, &pipeline, &bindings, &consts, &groups, 0, threads, &memory,
                ),
                d.dispatch_with_attributes(
                    e,
                    &pipeline,
                    &bindings,
                    &consts,
                    dims,
                    threads,
                    &memory,
                    &LaunchAttributes::new(),
                ),
            ]
        };
        let within_limit = DynamicMemoryLimit::Bytes(u64::from(max));
        let static_over = DynamicMemoryLimit::StaticOver {
            static_bytes: u64::from(max) + 1,
            limit: u64::from(max),
        };
        let exceeded = format!("exceeds the pipeline limit of {max}");
        for (limit, memory, expected) in [
            (within_limit, &[max, 1][..], exceeded.as_str()),
            (DynamicMemoryLimit::Unread, &[1], "could not be read"),
            (static_over, &[], "static threadgroup memory"),
        ] {
            set_limit(limit);
            for got in record(memory) {
                let Err(ContractError::InvalidArgument(message)) = got else {
                    panic!("{limit:?} {got:?}");
                };
                assert!(message.contains(expected), "{message}");
            }
            assert_eq!(count(), 0, "{limit:?}");
        }
        set_limit(within_limit);
        for got in record(&[max - 1, 1]) {
            assert_eq!(got, Ok(()));
        }
        assert_eq!(count(), 4);
    });
}

/// 倍数の総数を渡す dispatch は、CUDA C の全スレッドがちょうど 1 回ずつ走る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_thread_grid_runs_each_cuda_c_thread_once() {
    within(|| {
        let d = device();
        let pipeline = count_threads_pipeline(&d);
        for (grid, group) in THREAD_GRIDS {
            let (threads, _) = thread_words(grid);
            let buffer = counters(&d, threads);
            let bytes = grid_bytes(grid);
            let mut encoder = d.create_encoder();
            d.dispatch_threads_ex(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &buffer, 0)],
                &[ConstantBinding::new(1, &bytes)],
                grid,
                group,
                &[],
            )
            .expect("record");
            d.submit(encoder, &[]).expect("submit");
            check_counted(&d, &buffer, threads);
        }
    });
}

/// 倍数の総数を渡す dispatch は、WGSL の全スレッドがちょうど 1 回ずつ走る。
#[test]
#[ignore = "requires a CUDA device"]
fn a_thread_grid_runs_each_wgsl_thread_once() {
    within(|| {
        let mut d = device();
        d.wgsl_translator = Some(translate_to_cuda_c);
        for (grid, group) in THREAD_GRIDS {
            let source = counting_wgsl(grid, group);
            let pipeline = d
                .create_pipeline(
                    PipelineInput::Wgsl {
                        source: &source,
                        entry_point: "k",
                    },
                    &BindingLayout::new(vec![0]),
                )
                .expect("pipeline");
            let (threads, _) = thread_words(grid);
            let buffer = counters(&d, threads);
            let mut encoder = d.create_encoder();
            d.dispatch_threads_ex(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &buffer, 0)],
                &[],
                grid,
                group,
                &[],
            )
            .expect("record");
            d.submit(encoder, &[]).expect("submit");
            check_counted(&d, &buffer, threads);
        }
    });
}

/// 番号の試験の、スレッドの総数と 1 グループの大きさ。WGSL・初めの語・期待の語は、どれもこの値から作る。
#[derive(Debug, Clone, Copy)]
struct Numbering {
    threads: [u32; 3],
    block: [u32; 3],
}

/// 総数の外のスレッドに当たる語の、初めの値。走ってしまったスレッドが番号を足すと変わる。
const OUTSIDE: u32 = 0x5A5A_A5A5;

/// 倍数の総数。グループの数（2・3・5）・1 グループの大きさ・総数のどれも、軸ごとの値がどの 2 つも違う。
const WHOLE: Numbering = Numbering {
    threads: [8, 6, 15],
    block: [4, 2, 3],
};

/// `WHOLE` のグループの数。
const WHOLE_GROUPS: [u32; 3] = [2, 3, 5];

/// x・y・z の順に、その軸だけに余りのある総数。総数は、軸ごとの値がどの 2 つも違う。
const ONE_AXIS: [Numbering; 3] = [
    Numbering {
        threads: [5, 6, 9],
        block: [4, 2, 3],
    },
    Numbering {
        threads: [12, 5, 9],
        block: [4, 2, 3],
    },
    Numbering {
        threads: [12, 6, 7],
        block: [4, 2, 3],
    },
];

/// 全部の軸に余りのある総数。
const EVERY_AXIS: Numbering = Numbering {
    threads: [9, 5, 7],
    block: [4, 2, 3],
};

/// 1 グループより小さい総数。初めの 1 件は 1 スレッドだけ。
const WITHIN_ONE_GROUP: [Numbering; 2] = [
    Numbering {
        threads: [1, 1, 1],
        block: [4, 2, 3],
    },
    Numbering {
        threads: [3, 1, 2],
        block: [4, 2, 3],
    },
];

/// 倍数でない総数の全部。
fn remainders() -> Vec<Numbering> {
    let mut all = ONE_AXIS.to_vec();
    all.push(EVERY_AXIS);
    all.extend(WITHIN_ONE_GROUP);
    all
}

impl Numbering {
    /// 起動するグループの数。
    fn groups(self) -> [u32; 3] {
        compute_extension::groups_from_threads(self.threads, self.block).expect("groups")
    }

    /// 起動するスレッドの、軸ごとの数（総数を 1 グループの大きさの倍数へ切り上げた数）。
    fn launched(self) -> [u32; 3] {
        let mut launched = self.groups();
        for (count, size) in launched.iter_mut().zip(self.block) {
            *count = count.checked_mul(size).expect("launched threads");
        }
        launched
    }

    /// 起動する全スレッドの、グループの番号とグループの中の番号。語の並びの順（x が最も速く動く）。
    fn launched_threads(self) -> Vec<([u32; 3], [u32; 3])> {
        let [x, y, z] = self.launched();
        let [bx, by, bz] = self.block;
        let mut threads = Vec::new();
        for k in 0..z {
            for j in 0..y {
                for i in 0..x {
                    threads.push(([i / bx, j / by, k / bz], [i % bx, j % by, k % bz]));
                }
            }
        }
        threads
    }

    /// スレッドの番号。
    fn number(self, group: [u32; 3], local: [u32; 3]) -> [u32; 3] {
        std::array::from_fn(|axis| group[axis] * self.block[axis] + local[axis])
    }

    /// 各スレッドが、起動する範囲の通し番号の語に、1 を 24 ビット上げた値と自分の x・y・z の番号（8 ビットずつ）を足す WGSL。
    /// 語は起動するスレッドごとに分かれるので、総数の外のスレッドが走れば、そのスレッドの語が変わる。
    fn wgsl(self) -> String {
        let [x, y, _] = self.launched();
        let [bx, by, bz] = self.block;
        format!(
            "@group(0) @binding(0) var<storage, read_write> data: array<u32>;\n\
            @compute @workgroup_size({bx}, {by}, {bz}) fn k(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
            data[id.x + {x}u * (id.y + {y}u * id.z)] += 0x1000000u + id.x + id.y * 0x100u + id.z * 0x10000u;\n\
            }}"
        )
    }

    /// `wgsl` のカーネルを `launches` 回起動した後の語。`runs` は、スレッドが戻らずに書くか。総数の中の語は 0、外の語は `OUTSIDE` から
    /// 始まり、末尾に番兵を 1 語置く。
    fn words_when(self, launches: u32, runs: impl Fn([u32; 3], [u32; 3]) -> bool) -> Vec<u32> {
        let mut words: Vec<u32> = self
            .launched_threads()
            .into_iter()
            .map(|(group, local)| {
                let id = self.number(group, local);
                let start = if self.contains(id) { 0 } else { OUTSIDE };
                let [i, j, k] = id;
                let value = 0x0100_0000 + i + j * 0x100 + k * 0x1_0000;
                let added = if runs(group, local) {
                    value.wrapping_mul(launches)
                } else {
                    0
                };
                start.wrapping_add(added)
            })
            .collect();
        words.push(SENTINEL);
        words
    }

    /// 番号が総数の中にあるか。
    fn contains(self, id: [u32; 3]) -> bool {
        id.iter().zip(&self.threads).all(|(id, total)| id < total)
    }

    /// 起動の前の語。
    fn initial(self) -> Vec<u32> {
        self.words_when(0, |_, _| true)
    }

    /// 総数の中のスレッドだけが `launches` 回ずつ書いた後の語。
    fn expected(self, launches: u32) -> Vec<u32> {
        self.words_when(launches, |group, local| {
            self.contains(self.number(group, local))
        })
    }

    /// `d` の変換の口を通した `wgsl` のパイプラインと、`initial` の語を置いたバッファ。
    fn prepare(self, d: &CudaDevice) -> (PipelineHandle, BufferHandle) {
        let source = self.wgsl();
        let input = PipelineInput::Wgsl {
            source: &source,
            entry_point: "k",
        };
        let pipeline = d
            .create_pipeline(input, &BindingLayout::new(vec![0]))
            .expect("pipeline");
        (pipeline, words(d, &self.initial()))
    }

    /// 総数を渡す dispatch を 1 件だけ持つ記録先を投入する。
    fn launch(self, d: &CudaDevice, pipeline: &PipelineHandle, data: &BufferHandle) -> SubmitToken {
        let mut encoder = d.create_encoder();
        d.dispatch_threads_ex(
            &mut encoder,
            pipeline,
            &[Binding::new(0, data, 0)],
            &[],
            self.threads,
            self.block,
            &[],
        )
        .expect("record");
        d.submit(encoder, &[]).expect("submit")
    }
}

/// 総数を渡す dispatch で、総数の中のスレッドだけが 1 回ずつ書き、外のスレッドの語と番兵は変わらないことを確かめる。
fn check_only_the_threads_inside_write(cases: Vec<Numbering>) {
    within(move || {
        let mut d = device();
        d.wgsl_translator = Some(translate_to_cuda_c);
        for case in cases {
            let (pipeline, data) = case.prepare(&d);
            case.launch(&d, &pipeline, &data);
            assert_eq!(read_words(&d, &data), case.expected(1), "{case:?}");
        }
    });
}

/// 1 軸だけに余りのある総数。
#[test]
#[ignore = "requires a CUDA device"]
fn a_remainder_on_one_axis_runs_only_the_threads_inside() {
    check_only_the_threads_inside_write(ONE_AXIS.to_vec());
}

/// 全部の軸に余りのある総数。
#[test]
#[ignore = "requires a CUDA device"]
fn a_remainder_on_every_axis_runs_only_the_threads_inside() {
    check_only_the_threads_inside_write(vec![EVERY_AXIS]);
}

/// 1 スレッドだけの総数と、1 グループより小さい総数。
#[test]
#[ignore = "requires a CUDA device"]
fn a_thread_grid_within_one_group_runs_only_the_threads_inside() {
    check_only_the_threads_inside_write(WITHIN_ONE_GROUP.to_vec());
}

/// 余分に走るスレッドの数。軸ごとに切り上げたグループの数と 1 グループの大きさの積から、総数の積を引く。
/// 切り上げた範囲は軸ごとに 33 ビットに収まるので、`u128` では桁があふれない。
fn extra_threads(threads: [u32; 3], block: [u32; 3]) -> u128 {
    let groups = compute_extension::groups_from_threads(threads, block).expect("groups");
    let launched: u128 = groups
        .iter()
        .zip(block)
        .map(|(count, size)| u128::from(*count) * u128::from(size))
        .product();
    let inside: u128 = threads.iter().copied().map(u128::from).product();
    launched - inside
}

/// 時間を出す試験の総数。全部の軸に余りがあり、切り上げた範囲は 256・128・64。
const TIMED: Numbering = Numbering {
    threads: [253, 125, 61],
    block: [8, 8, 4],
};

/// 時間を測る回数。測る前に 1 回走らせる。
const TIMED_RUNS: u32 = 5;

/// 起動 1 件の時間。`launch` は `submit` が戻るまで、`done` は完了を待ち終えるまで、`gpu` は `gpu_timing` の差（取れなければ `None`）。
#[derive(Debug, Clone, Copy)]
struct LaunchTimes {
    launch: Duration,
    done: Duration,
    gpu: Option<Duration>,
}

impl LaunchTimes {
    /// 欄ごとの小さい方。`gpu` は、取れた方だけを見る。
    fn min(self, other: Self) -> Self {
        Self {
            launch: self.launch.min(other.launch),
            done: self.done.min(other.done),
            gpu: self.gpu.into_iter().chain(other.gpu).min(),
        }
    }
}

/// `case` を 1 回起動し、完了を待って時間を取る。`gpu_timing` が時刻を持つのは、期限なしの待ちの後だけ。
fn timed_launch(
    d: &CudaDevice,
    case: Numbering,
    pipeline: &PipelineHandle,
    data: &BufferHandle,
) -> LaunchTimes {
    let start = Instant::now();
    let token = case.launch(d, pipeline, data);
    let launch = start.elapsed();
    d.wait_blocking(token, None).expect("wait");
    let done = start.elapsed();
    let gpu = match d.gpu_timing(token) {
        GpuTiming::Available {
            start_seconds,
            end_seconds,
        } => Duration::try_from_secs_f64(end_seconds - start_seconds).ok(),
        _ => None,
    };
    LaunchTimes { launch, done, gpu }
}

/// 時間を出す試験の 1 行。時間はマイクロ秒で、GPU の時間が取れなければ `unavailable`。
fn times_line(case: Numbering, runs: u32, times: &[(&str, LaunchTimes)]) -> String {
    let us = |time: Duration| format!("{:.3}", time.as_secs_f64() * 1e6);
    let mut line = format!(
        "threads={:?} block={:?} extra_threads={} runs={runs}",
        case.threads,
        case.block,
        extra_threads(case.threads, case.block)
    );
    for (label, times) in times {
        let gpu = times.gpu.map_or_else(|| "unavailable".to_string(), us);
        line.push_str(&format!(
            " {label}_launch_us={} {label}_done_us={} {label}_gpu_us={gpu}",
            us(times.launch),
            us(times.done)
        ));
    }
    line
}

/// core の変換の出力から、総数の外のスレッドが戻る行だけを除く変換の口。仮引数は変えず、印は偽にする。
fn translate_without_the_return(
    validated: &ValidatedCompute,
    bounds_checks: bool,
) -> Result<__BackendThreadBoundedCudaC, &'static str> {
    let kernel = translate_to_cuda_c(validated, bounds_checks)?;
    let (removed, kept): (Vec<&str>, Vec<&str>) = kernel
        .source
        .lines()
        .partition(|line| line.starts_with("  if (") && line.ends_with(" >= g2) return;"));
    if removed.len() != 1 {
        return Err("the return of the threads outside is not one line");
    }
    Ok(__BackendThreadBoundedCudaC {
        source: kept.join("\n") + "\n",
        skips_threads_outside: false,
        ..kernel
    })
}

/// 余分に走るスレッドの数と時間を 1 行で出す。`inside` は `TIMED` の総数、`rounded` は切り上げた総数、`no_return` は切り上げた総数を
/// 戻る行の無いカーネルで走らせた時間の、`TIMED_RUNS` 回の最小。照らすのは、書いた語と、戻る行の無いカーネルが `TIMED` の総数を断ることで、
/// 時間は照らさない。
#[test]
#[ignore = "requires a CUDA device"]
fn the_extra_threads_and_the_launch_times_are_printed() {
    within(|| {
        let mut d = device();
        let rounded = Numbering {
            threads: TIMED.launched(),
            ..TIMED
        };
        let mut lines = Vec::new();
        for (label, case, translator) in [
            ("inside", TIMED, translate_to_cuda_c as WgslToCudaC),
            ("rounded", rounded, translate_to_cuda_c),
            ("no_return", rounded, translate_without_the_return),
        ] {
            d.wgsl_translator = Some(translator);
            let (pipeline, data) = case.prepare(&d);
            // 倍数でない総数は、戻る行のあるカーネルだけが受ける。測るパイプラインを取り違えていれば、ここで分かる。
            let mut encoder = d.create_encoder();
            let recorded = d.dispatch_threads_ex(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &data, 0)],
                &[],
                TIMED.threads,
                TIMED.block,
                &[],
            );
            if label == "no_return" {
                assert!(
                    matches!(recorded, Err(ContractError::Unsupported { .. })),
                    "{recorded:?}"
                );
            } else {
                assert_eq!(recorded, Ok(()), "{label}");
            }
            drop(encoder);
            timed_launch(&d, case, &pipeline, &data);
            let times = (0..TIMED_RUNS)
                .map(|_| timed_launch(&d, case, &pipeline, &data))
                .reduce(LaunchTimes::min)
                .expect("times");
            let launches = TIMED_RUNS.checked_add(1).expect("launches");
            assert!(
                read_words(&d, &data) == case.expected(launches),
                "{label}: unexpected words"
            );
            lines.push((label, times));
        }
        println!("{}", times_line(TIMED, TIMED_RUNS, &lines));
    });
}

/// グループの数をバッファから読む dispatch でも、変換したカーネルの全スレッドが自分の番号の語に 1 回ずつ書く。
/// 総数の軸が入れ替われば、どれかの軸の総数が小さくなり、書かないスレッドが出る。
#[test]
#[ignore = "requires a CUDA device"]
fn an_indirect_dispatch_runs_every_thread_of_a_translated_kernel() {
    within(|| {
        let mut d = device();
        d.wgsl_translator = Some(translate_to_cuda_c);
        let (pipeline, buffer) = WHOLE.prepare(&d);
        let groups = d
            .allocate(12, BufferUsage::INDIRECT | BufferUsage::UPLOAD)
            .expect("indirect buffer");
        let bytes: Vec<u8> = WHOLE_GROUPS.iter().flat_map(|v| v.to_le_bytes()).collect();
        d.upload(&groups, 0, &bytes).expect("upload");
        let mut encoder = d.create_encoder();
        d.dispatch_indirect_ex(
            &mut encoder,
            &pipeline,
            &[Binding::new(0, &buffer, 0)],
            &[],
            &groups,
            0,
            WHOLE.block,
            &[],
        )
        .expect("record");
        d.submit(encoder, &[]).expect("submit");
        assert_eq!(read_words(&d, &buffer), WHOLE.expected(1));
    });
}

/// cluster の大きさを付けた起動でも、変換したカーネルの全スレッドが自分の番号の語に 1 回ずつ書く。
/// cluster を受けない device では、鍵を載せて断られて記録が増えないことだけを照らす。
#[test]
#[ignore = "requires a CUDA device"]
fn a_cluster_launch_runs_every_thread_of_a_translated_kernel() {
    within(|| {
        let mut d = device();
        d.wgsl_translator = Some(translate_to_cuda_c);
        let (pipeline, buffer) = WHOLE.prepare(&d);
        let mut encoder = d.create_encoder();
        let id = encoder.__backend_id();
        let recorded = d.dispatch_with_attributes(
            &mut encoder,
            &pipeline,
            &[Binding::new(0, &buffer, 0)],
            &[],
            WHOLE_GROUPS,
            WHOLE.block,
            &[],
            &LaunchAttributes::new().with_cluster_size([2, 1, 1]),
        );
        let kinds = d.compute_extension_values().launch_attribute_kinds();
        if !kinds.contains(LaunchAttributeKind::ClusterSize) {
            assert_eq!(
                recorded,
                Err(ContractError::CapabilityInsufficient {
                    feature: WORKGROUP_CLUSTER,
                    required: CapabilityLevel::S1,
                    actual: d.query(WORKGROUP_CLUSTER),
                })
            );
            assert_eq!(recorded_grids(&d, id), []);
            println!("cluster launches are refused on this device; no output values were checked");
            return;
        }
        recorded.expect("record");
        d.submit(encoder, &[]).expect("submit");
        assert_eq!(read_words(&d, &buffer), WHOLE.expected(1));
    });
}

/// 番号の試験の表は、名前どおりの軸に余りを持つ。起動する範囲・グループの数は字の値と合い、印の無いカーネルでは倍数の総数だけが通る。
/// device に触らない。
#[test]
fn the_numbering_cases_have_the_named_remainders() {
    let axes = |case: Numbering| -> [bool; 3] {
        std::array::from_fn(|axis| case.launched()[axis] != case.threads[axis])
    };
    assert_eq!(
        (WHOLE.groups(), WHOLE.launched()),
        (WHOLE_GROUPS, [8, 6, 15])
    );
    assert_eq!(axes(WHOLE), [false; 3]);
    assert_eq!(
        ONE_AXIS.map(Numbering::launched),
        [[8, 6, 9], [12, 6, 9], [12, 6, 9]]
    );
    assert_eq!(
        ONE_AXIS.map(axes),
        [
            [true, false, false],
            [false, true, false],
            [false, false, true]
        ]
    );
    assert_eq!(EVERY_AXIS.launched(), [12, 6, 9]);
    assert_eq!(axes(EVERY_AXIS), [true; 3]);
    assert_eq!(WITHIN_ONE_GROUP.map(Numbering::groups), [[1; 3]; 2]);
    let accepted = |case: Numbering| {
        compute_extension::check_partial_groups(case.threads, case.block, false).is_ok()
    };
    assert!(accepted(WHOLE));
    for case in remainders() {
        assert!(!accepted(case), "{case:?}");
    }
}

/// 起動するスレッドはそれぞれ別の語を持ち、書いた後の語は全部違う。番号は 8 ビットに収まる。総数の外の語は初めのまま残る。
/// WGSL の掛け数は、総数ではなく切り上げた大きさ。
/// device に触らない。
#[test]
fn every_launched_thread_has_its_own_word() {
    let stored = "data[id.x + 12u * (id.y + 6u * id.z)] += 0x1000000u + id.x + id.y * 0x100u";
    assert!(EVERY_AXIS.wgsl().contains(stored));
    for case in remainders().into_iter().chain([WHOLE]) {
        let [x, y, z] = case.launched();
        assert!([x, y, z].iter().all(|n| *n <= 0x100), "{case:?}");
        let threads = case.launched_threads();
        for (at, (group, local)) in threads.iter().enumerate() {
            let [i, j, k] = case.number(*group, *local);
            let word = i + x * (j + y * k);
            assert_eq!(usize::try_from(word), Ok(at), "{case:?}");
        }
        let all_run = case.words_when(1, |_, _| true);
        assert_eq!(all_run.len(), threads.len() + 1);
        let distinct: BTreeSet<u32> = all_run.iter().copied().collect();
        assert_eq!(distinct.len(), all_run.len(), "{case:?}");
        let written = case.expected(1);
        let changed = case
            .initial()
            .iter()
            .zip(&written)
            .filter(|(before, after)| before != after)
            .count();
        let inside: u32 = case.threads.iter().product();
        assert_eq!(Ok(changed), usize::try_from(inside), "{case:?}");
        let kept = written.iter().filter(|w| **w == OUTSIDE).count();
        assert_eq!(kept, threads.len() - changed, "{case:?}");
        assert_eq!(written.last(), Some(&SENTINEL));
    }
}

/// 戻る条件を取り違えたカーネルの語は、期待の語と食い違う。軸の入れ替え・1 軸の抜け・`>=` と `>` の取り違えを、総数の表で計算する。
/// 全部の軸に余りのある総数では、どの取り違えも食い違う。1 軸だけの総数では、総数の入れ替えと、その軸の `>` と抜けが食い違う。
/// device に触らない。
#[test]
fn a_wrong_return_condition_changes_the_expected_words() {
    const AXES: [usize; 3] = [0, 1, 2];
    const SWAPPED: [[usize; 3]; 5] = [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
    let pick = |values: [u32; 3], order: [usize; 3]| order.map(|axis| values[axis]);
    // 正しい条件は、計算の上でも期待の語になる。
    for case in remainders().into_iter().chain([WHOLE]) {
        let right = case.words_when(1, |group, local| {
            let id = case.number(group, local);
            !AXES.iter().any(|&a| id[a] >= case.threads[a])
        });
        assert_eq!(right, case.expected(1), "{case:?}");
    }
    let differs = |case: Numbering, returns: &dyn Fn([u32; 3], [u32; 3]) -> bool| {
        case.words_when(1, |group, local| !returns(group, local)) != case.expected(1)
    };
    // 総数の軸の入れ替え。
    for case in ONE_AXIS.into_iter().chain([EVERY_AXIS, WHOLE]) {
        for order in SWAPPED {
            let totals = pick(case.threads, order);
            let returns = |group, local| {
                let id = case.number(group, local);
                AXES.iter().any(|&a| id[a] >= totals[a])
            };
            assert!(differs(case, &returns), "{case:?} totals {order:?}");
        }
    }
    // グループの番号・1 グループの大きさ・グループの中の番号の、軸の入れ替え。
    for order in SWAPPED {
        let case = EVERY_AXIS;
        for part in AXES {
            let returns = |group: [u32; 3], local: [u32; 3]| {
                let mut parts = [group, case.block, local];
                parts[part] = pick(parts[part], order);
                let [group, block, local] = parts;
                AXES.iter()
                    .any(|&a| group[a] * block[a] + local[a] >= case.threads[a])
            };
            assert!(differs(case, &returns), "part {part} {order:?}");
        }
    }
    // 1 軸の `>=` が `>` になる、または 1 軸を見ない。その軸に余りがあれば食い違う。
    for axis in AXES {
        for case in [
            ONE_AXIS[axis],
            EVERY_AXIS,
            WITHIN_ONE_GROUP[0],
            WITHIN_ONE_GROUP[1],
        ] {
            let loose = |group, local| {
                let id = case.number(group, local);
                AXES.iter()
                    .any(|&a| id[a] > case.threads[a] || (a != axis && id[a] == case.threads[a]))
            };
            assert!(differs(case, &loose), "{case:?} > on {axis}");
            let blind = |group, local| {
                let id = case.number(group, local);
                AXES.iter().any(|&a| a != axis && id[a] >= case.threads[a])
            };
            assert!(differs(case, &blind), "{case:?} without {axis}");
        }
    }
}

/// 余分の数は、倍数の総数では 0、余りがあれば切り上げた積との差。`u64` に収まらない積でも正しい。番号の試験の表では、総数の外の語の数と合う。
/// device に触らない。
#[test]
fn the_extra_threads_are_the_launched_ones_outside_the_grid() {
    const MAX: u32 = u32::MAX;
    for (threads, block, expected) in [
        ([8, 6, 15], [4, 2, 3], 0),
        ([MAX; 3], [1; 3], 0),
        ([MAX; 3], [MAX; 3], 0),
        ([5, 6, 9], [4, 2, 3], 162),
        ([12, 5, 9], [4, 2, 3], 108),
        ([12, 6, 7], [4, 2, 3], 144),
        ([9, 5, 7], [4, 2, 3], 333),
        ([1, 1, 1], [4, 2, 3], 23),
        ([MAX, 1, 1], [2, 1, 1], 1),
        ([MAX; 3], [2; 3], 55_340_232_208_243_752_961),
        ([1; 3], [MAX; 3], 79_228_162_458_924_105_385_300_197_374),
    ] {
        let extra = extra_threads(threads, block);
        assert_eq!(extra, expected, "{threads:?} {block:?}");
    }
    for case in remainders().into_iter().chain([WHOLE, TIMED]) {
        let kept = case.initial().iter().filter(|w| **w == OUTSIDE).count();
        let extra = extra_threads(case.threads, case.block);
        assert_eq!(u128::try_from(kept), Ok(extra), "{case:?}");
    }
}

/// 時間の行は、余分の数と、渡した順の時間を 1 行に持つ。GPU の時間は、取れた回があればその最小、無ければ `unavailable`。device に触らない。
#[test]
fn the_times_are_written_on_one_line() {
    let times = |launch, done, gpu: Option<u64>| LaunchTimes {
        launch: Duration::from_micros(launch),
        done: Duration::from_micros(done),
        gpu: gpu.map(Duration::from_nanos),
    };
    let fast = times(9, 30, Some(2500)).min(times(7, 40, None));
    let missing = times(1, 2, None).min(times(3, 1, None));
    assert_eq!(
        times_line(EVERY_AXIS, 2, &[("a", fast), ("b", missing)]),
        concat!(
            "threads=[9, 5, 7] block=[4, 2, 3] extra_threads=333 runs=2",
            " a_launch_us=7.000 a_done_us=30.000 a_gpu_us=2.500",
            " b_launch_us=1.000 b_done_us=1.000 b_gpu_us=unavailable"
        )
    );
}

/// 戻る行を除く変換の口は、core の変換の出力の 1 行だけを除き、印を持たない。device に触らない。
#[test]
fn only_the_return_is_removed_for_the_timed_kernel() {
    let translated = |translator: WgslToCudaC| {
        translate_wgsl(
            Some(translator),
            &TIMED.wgsl(),
            "k",
            &WgslOptions::new(),
            &BindingLayout::new(vec![0]),
            &[],
            &LimitCaps(Some(1024)),
        )
        .map(|(t, _)| t)
        .expect("translation")
    };
    let with = translated(translate_to_cuda_c);
    let without = translated(translate_without_the_return);
    assert!(!without.facts.skips_threads_outside);
    assert_eq!(without.function, with.function);
    let removed = concat!(
        "  if ((unsigned long long)blockIdx.x * blockDim.x + threadIdx.x >= g0",
        " || (unsigned long long)blockIdx.y * blockDim.y + threadIdx.y >= g1",
        " || (unsigned long long)blockIdx.z * blockDim.z + threadIdx.z >= g2) return;\n"
    );
    assert_eq!(with.cuda_c.matches(removed).count(), 1);
    assert_eq!(without.cuda_c, with.cuda_c.replace(removed, ""));
}

/// 上の試験の WGSL は、検証と CUDA C への変換を通り、総数の外のスレッドが戻る印を持つ。device に触らない。
#[test]
fn the_counting_wgsl_sources_are_translated() {
    let mut sources: Vec<String> = THREAD_GRIDS
        .iter()
        .map(|(grid, group)| counting_wgsl(*grid, *group))
        .collect();
    sources.extend(remainders().into_iter().chain([WHOLE]).map(Numbering::wgsl));
    for source in sources {
        let translated = translate_wgsl(
            Some(translate_to_cuda_c),
            &source,
            "k",
            &WgslOptions::new(),
            &BindingLayout::new(vec![0]),
            &[],
            &LimitCaps(Some(1024)),
        );
        let marked = translated.map(|(t, _)| t.facts.skips_threads_outside);
        assert_eq!(marked, Ok(true), "{source}");
    }
}
