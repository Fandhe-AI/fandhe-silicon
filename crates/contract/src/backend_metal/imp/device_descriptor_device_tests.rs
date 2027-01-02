//! device の記述子の申告・承諾・記録・メモリのヒントの、Metal の device に触る試験（TASK-1423 のポインタ）。どの試験も ignore 属性付き。

use super::transient_heap::REGION_BYTES;
use super::*;
use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::device_descriptor::{MemoryHints, RequiredLimitValue, Trace};
use fandhe_silicon_core::execution::Binding;
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_SHADER_F16, FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
};
use fandhe_silicon_core::limit_value::LimitValue;
use fandhe_silicon_core::memory::PAGEABLE_DEVICE_MEMORY;
use fandhe_silicon_core::value_key::LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X;
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const MSL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void seven(device uint* out [[buffer(0)]]) { out[0] = 7; }\n";

/// 完了と読み戻しを待つ上限。
const LIMIT: Duration = Duration::from_secs(10);

fn compute_request(ownership: DeviceOwnership) -> DeviceRequest {
    DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership,
    }
}

fn requested(ownership: DeviceOwnership, descriptor: &DeviceDescriptor) -> Box<dyn Device> {
    let request = compute_request(ownership);
    MetalDeviceProvider::request_with_descriptor(request, descriptor).expect("request")
}

fn refused(ownership: DeviceOwnership, descriptor: &DeviceDescriptor) -> ContractError {
    let request = compute_request(ownership);
    let Err(e) = MetalDeviceProvider::request_with_descriptor(request, descriptor) else {
        panic!("the request must be refused");
    };
    e
}

/// 共有の表を使わずに作り、表の件数を読める具体型で受ける。
fn concrete(profile: Profile, experimental: ExperimentalFeatures) -> MetalDevice {
    let mut descriptor = DeviceDescriptor::default();
    descriptor.experimental_features = experimental;
    built(profile, &descriptor)
}

/// ヒントだけを指定した、共有しない device。
fn with_hints(hints: MemoryHints) -> MetalDevice {
    let mut descriptor = DeviceDescriptor::default();
    descriptor.memory_hints = hints;
    built(Profile::ComputeOnly, &descriptor)
}

fn built(profile: Profile, descriptor: &DeviceDescriptor) -> MetalDevice {
    let request = DeviceRequest {
        backend: BackendKind::Metal,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    };
    let built = request_build(
        request,
        Faults::default(),
        false,
        MemoryBudgetThresholds::default(),
        ShaderLogOptions::default(),
        descriptor,
    );
    match built.expect("request_build") {
        Built::Fresh(d) => *d,
        Built::Shared(_) => panic!("ProductIndependent is never shared"),
    }
}

fn require(feature: FeatureId, required: CapabilityLevel) -> Requirement {
    Requirement { feature, required }
}

/// cargo の出力先の中の、この試験だけのディレクトリ。
fn trace_dir(name: &str) -> PathBuf {
    let exe = std::env::current_exe().expect("current_exe");
    let dir = exe.parent().expect("parent").join(format!(
        "metal-device-descriptor-{name}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create_dir_all");
    dir
}

fn files(dir: &Path) -> BTreeSet<PathBuf> {
    std::fs::read_dir(dir)
        .expect("read_dir")
        .map(|entry| entry.expect("entry").path())
        .collect()
}

/// `before` の後に増えた 1 つのファイル。
fn only_new_file(dir: &Path, before: &BTreeSet<PathBuf>) -> PathBuf {
    let new: Vec<PathBuf> = files(dir).difference(before).cloned().collect();
    assert_eq!(new.len(), 1, "{new:?}");
    new[0].clone()
}

fn lines(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).expect("read");
    text.lines().map(str::to_owned).collect()
}

fn usage() -> BufferUsage {
    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
}

