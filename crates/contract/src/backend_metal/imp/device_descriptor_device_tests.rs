//! device の記述子の申告・承諾・記録の、Metal の device に触る試験（TASK-1423 のポインタ）。どの試験も ignore 属性付き。

use super::*;
use fandhe_silicon_core::capability_requirement::satisfies;
use fandhe_silicon_core::device_descriptor::{RequiredLimitValue, Trace};
use fandhe_silicon_core::execution::Binding;
use fandhe_silicon_core::feature_key::{
    FEATURE_EXPERIMENTAL_COOPERATIVE_MATRIX, FEATURE_SHADER_F16, FEATURE_VULKAN_EXTERNAL_MEMORY_FD,
};
use fandhe_silicon_core::limit_value::LimitValue;
use fandhe_silicon_core::memory::PAGEABLE_DEVICE_MEMORY;
use fandhe_silicon_core::value_key::LIMIT_MAX_COMPUTE_WORKGROUP_SIZE_X;
use std::collections::BTreeSet;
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
        &descriptor,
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
    let (sender, receiver) = mpsc::channel();
    memory.download_async(
        handle,
        0,
        4,
        Box::new(move |result| {
            let _ = sender.send(result);
        }),
    );
    let bytes = receiver.recv_timeout(LIMIT).expect("callback must run");
    u32::from_le_bytes(bytes.expect("download").try_into().expect("4 bytes"))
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
