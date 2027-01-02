//! Metal の背後実装が、対応しない言語のパイプライン入力と、提供しない操作に返す値を、公開の口だけから確かめる（TASK-278 のポインタ）。
//!
//! `Device` が返す `ComputeOps`・`GraphicsOps`・`TextureOps`・`CommandQueue`・`MemoryOps` を呼び、返る `ContractError` の値を照らす。
//! どの試験も Metal の device に触るので ignore を付け、専用の device の回でだけ流す。
//! どの試験も本体を別のスレッドで流し、上限の時間を過ぎたら失敗とする。
//! macOS 以外ではこのファイルは 0 件になる。

#![cfg(target_os = "macos")]

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{ContractError, FailureClass};
use fandhe_silicon_core::execution::{
    BindingLayout, CudaCOptions, ImportedSemaphoreHandle, PipelineInput,
};
use fandhe_silicon_core::graphics::DepthFormat;
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::sampler::SamplerDescriptor;
use fandhe_silicon_core::shader_runtime_checks::WgslOptions;
use fandhe_silicon_core::texture::{
    ExternalTextureDescriptor, ExternalTextureFormat, TextureDescriptor, TextureDimension,
    TextureExtent, TextureUsage, TextureView, TextureViewDescriptor,
};
use fandhe_silicon_core::texture_format::TextureFormat;
use std::sync::mpsc;
use std::time::Duration;

/// 試験 1 本の上限。
const LIMIT: Duration = Duration::from_secs(30);

/// 受け付ける compute の MSL。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void k(device float* out [[buffer(0)]], uint tid [[thread_position_in_grid]]) { out[tid] = 1.0; }\n";

/// 受け付ける頂点の関数とフラグメントの関数。slot 0 が頂点の並び、slot 1 が倍率。
const SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    vertex float4 first_vertex(uint id [[vertex_id]], const device float4* points [[buffer(0)]],\n\
        constant float4& scale [[buffer(1)]]) {\n\
        return points[id] * scale;\n\
    }\n\
    fragment float4 flat_fragment() { return float4(1.0); }\n";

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

fn wgsl() -> PipelineInput<'static> {
    PipelineInput::Wgsl {
        source: "s",
        entry_point: "k",
    }
}

fn wgsl_with_options() -> PipelineInput<'static> {
    PipelineInput::WgslWithOptions {
        source: "s",
        entry_point: "k",
        options: WgslOptions::new(),
    }
}

/// 対応しない言語の入力と、その名前。入力は `Clone` を持たないので呼び出しごとに作る。
fn unsupported_inputs() -> Vec<(&'static str, PipelineInput<'static>)> {
    vec![
        (
            "SpirV",
            PipelineInput::SpirV {
                words: &[0x0723_0203],
                entry_point: "k",
            },
        ),
        (
            "CudaC",
            PipelineInput::CudaC {
                source: "s",
                entry_point: "k",
            },
        ),
        (
            "CudaCWithOptions",
            PipelineInput::CudaCWithOptions {
                source: "s",
                entry_point: "k",
                options: CudaCOptions::new(),
            },
        ),
        (
            "Ptx",
            PipelineInput::Ptx {
                source: "s",
                entry_point: "k",
            },
        ),
        (
            "Dxil",
            PipelineInput::Dxil {
                bytes: &[0],
                entry_point: "k",
            },
        ),
    ]
}

/// 名前で対応しない言語の入力を 1 つ作る。
fn unsupported_input(name: &str) -> PipelineInput<'static> {
    unsupported_inputs()
        .into_iter()
        .find(|(n, _)| *n == name)
        .expect("input by name")
        .1
}

/// compute の口の拒否の理由。
fn compute_reason(name: &str) -> String {
    format!(
        "pipeline input {name} is not accepted by the Metal backend; accepted inputs are Msl, MslSpecialized, MslWithOptions, MslSpecializedWithOptions and Metallib"
    )
}

/// 描画の段の拒否の理由（段の名前の後ろ）。`Metallib` は受けない。
fn render_reason(name: &str) -> String {
    format!(
        "pipeline input {name} is not accepted by the Metal backend; accepted inputs are Msl, MslSpecialized, MslWithOptions and MslSpecializedWithOptions"
    )
}