/// 確保して `value` を書く。
fn written(d: &dyn Device, value: u32) -> BufferHandle {
    let handle = d.memory().allocate(4, usage()).expect("allocate");
    d.memory()
        .upload(&handle, 0, &value.to_le_bytes())
        .expect("upload");
    handle
}

fn read_word(memory: &dyn MemoryOps, handle: &BufferHandle) -> u32 {
    let bytes = read_all(memory, handle);
    u32::from_le_bytes(bytes.try_into().expect("4 bytes"))
}

fn read_all(memory: &dyn MemoryOps, handle: &BufferHandle) -> Vec<u8> {
    let (sender, receiver) = mpsc::channel();
    memory.download_async(
        handle,
        0,
        handle.size(),
        Box::new(move |result| {
            let _ = sender.send(result);
        }),
    );
    let bytes = receiver.recv_timeout(LIMIT).expect("callback must run");
    bytes.expect("download")
}

fn wait(queue: &dyn CommandQueue, token: SubmitToken) {
    let started = Instant::now();
    loop {
        match queue.poll(token) {
            CompletionState::Pending => {}
            state => {
                assert_eq!(state, CompletionState::Complete);
                return;
            }
        }
        assert!(started.elapsed() < LIMIT, "the submission did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// 完了を待ち、その投入の分の解放の回収まで済ませる。
///
/// `poll` は回収してから状態を見るので、最初に `Complete` を返した呼び出しでは回収が済んでいないことがある。
fn settle(d: &MetalDevice, token: SubmitToken) {
    wait(d, token);
    assert_eq!(d.poll(token), CompletionState::Complete);
}

fn seven() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: MSL,
        entry_point: "seven",
    }
}

/// `seven` を 1 グループ記録して投入する。
fn run_seven(queue: &dyn CommandQueue, pipeline: &PipelineHandle, out: &BufferHandle) {
    let mut encoder = queue.create_encoder();
    let bindings = [Binding::new(0, out, 0)];
    queue
        .dispatch_ex(
            &mut encoder,
            pipeline,
            &bindings,
            &[],
            [1, 1, 1],
            [1, 1, 1],
            &[],
        )
        .expect("dispatch_ex");
    wait(queue, queue.submit(encoder, &[]).expect("submit"));
}

/// 足りない機能の申告では device が返らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_unmet_feature_claim_returns_no_device() {
    let mut descriptor = DeviceDescriptor::default();
    descriptor.required_features.push(require(
        FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        CapabilityLevel::S1,
    ));
    assert_eq!(
        refused(DeviceOwnership::ProductIndependent, &descriptor),
        ContractError::CapabilityInsufficient {
            feature: FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
            required: CapabilityLevel::S1,
            actual: CapabilityLevel::Unsupported,
        }
    );
}

/// device の値を 1 超える上限の申告では device が返らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_limit_claim_above_the_device_value_returns_no_device() {
    let plain = requested(
        DeviceOwnership::ProductIndependent,
        &DeviceDescriptor::default(),
    );
    let query = plain.query_value(LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X);
    let Some(LimitValue::Integer(a)) = query.value() else {
        panic!("an integer limit: {query:?}");
    };
    let above = a.checked_add(1).expect("a + 1");
    let mut descriptor = DeviceDescriptor::default();
    descriptor.required_limits.push((
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
        RequiredLimitValue::Integer(above),
    ));
    assert_eq!(
        refused(DeviceOwnership::ProductIndependent, &descriptor),
        ContractError::LimitInsufficient {
            limit: LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
            required: above,
            actual: Some(a),
        }
    );
}

