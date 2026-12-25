//! Metal の背後実装が、成果物の種類ごとの作成の失敗に返す値を、公開の口だけから確かめる（TASK-278 のポインタ）。
//!
//! `Device` の `compute()`・`graphics()`・`artifact_hooks()` を呼び、返る `ContractError` の `kind` と `reason` の頭を照らす。
//! どの試験も Metal の device に触るので ignore を付け、専用の device の回でだけ流す。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, MslMathMode, PipelineInput};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 受け付ける compute の MSL。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 1.0; }\n";

/// 入口が `other` だけの正しい MSL。
const OTHER_KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void other(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 2.0; }\n";

/// 受け付ける頂点の関数とフラグメントの関数。slot 0 が頂点の並び、slot 1 が倍率。
const SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 first_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
        constant float4& scale [[buffer(1)]]) {\n\
        return points[id] * scale;\n\
    }\n\
    fragment float4 flat_fragment() { return float4(1.0); }\n";

/// 頂点の記述子を渡せない `[[stage_in]]` の頂点関数。
const ATTRIBUTE_SHADER: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    struct Attributes { float4 position [[attribute(0)]]; };\n\
    vertex float4 attribute_vertex(Attributes in [[stage_in]]) { return in.position; }\n";

/// 文法の誤った MSL。
const BROKEN: &str = "kernel void k( {";

/// 環境に `MTL_SHADER_VALIDATION` があれば（値によらず）固定の文言で試験を失敗にする。値は文言に含めない。
/// 検証レイヤーの下では archive の照合の結果を証拠にしないので、それを見る試験が device に触る前に呼ぶ。
fn refuse_shader_validation() {
    assert!(
        std::env::var_os("MTL_SHADER_VALIDATION").is_none(),
        "MTL_SHADER_VALIDATION must not be set for this test"
    );
}

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

/// `Graphics` の device を作る。`Box<dyn Device>` は `Debug` を持たないので `match` で取り出す。
fn new_device() -> Box<dyn Device> {
    match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(device) => device,
        Err(e) => panic!("request must succeed: {e:?}"),
    }
}

fn msl_kernel() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: KERNEL,
        entry_point: "k",
    }
}

fn msl(entry_point: &'static str) -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: SHADERS,
        entry_point,
    }
}

fn compute_layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

fn render_layout() -> BindingLayout {
    BindingLayout::new(vec![0, 1])
}

/// 試験ごとの作業用のフォルダー。作った自分だけが、`Drop` で消す。
struct Scratch(PathBuf);