fn rejected(reason: String) -> Option<ContractError> {
    Some(ContractError::ArtifactRejected {
        kind: "unsupported-input",
        reason,
    })
}

fn unsupported(op: &'static str) -> Option<ContractError> {
    Some(ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    })
}

fn compute_layout() -> BindingLayout {
    BindingLayout::new(vec![0])
}

fn render_layout() -> BindingLayout {
    BindingLayout::new(vec![0, 1])
}

// ERR-7
/// 対応しない 4 つの言語の入力が、compute の 2 つの口と描画の 2 つの口で `unsupported-input` として拒まれ、番号を消費しない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn unsupported_languages_are_rejected_by_every_pipeline_entry_through_the_public_device() {
    within(|| {
        let baseline = {
            let device = new_device();
            let handle = device
                .compute()
                .expect("compute ops")
                .create_pipeline(msl_kernel(), &compute_layout())
                .expect("baseline pipeline");
            handle.__backend_id()
        };

        let device = new_device();
        let compute = device.compute().expect("compute ops");
        let graphics = device.graphics().expect("graphics ops");
        let empty = BindingLayout::new(vec![]);
        for (name, _) in unsupported_inputs() {
            let reason = compute_reason(name);
            let error = compute
                .create_pipeline(unsupported_input(name), &empty)
                .err();
            assert_eq!(error, rejected(reason.clone()), "{name}");
            let class = error.map(|e| e.failure_class());
            assert_eq!(class, Some(FailureClass::Initialization), "{name}");
            let checked = compute
                .create_pipeline_checked(unsupported_input(name), &empty, &[])
                .err();
            assert_eq!(checked, rejected(reason), "{name} checked");
        }

        let layout = render_layout();
        for (name, _) in unsupported_inputs() {
            let reason = render_reason(name);
            let vertex = rejected(format!("vertex stage: {reason}"));
            let fragment = rejected(format!("fragment stage: {reason}"));
            assert_eq!(
                graphics
                    .create_render_pipeline(unsupported_input(name), msl("flat_fragment"), &layout)
                    .err(),
                vertex,
                "{name} vertex"
            );
            assert_eq!(
                graphics
                    .create_render_pipeline(msl("first_vertex"), unsupported_input(name), &layout)
                    .err(),
                fragment,
                "{name} fragment"
            );
            assert_eq!(
                graphics
                    .create_render_pipeline_with_depth(
                        unsupported_input(name),
                        msl("flat_fragment"),
                        &layout,
                        DepthFormat::Depth32Float
                    )
                    .err(),
                vertex,
                "{name} vertex with depth"
            );
            assert_eq!(
                graphics
                    .create_render_pipeline_with_depth(
                        msl("first_vertex"),
                        unsupported_input(name),
                        &layout,
                        DepthFormat::Depth32Float
                    )
                    .err(),
                fragment,
                "{name} fragment with depth"
            );
        }
        // 両方の段が対応しない言語なら頂点の段で拒まれる。
        let both = graphics
            .create_render_pipeline(unsupported_input("Ptx"), unsupported_input("Dxil"), &layout)
            .err();
        assert_eq!(
            both,
            rejected(format!("vertex stage: {}", render_reason("Ptx")))
        );

        let after = compute
            .create_pipeline(msl_kernel(), &compute_layout())
            .expect("pipeline after rejections");
        assert_eq!(after.__backend_id(), baseline);
    });
}