/// 満たす申告は、問合せの値も `limits()` の値も変えない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_met_claim_changes_neither_the_query_nor_the_limits() {
    let plain = requested(
        DeviceOwnership::ProductIndependent,
        &DeviceDescriptor::default(),
    );
    let query = plain.query_value(LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X);
    let Some(LimitValue::Integer(a)) = query.value() else {
        panic!("an integer limit: {query:?}");
    };
    let mut descriptor = DeviceDescriptor::default();
    descriptor.required_features.push(require(
        FEATURE_MAPPABLE_PRIMARY_BUFFERS,
        CapabilityLevel::S2,
    ));
    descriptor.required_limits.push((
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
        RequiredLimitValue::Integer(a),
    ));
    let claimed = requested(DeviceOwnership::ProductIndependent, &descriptor);
    assert_eq!(claimed.limits(), plain.limits());
    for feature in [FEATURE_MAPPABLE_PRIMARY_BUFFERS, FEATURE_SHADER_F16] {
        assert_eq!(claimed.query_ex(feature), plain.query_ex(feature));
    }
    assert_eq!(
        claimed.query_value(LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X),
        query
    );
}

/// `pageable_device_memory` を指定した要求では device が返らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_pageable_memory_claim_returns_no_device() {
    let mut descriptor = DeviceDescriptor::default();
    descriptor.pageable_device_memory = true;
    assert_eq!(
        refused(DeviceOwnership::ProductIndependent, &descriptor),
        ContractError::CapabilityInsufficient {
            feature: PAGEABLE_DEVICE_MEMORY,
            required: CapabilityLevel::S2,
            actual: CapabilityLevel::Unsupported,
        }
    );
}

/// `Shared` の要求を断っても、同じスレッドで共有している device は使え、次の要求も同じ device を受け取る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_refused_shared_request_leaves_the_shared_device_usable() {
    let a = requested(DeviceOwnership::Shared, &DeviceDescriptor::default());
    let kept = written(a.as_ref(), 11);

    let mut feature = DeviceDescriptor::default();
    feature.required_features.push(require(
        FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        CapabilityLevel::S1,
    ));
    let mut limit = DeviceDescriptor::default();
    limit.required_limits.push((
        LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X,
        RequiredLimitValue::Integer(u64::MAX),
    ));
    let mut pageable = DeviceDescriptor::default();
    pageable.pageable_device_memory = true;
    let mut trace = DeviceDescriptor::default();
    trace.trace = Trace::Directory(trace_dir("shared-refused").join("absent"));

    let e = refused(DeviceOwnership::Shared, &feature);
    assert!(
        matches!(e, ContractError::CapabilityInsufficient { .. }),
        "{e:?}"
    );
    let e = refused(DeviceOwnership::Shared, &limit);
    assert!(
        matches!(e, ContractError::LimitInsufficient { .. }),
        "{e:?}"
    );
    let e = refused(DeviceOwnership::Shared, &pageable);
    assert!(
        matches!(e, ContractError::CapabilityInsufficient { .. }),
        "{e:?}"
    );
    let e = refused(DeviceOwnership::Shared, &trace);
    assert!(matches!(e, ContractError::DeviceUnavailable(_)), "{e:?}");

    assert_eq!(read_word(a.memory(), &kept), 11);
    let fresh = written(a.as_ref(), 22);
    assert_eq!(read_word(a.memory(), &fresh), 22);
    let b = requested(DeviceOwnership::Shared, &DeviceDescriptor::default());
    assert_eq!(b.generation(), a.generation());
}

/// 承諾の無い device は、実験機能を宣言したパイプラインを作らず、表を変えない。宣言しなければ作れる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_experimental_declaration_without_consent_makes_no_pipeline() {
    let d = concrete(Profile::ComputeOnly, ExperimentalFeatures::disabled());
    let tables = || {
        let pipelines = d.lock_pipelines();
        (
            pipelines.map.len(),
            pipelines.next_id.load(Ordering::SeqCst),
        )
    };
    let layout = BindingLayout::new(vec![0]);
    let before = tables();
    let declared = [require(
        FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        CapabilityLevel::S2,
    )];
    let result = d.create_pipeline_with_requirements(seven(), &layout, &declared);
    assert!(
        matches!(result, Err(ContractError::InvalidArgument(_))),
        "{result:?}"
    );
    assert_eq!(tables(), before);
    d.create_pipeline(seven(), &layout)
        .expect("create_pipeline");
}

