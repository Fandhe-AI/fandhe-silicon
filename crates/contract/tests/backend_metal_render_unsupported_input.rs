//! Metal の背後実装の描画パイプラインの作成が、他の言語の中身の整った入力を `unsupported-input` で拒み、生成の失敗と `kind` で区別できることを、公開の口だけから確かめる（TASK-850 のポインタ）。
//!
//! `Device::graphics` が返す描画の 4 つの作成の口を、頂点・フラグメントの両段に渡して返る `ContractError` の値を照らす。
//! どの試験も Metal の device に触るので ignore を付け、専用の device の回でだけ流す。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! macOS 以外ではこのファイルは 0 件になる。説明は `docs/metal-render-input-check.md`。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, CudaCOptions, PipelineHandle, PipelineInput};
use fandhe_silicon_core::graphics::DepthFormat;
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 受け付ける描画の MSL。頂点は slot 0 が頂点の並び、slot 1 が倍率。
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

/// 何もしない頂点の入口 `k` の SPIR-V の語の列（`Shader`・`Logical GLSL450`・`Vertex`）。
const SPIRV_VERTEX: [u32; 28] = [
    0x0723_0203, // magic
    0x0001_0000, // version 1.0
    0,           // generator
    5,           // id bound
    0,           // schema
    0x0002_0011, // OpCapability
    1,           // Shader
    0x0003_000E, // OpMemoryModel
    0,           // Logical
    1,           // GLSL450
    0x0004_000F, // OpEntryPoint
    0,           // Vertex
    3,           // %3
    0x0000_006B, // "k"
    0x0002_0013, // OpTypeVoid
    1,           // %1
    0x0003_0021, // OpTypeFunction
    2,           // %2
    1,           // returns %1
    0x0005_0036, // OpFunction
    1,           // result type %1
    3,           // result %3
    0,           // control none
    2,           // function type %2
    0x0002_00F8, // OpLabel
    4,           // %4
    0x0001_00FD, // OpReturn
    0x0001_0038, // OpFunctionEnd
];

/// 何もしないフラグメントの入口 `k` の SPIR-V の語の列（`Fragment`・`OriginUpperLeft`）。
const SPIRV_FRAGMENT: [u32; 31] = [
    0x0723_0203, // magic
    0x0001_0000, // version 1.0
    0,           // generator
    5,           // id bound
    0,           // schema
    0x0002_0011, // OpCapability
    1,           // Shader
    0x0003_000E, // OpMemoryModel
    0,           // Logical
    1,           // GLSL450
    0x0004_000F, // OpEntryPoint
    4,           // Fragment
    3,           // %3
    0x0000_006B, // "k"
    0x0003_0010, // OpExecutionMode
    3,           // %3
    7,           // OriginUpperLeft
    0x0002_0013, // OpTypeVoid
    1,           // %1
    0x0003_0021, // OpTypeFunction
    2,           // %2
    1,           // returns %1
    0x0005_0036, // OpFunction
    1,           // result type %1
    3,           // result %3
    0,           // control none
    2,           // function type %2
    0x0002_00F8, // OpLabel
    4,           // %4
    0x0001_00FD, // OpReturn
    0x0001_0038, // OpFunctionEnd
];

/// `CudaCWithOptions` の入力に渡す置き場所の並び。
const INCLUDE_PATHS: [&str; 1] = ["include"];

/// 引数の無い CUDA C の kernel `k`。
const CUDA_C: &str = "extern \"C\" __global__ void k() {}";

/// 引数の無い PTX の入口 `k`。
const PTX: &str =
    ".version 7.0\n.target sm_52\n.address_size 64\n.visible .entry k()\n{\n\tret;\n}\n";

/// 部を 1 つ（`DXIL`）持つ DXBC のコンテナの形の 76 バイト。実際に生成した DXIL ではなく、bitcode は印と `k` だけ。
/// 背後実装は variant だけで拒み中身を読まない。
/// 見出し 32 バイト（`DXBC`・0 の digest・版 1.0・全体の長さ 76・部の数 1）・部の offset 36・
/// 部の見出し（`DXIL`・長さ 32）・プログラムの見出し 24 バイト（版・語数 8・`DXIL`・版 0x100・
/// bitcode の offset 16・長さ 8）・bitcode の 8 バイト（`BC` の印と入口名 `k`）。
const DXBC: [u8; 76] = [
    0x44, 0x58, 0x42, 0x43, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01, 0x00, 0x00, 0x00,
    0x4C, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, // 全体の長さ 76・部の数 1
    0x24, 0x00, 0x00, 0x00, // 部の offset 36
    0x44, 0x58, 0x49, 0x4C, 0x20, 0x00, 0x00, 0x00, // `DXIL`・部の長さ 32
    0x60, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, // プログラムの版・語数 8
    0x44, 0x58, 0x49, 0x4C, 0x00, 0x01, 0x00, 0x00, // `DXIL`・版 0x100
    0x10, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, // bitcode の offset 16・長さ 8
    0x42, 0x43, 0xC0, 0xDE, 0x6B, 0x00, 0x00, 0x00, // bitcode の印と入口名 `k`
];