impl Scratch {
    fn new(test_name: &str) -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = std::env::temp_dir().join(format!(
            "fandhe-silicon-artifact-errors-{}-{}-{}-{nanos}",
            std::process::id(),
            test_name,
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).expect("create scratch directory");
        assert!(path.is_absolute());
        Scratch(path)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// 16 バイトの決まった並びを書いた通常のファイルを作り、そのパスを返す。
    fn garbage_file(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        std::fs::write(&path, (0u8..16).collect::<Vec<u8>>()).expect("write garbage file");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 拒否を一度も起こしていない別の device で最初に作った compute のパイプラインの番号。
fn baseline_id() -> u64 {
    let device = new_device();
    let handle = device
        .compute()
        .expect("compute ops")
        .create_pipeline(msl_kernel(), &compute_layout())
        .expect("baseline pipeline");
    handle.__backend_id()
}

/// `result` が `kind` の `ArtifactRejected` で、`reason` が `prefix` で始まることを照らす。
fn assert_rejected<T>(result: Result<T, ContractError>, kind: &str, prefix: &str, label: &str) {
    match result {
        Err(ContractError::ArtifactRejected {
            kind: got_kind,
            reason,
        }) => {
            assert_eq!(got_kind, kind, "{label}: kind (reason: {reason})");
            assert!(
                reason.starts_with(prefix),
                "{label}: reason {reason:?} must start with {prefix:?}"
            );
        }
        Err(other) => panic!("{label}: unexpected error {other:?}"),
        Ok(_) => panic!("{label}: must be rejected"),
    }
}

// ERR-63
/// 文法の誤った MSL と無い入口名が `msl` として拒まれ、番号を消費しない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn an_invalid_msl_and_a_missing_entry_are_rejected_with_the_msl_kind() {
    within(|| {
        let baseline = baseline_id();
        let device = new_device();
        let compute = device.compute().expect("compute ops");
        let graphics = device.graphics().expect("graphics ops");
        let empty = BindingLayout::new(vec![]);
        let broken = || PipelineInput::Msl {
            source: BROKEN,
            entry_point: "k",
        };
        let missing = || PipelineInput::Msl {
            source: KERNEL,
            entry_point: "no_such",
        };
        let missing_reason = "entry point `no_such` was not found in the MSL source";

        assert_rejected(
            compute.create_pipeline(broken(), &compute_layout()),
            "msl",
            "MSL compilation failed: ",
            "create_pipeline broken",
        );
        assert_rejected(
            compute.create_pipeline_checked(broken(), &empty, &[]),
            "msl",
            "MSL compilation failed: ",
            "create_pipeline_checked broken",
        );
        assert_rejected(
            compute.create_pipeline(missing(), &compute_layout()),
            "msl",
            missing_reason,
            "create_pipeline missing",
        );
        assert_rejected(
            compute.create_pipeline_checked(missing(), &empty, &[]),
            "msl",
            missing_reason,
            "create_pipeline_checked missing",
        );
        let exact = compute.create_pipeline(missing(), &compute_layout()).err();
        assert_eq!(
            exact,
            Some(ContractError::ArtifactRejected {
                kind: "msl",
                reason: missing_reason.into(),
            })
        );
        assert_rejected(
            graphics.create_render_pipeline(broken(), msl("flat_fragment"), &render_layout()),
            "msl",
            "vertex stage: MSL compilation failed: ",
            "create_render_pipeline broken",
        );

        let after = compute
            .create_pipeline(msl_kernel(), &compute_layout())
            .expect("pipeline after rejections");
        assert_eq!(after.__backend_id(), baseline);
    });
}

// ERR-63
/// 頂点の記述子を要する頂点関数が `render-pipeline` として拒まれ、番号を消費しない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_vertex_function_that_needs_a_vertex_descriptor_is_rejected_with_the_render_pipeline_kind() {
    within(|| {
        let baseline = {
            let device = new_device();
            device
                .graphics()
                .expect("graphics ops")
                .create_render_pipeline(msl("first_vertex"), msl("flat_fragment"), &render_layout())
                .expect("baseline render pipeline")
                .__backend_id()
        };

        let device = new_device();
        let graphics = device.graphics().expect("graphics ops");
        assert_rejected(
            graphics.create_render_pipeline(
                PipelineInput::Msl {
                    source: ATTRIBUTE_SHADER,
                    entry_point: "attribute_vertex",
                },
                msl("flat_fragment"),
                &render_layout(),
            ),
            "render-pipeline",
            "pipeline state creation failed: ",
            "attribute vertex",
        );
        let after = graphics
            .create_render_pipeline(msl("first_vertex"), msl("flat_fragment"), &render_layout())
            .expect("render pipeline after rejection");
        assert_eq!(after.__backend_id(), baseline);
    });
}

// ERR-63
/// 読み込めない metallib が `metallib` として拒まれ、番号を消費しない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_metallib_that_cannot_be_loaded_is_rejected_with_the_metallib_kind() {
    within(|| {
        let baseline = baseline_id();
        let scratch = Scratch::new("metallib");
        let device = new_device();
        let hooks = device.artifact_hooks().expect("artifact hooks");
        let compute = device.compute().expect("compute ops");

        let missing = scratch.path("absent.metallib");
        assert_rejected(
            hooks.create_pipeline_checked_from_metallib(&missing, "k", &[]),
            "metallib",
            "metallib loading failed: ",
            "missing file",
        );
        let garbage = scratch.garbage_file("garbage.metallib");
        assert_rejected(
            hooks.create_pipeline_checked_from_metallib(&garbage, "k", &[]),
            "metallib",
            "metallib loading failed: ",
            "garbage file",
        );
        let after = compute
            .create_pipeline(msl_kernel(), &compute_layout())
            .expect("pipeline after rejections");
        assert_eq!(after.__backend_id(), baseline);
    });
}

// ERR-63
/// 読み込めない・書けない binary archive が `binary-archive`、archive に無い入口が `compute-pipeline` として拒まれる。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn a_bad_archive_is_binary_archive_and_a_missing_entry_is_compute_pipeline_kind() {
    refuse_shader_validation();
    within(|| {
        let scratch = Scratch::new("archive");
        let device = new_device();
        let hooks = device.artifact_hooks().expect("artifact hooks");

        let garbage = scratch.garbage_file("garbage.bin");
        assert_rejected(
            hooks.create_pipeline_from_archive_path(
                KERNEL,
                "k",
                MslMathMode::Fast,
                &garbage,
                false,
            ),
            "binary-archive",
            "binary archive loading failed: ",
            "garbage archive",
        );

        let unwritable = scratch.path("missing").join("out.metallib");
        assert_rejected(
            hooks.compile_and_write_binary_archive(KERNEL, "k", MslMathMode::Fast, &unwritable),
            "binary-archive",
            "binary archive serialization failed: ",
            "unwritable path",
        );

        let archive = scratch.path("k.bin");
        let bytes = hooks
            .compile_and_write_binary_archive(KERNEL, "k", MslMathMode::Fast, &archive)
            .expect("write archive");
        assert!(!bytes.is_empty());
        assert_rejected(
            hooks.create_pipeline_from_archive_path(
                OTHER_KERNEL,
                "other",
                MslMathMode::Fast,
                &archive,
                true,
            ),
            "compute-pipeline",
            "pipeline state creation failed: ",
            "fail on archive miss",
        );
        hooks
            .create_pipeline_from_archive_path(
                OTHER_KERNEL,
                "other",
                MslMathMode::Fast,
                &archive,
                false,
            )
            .expect("archive miss is allowed");
    });
}