/// 承諾のある device は、能力の問合せが満たすときだけ、実験機能を宣言したパイプラインを作る。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_experimental_declaration_with_consent_follows_the_capability() {
    let d = concrete(Profile::ComputeOnly, ExperimentalFeatures::enabled());
    let layout = BindingLayout::new(vec![0]);
    let declared = [require(
        FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        CapabilityLevel::S2,
    )];
    let actual = d.query(FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX);
    let count = d.lock_pipelines().map.len();
    let result = d.create_pipeline_with_requirements(seven(), &layout, &declared);
    if satisfies(actual, CapabilityLevel::S2) {
        let pipeline = result.expect("create_pipeline_with_requirements");
        assert_eq!(pipeline.__backend_requirements(), declared.as_slice());
        let out = d.allocate(4, usage()).expect("allocate");
        d.upload(&out, 0, &[0; 4]).expect("upload");
        run_seven(&d, &pipeline, &out);
        assert_eq!(read_word(&d, &out), 7);
    } else {
        assert_eq!(
            result.err(),
            Some(ContractError::CapabilityInsufficient {
                feature: FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
                required: CapabilityLevel::S2,
                actual,
            })
        );
        assert_eq!(d.lock_pipelines().map.len(), count);
    }
}

#[cfg(feature = "graphics")]
const RENDER_MSL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 plain_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
        constant float4& scale [[buffer(1)]]) {\n\
        return points[id] * scale;\n\
    }\n\
    fragment float4 flat_fragment() { return float4(1.0); }\n";

/// 描画の要求つきの 2 つの口を、同じ宣言で呼ぶ。
#[cfg(feature = "graphics")]
fn both_render(
    d: &MetalDevice,
    declared: &[Requirement],
) -> [Result<PipelineHandle, ContractError>; 2] {
    let msl = |entry_point| PipelineInput::Msl {
        source: RENDER_MSL,
        entry_point,
    };
    let layout = BindingLayout::new(vec![0, 1]);
    [
        d.create_render_pipeline_with_requirements(
            msl("plain_vertex"),
            msl("flat_fragment"),
            &layout,
            declared,
        ),
        d.create_render_pipeline_with_depth_and_requirements(
            msl("plain_vertex"),
            msl("flat_fragment"),
            &layout,
            DepthFormat::Depth32Float,
            declared,
        ),
    ]
}

/// 描画の要求つきの 2 つの口も、承諾の有無と能力の問合せで分かれる。
#[cfg(feature = "graphics")]
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_render_pipeline_declaration_follows_the_consent() {
    let tables = |d: &MetalDevice| {
        let pipelines = d.lock_pipelines();
        (
            pipelines.render.len(),
            pipelines.next_id.load(Ordering::SeqCst),
        )
    };
    let declared = [require(
        FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
        CapabilityLevel::S2,
    )];

    let d = concrete(Profile::Graphics, ExperimentalFeatures::disabled());
    let before = tables(&d);
    for result in both_render(&d, &declared) {
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{result:?}"
        );
    }
    assert_eq!(tables(&d), before);

    let d = concrete(Profile::Graphics, ExperimentalFeatures::enabled());
    let actual = d.query(FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX);
    let before = tables(&d);
    let results = both_render(&d, &declared);
    if satisfies(actual, CapabilityLevel::S2) {
        for result in results {
            let pipeline = result.expect("create_render_pipeline");
            assert_eq!(pipeline.__backend_requirements(), declared.as_slice());
        }
        assert_eq!(tables(&d).0, before.0 + 2);
    } else {
        for result in results {
            assert_eq!(
                result.err(),
                Some(ContractError::CapabilityInsufficient {
                    feature: FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX,
                    required: CapabilityLevel::S2,
                    actual,
                })
            );
        }
        assert_eq!(tables(&d), before);
    }
}