/// 受け付けた形の入力の生成の失敗の `kind` の一覧。
const GENERATION_KINDS: [&str; 5] = [
    "msl",
    "render-pipeline",
    "metallib",
    "binary-archive",
    "compute-pipeline",
];

/// 描画の 4 つの作成の口の名前。`call` の分岐と同じ。
const ENTRIES: [&str; 4] = [
    "create_render_pipeline",
    "create_render_pipeline_with_depth",
    "create_render_pipeline_with_requirements",
    "create_render_pipeline_with_depth_and_requirements",
];

/// 段の名前。頂点が先に照らされる。
const STAGES: [&str; 2] = ["vertex", "fragment"];

/// 拒否の対象の variant の名前。
const VARIANTS: [&str; 6] = [
    "SpirV",
    "CudaC",
    "CudaCWithOptions",
    "Ptx",
    "Dxil",
    "Metallib",
];

/// 受け付ける入力の variant の名前。
const ACCEPTED: [&str; 4] = [
    "Msl",
    "MslSpecialized",
    "MslWithOptions",
    "MslSpecializedWithOptions",
];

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

/// 受け付ける MSL の入力。
fn msl(entry_point: &'static str) -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: SHADERS,
        entry_point,
    }
}

/// `stage` の段に渡す、`variant` の中身の整った入力。入口名はどれも `k`。
fn well_formed(variant: &str, stage: &str) -> PipelineInput<'static> {
    match variant {
        "SpirV" => PipelineInput::SpirV {
            words: if stage == "vertex" {
                &SPIRV_VERTEX
            } else {
                &SPIRV_FRAGMENT
            },
            entry_point: "k",
        },
        "CudaC" => PipelineInput::CudaC {
            source: CUDA_C,
            entry_point: "k",
        },
        "CudaCWithOptions" => PipelineInput::CudaCWithOptions {
            source: CUDA_C,
            entry_point: "k",
            options: CudaCOptions::new()
                .with_include_paths(&INCLUDE_PATHS)
                .with_fmad(false)
                .with_seed(7),
        },
        "Ptx" => PipelineInput::Ptx {
            source: PTX,
            entry_point: "k",
        },
        "Dxil" => PipelineInput::Dxil {
            bytes: &DXBC,
            entry_point: "k",
        },
        "Metallib" => PipelineInput::Metallib {
            bytes: b"MTLB",
            entry_point: "k",
        },
        other => panic!("unknown variant {other}"),
    }
}

fn layout() -> BindingLayout {
    BindingLayout::new(vec![0, 1])
}

/// 口の名前で 4 つの作成の口を呼び分ける。要求つきの 2 口には空の宣言を渡す。
fn call(
    device: &dyn Device,
    entry: &str,
    vs: PipelineInput<'_>,
    fs: PipelineInput<'_>,
) -> Result<PipelineHandle, ContractError> {
    let graphics = device.graphics().expect("graphics ops");
    match entry {
        "create_render_pipeline" => graphics.create_render_pipeline(vs, fs, &layout()),
        "create_render_pipeline_with_depth" => {
            graphics.create_render_pipeline_with_depth(vs, fs, &layout(), DepthFormat::Depth32Float)
        }
        "create_render_pipeline_with_requirements" => {
            graphics.create_render_pipeline_with_requirements(vs, fs, &layout(), &[])
        }
        "create_render_pipeline_with_depth_and_requirements" => graphics
            .create_render_pipeline_with_depth_and_requirements(
                vs,
                fs,
                &layout(),
                DepthFormat::Depth32Float,
                &[],
            ),
        other => panic!("unknown entry {other}"),
    }
}

/// `ArtifactRejected` の `(kind, reason)` を返す。ほかの値は `what` を付けて panic する。
fn rejected(what: &str, result: Result<PipelineHandle, ContractError>) -> (String, String) {
    match result {
        Err(ContractError::ArtifactRejected { kind, reason }) => (kind.to_string(), reason),
        Err(other) => panic!("{what}: expected ArtifactRejected, got {other:?}"),
        Ok(_) => panic!("{what}: expected ArtifactRejected, got Ok"),
    }
}

