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

// TASK-2064
/// 静的な量が既定の上限ちょうどのカーネルは走り、4 バイト超えるカーネルは、宣言が無くても 0 バイトの宣言でも記録の前に断られる。
/// 超えるカーネルの作成を driver が断る device では、記録まで進まないことを出力の 1 行に出す。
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

/// 番号の試験のグループの数と 1 グループの大きさ。軸ごとの値も、総数（8・6・15）も、どの 2 つも違う。
const NUMBERED_GROUPS: [u32; 3] = [2, 3, 5];
const NUMBERED_BLOCK: [u32; 3] = [4, 2, 3];
const NUMBERED_THREADS: [u32; 3] = [8, 6, 15];

/// 各スレッドが、通し番号の語に、1 を 24 ビット上げた値と自分の x・y・z の番号（8 ビットずつ）を足す WGSL。
fn numbering_wgsl() -> String {
    let [x, y, _] = NUMBERED_THREADS;
    let [bx, by, bz] = NUMBERED_BLOCK;
    let (_, len) = thread_words(NUMBERED_THREADS);
    format!(
        "@group(0) @binding(0) var<storage, read_write> data: array<u32>;\n\
        @compute @workgroup_size({bx}, {by}, {bz}) fn k(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
        let i = id.x + {x}u * (id.y + {y}u * id.z);\n\
        if (i < {len}u) {{ data[i] += 0x1000000u + id.x + id.y * 0x100u + id.z * 0x10000u; }}\n\
        }}"
    )
}

/// `numbering_wgsl` の全スレッドが 1 回ずつ書いた後の語。末尾は番兵。
fn numbered_words() -> Vec<u32> {
    let [x, y, z] = NUMBERED_THREADS;
    let mut expected = Vec::new();
    for k in 0..z {
        for j in 0..y {
            for i in 0..x {
                expected.push(0x0100_0000 + i + j * 0x100 + k * 0x1_0000);
            }
        }
    }
    expected.push(SENTINEL);
    expected
}

/// core の変換を通した `numbering_wgsl` のパイプラインと、その出力のバッファ。
fn numbering_pipeline(d: &CudaDevice) -> (PipelineHandle, BufferHandle) {
    let source = numbering_wgsl();
    let input = PipelineInput::Wgsl {
        source: &source,
        entry_point: "k",
    };
    let pipeline = d
        .create_pipeline(input, &BindingLayout::new(vec![0]))
        .expect("pipeline");
    (pipeline, counters(d, thread_words(NUMBERED_THREADS).0))
}

/// グループの数をバッファから読む dispatch でも、変換したカーネルの全スレッドが自分の番号の語に 1 回ずつ書く。
/// 総数の軸が入れ替われば、どれかの軸の総数が小さくなり、書かないスレッドが出る。
#[test]
#[ignore = "requires a CUDA device"]
fn an_indirect_dispatch_runs_every_thread_of_a_translated_kernel() {
    within(|| {
        let mut d = device();
        d.wgsl_translator = Some(translate_to_cuda_c);
        let (pipeline, buffer) = numbering_pipeline(&d);
        let groups = d
            .allocate(12, BufferUsage::INDIRECT | BufferUsage::UPLOAD)
            .expect("indirect buffer");
        let bytes: Vec<u8> = NUMBERED_GROUPS
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        d.upload(&groups, 0, &bytes).expect("upload");
        let mut encoder = d.create_encoder();
        d.dispatch_indirect_ex(
            &mut encoder,
            &pipeline,
            &[Binding::new(0, &buffer, 0)],
            &[],
            &groups,
            0,
            NUMBERED_BLOCK,
            &[],
        )
        .expect("record");
        d.submit(encoder, &[]).expect("submit");
        assert_eq!(read_words(&d, &buffer), numbered_words());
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
        let (pipeline, buffer) = numbering_pipeline(&d);
        let mut encoder = d.create_encoder();
        let id = encoder.__backend_id();
        let recorded = d.dispatch_with_attributes(
            &mut encoder,
            &pipeline,
            &[Binding::new(0, &buffer, 0)],
            &[],
            NUMBERED_GROUPS,
            NUMBERED_BLOCK,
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
        assert_eq!(read_words(&d, &buffer), numbered_words());
    });
}

/// 番号の試験の総数は、グループの数と大きさの積で、期待の語は全部違う。device に触らない。
#[test]
fn the_numbered_words_cover_every_thread_once() {
    assert_eq!(
        thread_totals(
            LaunchGrid::Direct(NUMBERED_GROUPS),
            NUMBERED_GROUPS,
            NUMBERED_BLOCK
        ),
        Ok(NUMBERED_THREADS.map(u64::from))
    );
    let words = numbered_words();
    assert_eq!(words.len(), 8 * 6 * 15 + 1);
    let distinct: BTreeSet<u32> = words.iter().copied().collect();
    assert_eq!(distinct.len(), words.len());
}

/// 上の試験の WGSL は、検証と CUDA C への変換を通り、総数の外のスレッドが戻る印を持つ。device に触らない。
#[test]
fn the_counting_wgsl_sources_are_translated() {
    let mut sources: Vec<String> = THREAD_GRIDS
        .iter()
        .map(|(grid, group)| counting_wgsl(*grid, *group))
        .collect();
    sources.push(numbering_wgsl());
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