/// 記録を頼んだ device は、行った操作を 1 行ずつ、行った順に書く。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_recording_holds_one_line_per_operation() {
    let dir = trace_dir("lines");
    let before = files(&dir);
    let mut descriptor = DeviceDescriptor::default();
    descriptor.trace = Trace::Directory(dir.clone());
    let d = requested(DeviceOwnership::ProductIndependent, &descriptor);
    assert_eq!(d.trace_status(), TraceStatus::Recording);
    let file = only_new_file(&dir, &before);
    assert_eq!(lines(&file)[0], "fandhe-silicon-trace 1");

    let layout = BindingLayout::new(vec![0]);
    let compute = d.compute().expect("compute");
    let pipeline = compute
        .create_pipeline(seven(), &layout)
        .expect("create_pipeline");
    let start = lines(&file).len();
    let out = written(d.as_ref(), 0);
    run_seven(d.queue(), &pipeline, &out);

    let added = lines(&file).split_off(start);
    let heads: Vec<String> = added
        .iter()
        .map(|line| line.split(' ').take(2).collect::<Vec<_>>().join(" "))
        .collect();
    let mut ordered = heads.iter();
    for expected in [
        "memory.allocate ok",
        "memory.upload ok",
        "queue.dispatch_ex ok",
        "queue.submit ok",
    ] {
        let count = heads.iter().filter(|head| *head == expected).count();
        assert_eq!(count, 1, "{expected}: {added:?}");
        assert!(
            ordered.any(|head| head == expected),
            "{expected}: {added:?}"
        );
    }
}

/// 記録を始められない記録先では device が返らず、無いディレクトリは作らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_recording_that_cannot_begin_returns_no_device() {
    let dir = trace_dir("cannot-begin");
    let absent = dir.join("absent");
    let file = dir.join("file");
    std::fs::write(&file, b"").expect("write");
    for path in [absent.clone(), file] {
        let mut descriptor = DeviceDescriptor::default();
        descriptor.trace = Trace::Directory(path);
        let e = refused(DeviceOwnership::ProductIndependent, &descriptor);
        assert!(matches!(e, ContractError::DeviceUnavailable(_)), "{e:?}");
    }
    assert!(!absent.exists());
}

/// `dir` の直下の記録のファイル（名前が `fandhe-silicon-trace-` で始まる物）。
fn trace_files(dir: &Path) -> BTreeSet<PathBuf> {
    let mut found = files(dir);
    found.retain(|path| {
        let name = path.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with("fandhe-silicon-trace-"))
    });
    found
}

/// 記録の指定が無ければ、どちらの口の device も記録せず、作業ディレクトリに記録のファイルを作らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn no_trace_setting_makes_no_file() {
    // 指定が無いと記録先が無いので、相対パスの書き先になる作業ディレクトリを照らす。
    let dir = std::env::current_dir().expect("current_dir");
    let before = trace_files(&dir);
    let described = requested(
        DeviceOwnership::ProductIndependent,
        &DeviceDescriptor::default(),
    );
    let plain = MetalDeviceProvider::request(compute_request(DeviceOwnership::ProductIndependent))
        .expect("request");
    for d in [described, plain] {
        assert_eq!(d.trace_status(), TraceStatus::NotRecording);
        d.memory().allocate(4, usage()).expect("allocate");
    }
    assert_eq!(trace_files(&dir), before);
}

/// 申告で断った要求は、記録先を渡していてもファイルを作らない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_refused_claim_makes_no_recording() {
    let dir = trace_dir("refused-claim");
    let before = files(&dir);
    let mut descriptor = DeviceDescriptor::default();
    descriptor.trace = Trace::Directory(dir.clone());
    descriptor.required_features.push(require(
        FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
        CapabilityLevel::S1,
    ));
    let e = refused(DeviceOwnership::ProductIndependent, &descriptor);
    assert!(
        matches!(e, ContractError::CapabilityInsufficient { .. }),
        "{e:?}"
    );
    assert_eq!(files(&dir), before);
}