// ERR-13
/// compute の `WgslWithOptions` と、描画の `Wgsl` と、提供しない操作（`create_view`・`create_external_texture`・`create_sampler`・空でない `wait` の投入）が、操作の名前つきの `Unsupported` を返し、番号を消費しない。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn wgsl_and_the_operations_the_metal_device_does_not_provide_return_unsupported_with_their_names() {
    within(|| {
        let device = new_device();
        let compute = device.compute().expect("compute ops");
        let graphics = device.graphics().expect("graphics ops");
        let empty = BindingLayout::new(vec![]);
        let mut errors = Vec::new();

        let plain = compute.create_pipeline(wgsl_with_options(), &empty).err();
        assert_eq!(plain, unsupported("create_pipeline"));
        errors.extend(plain);
        let checked = compute
            .create_pipeline_checked(wgsl_with_options(), &empty, &[])
            .err();
        assert_eq!(checked, unsupported("create_pipeline"));

        let layout = render_layout();
        assert_eq!(
            graphics
                .create_render_pipeline(wgsl(), msl("flat_fragment"), &layout)
                .err(),
            unsupported("create_render_pipeline")
        );
        assert_eq!(
            graphics
                .create_render_pipeline(msl("first_vertex"), wgsl(), &layout)
                .err(),
            unsupported("create_render_pipeline")
        );
        assert_eq!(
            graphics
                .create_render_pipeline_with_depth(
                    wgsl(),
                    msl("flat_fragment"),
                    &layout,
                    DepthFormat::Depth32Float
                )
                .err(),
            unsupported("create_render_pipeline_with_depth")
        );
        assert_eq!(
            graphics
                .create_render_pipeline_with_depth(
                    msl("first_vertex"),
                    wgsl(),
                    &layout,
                    DepthFormat::Depth32Float
                )
                .err(),
            unsupported("create_render_pipeline_with_depth")
        );

        let size = TextureExtent {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        };
        let texture_desc = TextureDescriptor::new(
            TextureDimension::D2,
            size,
            TextureFormat::Rgba8Unorm,
            TextureUsage::TEXTURE_BINDING,
        );
        let textures = device.textures().expect("texture ops");
        let texture = textures
            .create_texture(&texture_desc)
            .expect("create texture");
        let view = textures
            .create_view(&texture, &TextureViewDescriptor::new())
            .err();
        assert_eq!(view, unsupported("create_view"));
        errors.extend(view);
        let plane = TextureView::__backend_new(&texture, 1, 1, 1);
        let external_desc = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
        let external = textures
            .create_external_texture(&external_desc, &[&plane])
            .err();
        assert_eq!(external, unsupported("create_external_texture"));
        errors.extend(external);
        textures.destroy_texture(texture);

        let sampler = device
            .textures()
            .expect("texture ops")
            .create_sampler(&SamplerDescriptor::default())
            .err();
        assert_eq!(sampler, unsupported("create_sampler"));
        errors.extend(sampler);

        let queue = device.queue();
        let wait = queue
            .submit(
                queue.create_encoder(),
                &[ImportedSemaphoreHandle::__backend_new(1)],
            )
            .err();
        assert_eq!(wait, unsupported("submit(wait)"));
        errors.extend(wait);
        let many = queue
            .submit_many(
                vec![queue.create_encoder()],
                &[],
                &[ImportedSemaphoreHandle::__backend_new(1)],
            )
            .err();
        assert_eq!(many, unsupported("submit_many(wait)"));
        errors.extend(many);

        assert_eq!(errors.len(), 6);
        for error in &errors {
            assert_eq!(error.failure_class(), FailureClass::Capability);
        }

        let token = queue
            .submit(queue.create_encoder(), &[])
            .expect("submit without wait");
        assert_eq!(token.sequence, 1);
    });
}

// ERR-13
/// `download_async` は提供され、`Unsupported` でなく読み出した値を callback に 1 回渡す。
#[test]
#[ignore = "touches the Metal device; run only in a dedicated device session"]
fn download_async_is_provided_and_returns_the_bytes_instead_of_unsupported() {
    within(|| {
        let device = new_device();
        let memory = device.memory();
        let handle = memory
            .allocate(
                16,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            )
            .expect("allocate");
        let bytes: Vec<u8> = (0u8..16)
            .map(|i| i.wrapping_mul(7).wrapping_add(3))
            .collect();
        assert_eq!(memory.upload(&handle, 0, &bytes), Ok(()));

        let (sender, receiver) = mpsc::channel();
        memory.download_async(
            &handle,
            0,
            16,
            Box::new(move |result| {
                let _ = sender.send(result);
            }),
        );
        let received = receiver.recv_timeout(LIMIT).expect("callback must run");
        assert_eq!(received, Ok(bytes));
        assert!(receiver.try_recv().is_err());
        memory.free(handle);
    });
}
