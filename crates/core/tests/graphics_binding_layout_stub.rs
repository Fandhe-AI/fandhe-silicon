//! feature `test-support` と `graphics` の試験用の device で、描画パイプラインから `BindingLayout` を取り出す操作の
//! 型と返し（TASK-840）と、記述子を受ける作成が非対応を返すこと（TASK-849）を、公開のパスだけで確かめる統合テスト。
//!
//! `backend` は `BackendKind::Vulkan`、所有形態は `DeviceOwnership::ProductIndependent` に固定する。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::graphics::{
    ColorTargetState, DepthFormat, FragmentState, GraphicsOps, PixelFormat,
    RenderPipelineDescriptor, ShaderModuleSource, VertexState,
};
use fandhe_silicon_core::stub_device::StubDeviceProvider;
use fandhe_silicon_core::texture_format::TextureFormat;

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device")
}

fn input(entry_point: &'static str) -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "",
        entry_point,
    }
}

fn render_pipeline(d: &dyn Device, slots: &[u32]) -> PipelineHandle {
    d.graphics()
        .expect("graphics")
        .create_render_pipeline(
            input("vs"),
            input("fs"),
            &BindingLayout::new(slots.to_vec()),
        )
        .expect("render pipeline")
}

/// 拒否が、操作の名前と未知のパイプラインであることを載せた `InvalidArgument` であること。
fn assert_unknown(r: Result<BindingLayout, ContractError>) {
    match r {
        Err(ContractError::InvalidArgument(message)) => {
            assert!(
                message.contains("render_pipeline_binding_layout"),
                "{message}"
            );
            assert!(
                message.contains("unknown render pipeline handle"),
                "{message}"
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn binding_layout_op_signature_has_listed_types() {
    let _: fn(&dyn GraphicsOps, &PipelineHandle) -> Result<BindingLayout, ContractError> =
        |g, p| g.render_pipeline_binding_layout(p);
}

// REND-36
/// 作る操作のどれで作っても、渡した配置と等しい値が返る。slot の順・重なり・空も変えない。
#[test]
fn every_create_operation_keeps_its_layout() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let layouts = [
        BindingLayout::new(vec![0, 1]),
        BindingLayout::new(vec![5, 2, 2]),
        BindingLayout::new(vec![]),
        BindingLayout::new(vec![u32::MAX]),
    ];
    let depth = DepthFormat::Depth32Float;
    let (vs, fs) = (|| input("vs"), || input("fs"));
    let pipelines = [
        g.create_render_pipeline(vs(), fs(), &layouts[0]),
        g.create_render_pipeline_with_depth(vs(), fs(), &layouts[1], depth),
        g.create_render_pipeline_with_requirements(vs(), fs(), &layouts[2], &[]),
        g.create_render_pipeline_with_depth_and_requirements(vs(), fs(), &layouts[3], depth, &[]),
    ]
    .map(|p| p.expect("pipeline"));
    // 全部を作った後に、作った順と逆の順で引く。
    for (pipeline, layout) in pipelines.iter().zip(&layouts).rev() {
        assert_eq!(
            g.render_pipeline_binding_layout(pipeline).as_ref(),
            Ok(layout)
        );
    }
}

/// 返る値は写しで、渡した値と返した値を書き換えても次の答えは変わらない。
#[test]
fn the_returned_layout_is_a_copy() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let mut given = BindingLayout::new(vec![3, 4]);
    let pipeline = g
        .create_render_pipeline(input("vs"), input("fs"), &given)
        .expect("pipeline");
    given.slots.push(9);
    let mut first = g.render_pipeline_binding_layout(&pipeline).expect("layout");
    assert_eq!(first.slots, [3, 4]);
    first.slots.clear();
    for _ in 0..2 {
        let again = g.render_pipeline_binding_layout(&pipeline).expect("layout");
        assert_eq!(again.slots, [3, 4]);
    }
}

/// 別の device のパイプラインは、番号がこの device の表にあっても `DeviceMismatch`。
#[test]
fn a_pipeline_of_another_device_is_rejected_first() {
    let a = device();
    let b = device();
    let own = render_pipeline(a.as_ref(), &[1]);
    let foreign = render_pipeline(b.as_ref(), &[2]);
    assert_eq!(own.__backend_id(), foreign.__backend_id());
    let ga = a.graphics().expect("graphics");
    let unknown = PipelineHandle::__backend_new(u64::MAX, b.generation());
    for pipeline in [&foreign, &unknown] {
        assert_eq!(
            ga.render_pipeline_binding_layout(pipeline),
            Err(ContractError::DeviceMismatch)
        );
    }
    let layout = ga.render_pipeline_binding_layout(&own).expect("layout");
    assert_eq!(layout.slots, [1]);
}

/// 作っていない番号の印は `InvalidArgument`。
#[test]
fn a_pipeline_that_was_not_created_is_rejected() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let made = render_pipeline(d.as_ref(), &[1]);
    let target = g
        .create_offscreen_target(16, 16, PixelFormat::Rgba8Unorm)
        .expect("target");
    let next = made.__backend_id() + 1;
    assert_eq!(target.__backend_id(), next);
    for id in [0, next, next + 1, u64::MAX] {
        let forged = PipelineHandle::__backend_new(id, d.generation());
        assert_unknown(g.render_pipeline_binding_layout(&forged));
    }
}

/// compute のパイプラインは、描画のパイプラインと番号が重ならず、`InvalidArgument` で拒まれる。
#[test]
fn a_compute_pipeline_is_rejected() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let compute = d.compute().expect("compute");
    let layout = BindingLayout::new(vec![8]);
    let mut seen = std::collections::HashSet::new();
    for round in 0..3u32 {
        let c = compute
            .create_pipeline(input("cs"), &layout)
            .expect("compute pipeline");
        let r = render_pipeline(d.as_ref(), &[round]);
        assert!(seen.insert(c.__backend_id()) && seen.insert(r.__backend_id()));
        assert_unknown(g.render_pipeline_binding_layout(&c));
        let got = g.render_pipeline_binding_layout(&r).expect("layout");
        assert_eq!(got.slots, [round]);
    }
}

/// 記述子を受ける作成は `Unsupported` を返し、通し番号を使わない。
#[test]
fn descriptor_creation_is_unsupported_and_takes_no_serial() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let module = || ShaderModuleSource::Wgsl { source: "" };
    let targets = [Some(ColorTargetState::new(TextureFormat::Rgba8Unorm))];
    let vertex_only = RenderPipelineDescriptor::new(VertexState::new(module()));
    let mut with_fragment = vertex_only.clone();
    let mut fragment = FragmentState::new(module());
    fragment.targets = &targets;
    with_fragment.fragment = Some(fragment);

    let before = render_pipeline(&*d, &[0]);
    for desc in [&vertex_only, &with_fragment] {
        assert_eq!(
            g.create_render_pipeline_with_descriptor(desc).map(drop),
            Err(ContractError::Unsupported {
                op: "create_render_pipeline_with_descriptor",
                backend: BackendKind::Vulkan,
            })
        );
    }
    let after = render_pipeline(&*d, &[0]);
    assert_eq!(after.__backend_id(), before.__backend_id() + 1);
}