/// `Shared` の要求ごとに記録のファイルが分かれ、操作はその要求の記録だけに書かれる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn each_shared_request_has_its_own_recording() {
    let dir = trace_dir("per-request");
    let mut descriptor = DeviceDescriptor::default();
    descriptor.trace = Trace::Directory(dir.clone());
    let before = files(&dir);
    let a = requested(DeviceOwnership::Shared, &descriptor);
    let file_a = only_new_file(&dir, &before);
    let before = files(&dir);
    let b = requested(DeviceOwnership::Shared, &descriptor);
    let file_b = only_new_file(&dir, &before);
    assert_eq!(a.generation(), b.generation());

    let (lines_a, lines_b) = (lines(&file_a), lines(&file_b));
    a.memory().allocate(4, usage()).expect("allocate");
    assert!(lines(&file_a).len() > lines_a.len());
    assert_eq!(lines(&file_b), lines_b);
}

/// 同時に未完了にしておく投入の数。
const WINDOW: usize = 8;
/// 確保と解放の繰り返しの回数。
const ROUNDS: u64 = 64;

/// 確保・0 埋めの投入・`free` をくり返して回収まで済ませ、一覧の件数と再利用の空きを返す。
fn churn(hints: MemoryHints, sizes: &[u64]) -> (usize, u64) {
    let returns = hints == MemoryHints::MemoryUsage;
    let d = with_hints(hints);
    let cached = || d.memory_report().held().cached_bytes();
    let mut window: VecDeque<SubmitToken> = VecDeque::new();
    let mut max_pending = 0;
    let mut last = None;
    for (_, &len) in (0..ROUNDS).zip(sizes.iter().cycle()) {
        if window.len() == WINDOW {
            wait(&d, window.pop_front().expect("oldest"));
        }
        let buffer = d.allocate(len, usage()).expect("allocate");
        let mut encoder = d.create_encoder();
        d.clear_buffer(&mut encoder, &buffer, 0, len)
            .expect("clear_buffer");
        let token = d.submit(encoder, &[]).expect("submit");
        window.push_back(token);
        last = Some(token);
        d.free(buffer);
        max_pending = max_pending.max(d.pending_release_count().expect("count"));
        if returns {
            assert_eq!((d.test_pool_len(), cached()), (0, 0));
        }
    }
    for token in window {
        wait(&d, token);
    }
    settle(&d, last.expect("last"));

    assert!(max_pending <= 9, "pending release count {max_pending}");
    assert_eq!(d.pending_release_count(), Some(0));
    assert_eq!(d.memory_report().held().in_use_bytes(), 0);
    let calls = d.test_native_allocation_calls();
    let (entries, held) = (d.test_pool_len(), cached());
    if returns {
        assert_eq!(calls, ROUNDS);
        assert_eq!(d.test_pool_reuse_count(), 0);
        assert_eq!((entries, held), (0, 0));
    } else {
        assert!(calls <= WINDOW as u64, "native allocations {calls}");
        assert_eq!(d.test_pool_reuse_count(), ROUNDS - calls);
        assert_eq!(u64::try_from(entries).expect("entries"), calls);
        assert!(held > 0);
    }
    assert_eq!(d.release_cached_memory(), Ok(held));
    assert_eq!(cached(), 0);
    println!(
        "returns={returns} sizes={sizes:?} max_pending={max_pending} \
        native_allocations={calls} pooled={entries} cached_bytes={held}"
    );
    (entries, held)
}