/// `stage` の段だけに `variant` の入力を渡し、もう片方の段には受ける MSL を渡して呼ぶ。
fn call_with(
    device: &dyn Device,
    entry: &str,
    stage: &str,
    variant: &str,
) -> Result<PipelineHandle, ContractError> {
    if stage == "vertex" {
        call(
            device,
            entry,
            well_formed(variant, stage),
            msl("flat_fragment"),
        )
    } else {
        call(
            device,
            entry,
            msl("first_vertex"),
            well_formed(variant, stage),
        )
    }
}

/// `reason` を英数字以外で語に分けた集合に、`word` が丸ごとあるか。
fn has_word(reason: &str, word: &str) -> bool {
    reason
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .any(|t| t == word)
}

// REND-82
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn well_formed_inputs_of_other_languages_are_rejected_by_every_render_entry() {
    within(|| {
        let baseline = {
            let device = new_device();
            call(
                device.as_ref(),
                ENTRIES[0],
                msl("first_vertex"),
                msl("flat_fragment"),
            )
            .expect("baseline render pipeline")
            .__backend_id()
        };

        let device = new_device();
        for entry in ENTRIES {
            for stage in STAGES {
                for variant in VARIANTS {
                    let what = format!("{entry} {stage} {variant}");
                    let (kind, reason) =
                        rejected(&what, call_with(device.as_ref(), entry, stage, variant));
                    assert_eq!(kind, "unsupported-input", "{what}");
                    assert!(
                        reason.starts_with(&format!("{stage} stage: pipeline input {variant} ")),
                        "{what}: {reason}"
                    );
                    assert!(has_word(&reason, variant), "{what}: {reason}");
                    for accepted in ACCEPTED {
                        assert!(has_word(&reason, accepted), "{what}: {accepted}: {reason}");
                    }
                }
            }
        }

        let after = call(
            device.as_ref(),
            ENTRIES[0],
            msl("first_vertex"),
            msl("flat_fragment"),
        )
        .expect("render pipeline after the rejections");
        assert_eq!(after.__backend_id(), baseline);
    });
}

// REND-82
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn every_render_entry_returns_the_same_value_for_each_input() {
    within(|| {
        let device = new_device();
        for stage in STAGES {
            for variant in VARIANTS {
                let first = rejected(
                    &format!("{} {stage} {variant}", ENTRIES[0]),
                    call_with(device.as_ref(), ENTRIES[0], stage, variant),
                );
                for entry in &ENTRIES[1..] {
                    let what = format!("{entry} {stage} {variant}");
                    let value = rejected(&what, call_with(device.as_ref(), entry, stage, variant));
                    assert_eq!(value, first, "{what} differs from {}", ENTRIES[0]);
                }
            }
        }
    });
}

// REND-84
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn the_unsupported_input_kind_is_told_apart_from_the_generation_failure_kinds() {
    within(|| {
        let device = new_device();

        let (missing_kind, _) = rejected(
            "missing entry",
            call(
                device.as_ref(),
                ENTRIES[0],
                msl("no_such"),
                msl("flat_fragment"),
            ),
        );
        assert_eq!(missing_kind, "msl");

        let (attribute_kind, attribute_reason) = rejected(
            "attribute vertex",
            call(
                device.as_ref(),
                ENTRIES[0],
                PipelineInput::Msl {
                    source: ATTRIBUTE_SHADER,
                    entry_point: "attribute_vertex",
                },
                msl("flat_fragment"),
            ),
        );
        assert_eq!(attribute_kind, "render-pipeline");
        assert!(
            attribute_reason.starts_with("pipeline state creation failed: "),
            "{attribute_reason}"
        );

        assert!(GENERATION_KINDS.contains(&missing_kind.as_str()));
        assert!(GENERATION_KINDS.contains(&attribute_kind.as_str()));
        assert_ne!(missing_kind, attribute_kind);

        for stage in STAGES {
            for variant in VARIANTS {
                let what = format!("{stage} {variant}");
                let (kind, _) = rejected(
                    &what,
                    call_with(device.as_ref(), ENTRIES[0], stage, variant),
                );
                assert_eq!(kind, "unsupported-input", "{what}");
                assert!(!GENERATION_KINDS.contains(&kind.as_str()), "{what}");
                assert_ne!(kind, missing_kind, "{what}");
                assert_ne!(kind, attribute_kind, "{what}");
            }
        }
    });
}