/// 投入をはさんだ確保と解放の繰り返しで、解放したバッファを持ち続けるのは `Performance` の device だけ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn repeated_allocations_are_kept_only_with_the_performance_hint() {
    let patterns: [&[u64]; 2] = [&[4096], &[64, 4096, 65536, 1 << 20]];
    for sizes in patterns {
        let kept = churn(MemoryHints::Performance, sizes);
        let returned = churn(MemoryHints::MemoryUsage, sizes);
        assert!(returned.0 < kept.0, "{returned:?} {kept:?}");
        assert!(returned.1 < kept.1, "{returned:?} {kept:?}");
    }
}

/// 全部空いた一時資源の領域を持ち続けるのは `Performance` の device だけ。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn empty_transient_regions_are_kept_only_with_the_performance_hint() {
    // 1 つの領域に 2 つは入らない大きさ。使用中の量が領域 2 つ分なら、どちらも領域に置かれている。
    let len = REGION_BYTES / 2 + 4;
    for (hints, kept) in [
        (MemoryHints::Performance, REGION_BYTES),
        (MemoryHints::MemoryUsage, 0),
    ] {
        let d = with_hints(hints);
        let transient = || d.allocate_transient(len, usage()).expect("transient");
        let held = || {
            let held = d.memory_report().held();
            (held.in_use_bytes(), held.cached_bytes())
        };
        let (used, unused) = (transient(), transient());
        assert_eq!(held(), (2 * REGION_BYTES, 0), "{hints:?}");
        let mut encoder = d.create_encoder();
        d.clear_buffer(&mut encoder, &used, 0, len)
            .expect("clear_buffer");
        let token = d.submit(encoder, &[]).expect("submit");
        d.free(used);
        d.free(unused);
        settle(&d, token);

        assert_eq!(held(), (0, kept), "{hints:?}");
        assert_eq!(d.release_cached_memory(), Ok(kept), "{hints:?}");
        assert_eq!(held(), (0, 0), "{hints:?}");
    }
}

/// 1 つの確保の結果。成功は、長さと全バイトが 0 だったか。
type Outcome = Result<(u64, bool), ContractError>;

/// `sizes` を順に確保する。成功したら中身を読み、0 でない値を書いてから解放する。
fn outcomes(d: &MetalDevice, transient: bool, sizes: &[u64]) -> Vec<Outcome> {
    sizes
        .iter()
        .map(|&len| {
            let handle = if transient {
                d.allocate_transient(len, usage())
            } else {
                d.allocate(len, usage())
            }?;
            let zeroed = read_all(d, &handle).iter().all(|&byte| byte == 0);
            let size = handle.size();
            let filler = vec![0xA5; usize::try_from(size).expect("size")];
            d.upload(&handle, 0, &filler).expect("upload");
            d.free(handle);
            Ok((size, zeroed))
        })
        .collect()
}

/// 使用量の上限を指定しない device では、確保の成否も新しいバッファの中身が 0 であることもヒントで変わらない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_hint_changes_neither_the_result_nor_the_zeroed_contents() {
    for transient in [false, true] {
        let performance = with_hints(MemoryHints::Performance);
        let memory_usage = with_hints(MemoryHints::MemoryUsage);
        let limit = performance.limits().max_buffer_bytes;
        assert_eq!(memory_usage.limits().max_buffer_bytes, limit);
        let over = limit.checked_add(1).expect("limit + 1");
        let sizes = [64, 0, 4096, over, 64, 4097, u64::MAX, 4096, 65536, 64].repeat(2);

        let results = outcomes(&performance, transient, &sizes);
        assert_eq!(outcomes(&memory_usage, transient, &sizes), results);
        for (&len, result) in sizes.iter().zip(&results) {
            if len == 0 || len > limit {
                assert!(
                    matches!(result, Err(ContractError::InvalidArgument(_))),
                    "{len}: {result:?}"
                );
            } else {
                assert_eq!(*result, Ok((len, true)), "{len}");
            }
        }
        if !transient {
            // 解放したバッファの再利用が起きた上での比較。
            assert!(performance.test_pool_reuse_count() > 0);
            assert_eq!(memory_usage.test_pool_reuse_count(), 0);
        }
    }
}
