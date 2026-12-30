//! feature `test-support` と `graphics` の試験用の device で、描画パスの状態を設定する 8 操作と束縛の組を設定する操作と範囲つきの描画の 2 操作の返しを
//! 公開のパスだけで確かめる統合テスト（TASK-838）。
//!
//! `backend` は `BackendKind::Vulkan`、所有形態は `DeviceOwnership::ProductIndependent` に固定する。

use fandhe_silicon_core::binding::{
    BindGroup, BindGroupLayout, BindGroupLayoutDescriptor, BindingDeclaration, BindingType,
    BufferBindingType, ShaderStageSet,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::graphics::{
    DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, ScissorRect,
    Viewport,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::render_target::RenderTargetHandle;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

type OpResults = Vec<(&'static str, Result<(), ContractError>)>;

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

fn pipeline(d: &dyn Device) -> PipelineHandle {
    d.graphics()
        .expect("graphics")
        .create_render_pipeline(input("vs"), input("fs"), &BindingLayout::new(vec![]))
        .expect("pipeline")
}

fn target(d: &dyn Device) -> RenderTargetHandle {
    d.graphics()
        .expect("graphics")
        .create_offscreen_target(16, 16, PixelFormat::Rgba8Unorm)
        .expect("target")
}

fn buffer(d: &dyn Device) -> BufferHandle {
    d.memory()
        .allocate(16, BufferUsage::STORAGE)
        .expect("buffer")
}

/// 8 操作を 1 回ずつ呼び、（操作名, 結果）を返す。
fn call_state_ops(
    g: &dyn GraphicsOps,
    enc: &mut RenderEncoder,
    pipeline: &PipelineHandle,
    buf: &BufferHandle,
) -> OpResults {
    let viewport = Viewport {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
        min_depth: 0.0,
        max_depth: 1.0,
    };
    let rect = ScissorRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    };
    vec![
        ("set_pipeline", g.set_pipeline(enc, pipeline)),
        (
            "set_vertex_buffer",
            g.set_vertex_buffer(enc, 0, buf, 0, None),
        ),
        (
            "set_index_buffer",
            g.set_index_buffer(enc, buf, IndexFormat::Uint16, 0, None),
        ),
        ("set_immediates", g.set_immediates(enc, 0, &[1, 2, 3, 4])),
        ("set_viewport", g.set_viewport(enc, viewport)),
        ("set_scissor_rect", g.set_scissor_rect(enc, rect)),
        ("set_blend_constant", g.set_blend_constant(enc, [0.0; 4])),
        ("set_stencil_reference", g.set_stencil_reference(enc, 0)),
    ]
}

// REND-52
#[test]
fn pass_state_ops_are_unsupported_on_live_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    let results = call_state_ops(g, &mut enc, &pipeline(d.as_ref()), &buffer(d.as_ref()));
    assert_eq!(results.len(), 8);
    for (name, r) in results {
        assert!(
            matches!(r, Err(ContractError::Unsupported { op, .. }) if op == name),
            "{name}"
        );
    }
}

#[test]
fn pass_state_ops_return_encoder_rejection() {
    let a = device();
    let b = device();
    let foreign = target(b.as_ref());
    let ga = a.graphics().expect("graphics");
    let mut enc = ga.create_render_encoder(&foreign);
    assert!(matches!(
        enc.__backend_rejected(),
        Some(ContractError::DeviceMismatch)
    ));
    for (name, r) in call_state_ops(ga, &mut enc, &pipeline(a.as_ref()), &buffer(a.as_ref())) {
        assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{name}");
    }
}

#[test]
fn pass_state_ops_reject_destroyed_target() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    g.destroy_offscreen_target(t);
    for (name, r) in call_state_ops(g, &mut enc, &pipeline(d.as_ref()), &buffer(d.as_ref())) {
        assert!(
            matches!(r, Err(ContractError::InvalidArgument(_))),
            "{name}"
        );
    }
}

#[test]
fn set_pipeline_rejects_other_device_pipeline() {
    let a = device();
    let b = device();
    let g = a.graphics().expect("graphics");
    let t = target(a.as_ref());
    let mut enc = g.create_render_encoder(&t);
    let foreign = pipeline(b.as_ref());
    assert!(matches!(
        g.set_pipeline(&mut enc, &foreign),
        Err(ContractError::DeviceMismatch)
    ));
}

#[test]
fn pass_state_ops_do_not_consume_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    let _ = call_state_ops(g, &mut enc, &pipeline(d.as_ref()), &buffer(d.as_ref()));
    let _ = g.submit_render(enc, &[]);
}

/// 別の device で作った記録先を渡すと、8 操作すべてが `DeviceMismatch` を返し、記録先は持ち主の device で使い続けられる。
#[test]
fn pass_state_ops_reject_encoder_of_another_device() {
    let a = device();
    let b = device();
    let ga = a.graphics().expect("graphics");
    let gb = b.graphics().expect("graphics");
    let tb = target(b.as_ref());
    let mut enc = gb.create_render_encoder(&tb);
    assert!(enc.__backend_rejected().is_none());
    let pa = pipeline(a.as_ref());
    let ba = buffer(a.as_ref());
    for (name, r) in call_state_ops(ga, &mut enc, &pa, &ba) {
        assert!(matches!(r, Err(ContractError::DeviceMismatch)), "{name}");
    }
    let pb = pipeline(b.as_ref());
    let bb = buffer(b.as_ref());
    for (name, r) in call_state_ops(gb, &mut enc, &pb, &bb) {
        assert!(
            matches!(r, Err(ContractError::Unsupported { op, .. }) if op == name),
            "{name}"
        );
    }
}

/// `device_id` の device の配置。番号 0 に、動的なオフセットを持つ uniform の宣言が 1 つある。
fn bind_layout(device_id: u64) -> BindGroupLayout {
    let ty = BindingType::buffer_with_dynamic_offset(BufferBindingType::Uniform);
    let declarations = [BindingDeclaration::new(0, ShaderStageSet::VERTEX, ty)];
    BindGroupLayout::__backend_new(device_id, &BindGroupLayoutDescriptor::new(&declarations))
}

fn is_bind_group_unsupported(r: &Result<(), ContractError>) -> bool {
    matches!(
        r,
        Err(ContractError::Unsupported {
            op: "set_bind_group",
            backend: BackendKind::Vulkan,
        })
    )
}

// REND-51
/// どの番号と動的なオフセットの並びでも受理せず `Unsupported` を返し、記録先はその後も投入へ渡せる。
#[test]
fn set_bind_group_is_unsupported_on_a_live_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    let layout = bind_layout(d.generation());
    let group = BindGroup::__backend_new(d.generation(), &layout, &[]);
    let offsets: [&[u32]; 4] = [&[], &[256], &[1], &[0, u32::MAX]];
    for index in [0, 1, u32::MAX] {
        for dynamic_offsets in offsets {
            let r = g.set_bind_group(&mut enc, index, &group, dynamic_offsets);
            assert!(
                is_bind_group_unsupported(&r),
                "{index} {dynamic_offsets:?}: {r:?}"
            );
        }
    }
    assert!(g.submit_render(enc, &[]).is_ok());
}

/// 組か、組の配置のどちらかが別の device のものなら `DeviceMismatch`。
#[test]
fn set_bind_group_rejects_a_group_or_a_layout_of_another_device() {
    let a = device();
    let b = device();
    assert_ne!(a.generation(), b.generation());
    let g = a.graphics().expect("graphics");
    let t = target(a.as_ref());
    let mut enc = g.create_render_encoder(&t);
    let own = bind_layout(a.generation());
    let foreign = bind_layout(b.generation());
    for group in [
        BindGroup::__backend_new(b.generation(), &own, &[]),
        BindGroup::__backend_new(a.generation(), &foreign, &[]),
        BindGroup::__backend_new(b.generation(), &foreign, &[]),
    ] {
        let r = g.set_bind_group(&mut enc, 0, &group, &[0]);
        assert_eq!(r, Err(ContractError::DeviceMismatch));
    }
    let group = BindGroup::__backend_new(a.generation(), &own, &[]);
    let r = g.set_bind_group(&mut enc, 0, &group, &[0]);
    assert!(is_bind_group_unsupported(&r), "{r:?}");
}

/// 記録先の照らしが先で、使えない記録先では組を見ずにその記録先の答えを返す。
#[test]
fn set_bind_group_checks_the_encoder_before_the_group() {
    let a = device();
    let b = device();
    let ga = a.graphics().expect("graphics");
    let gb = b.graphics().expect("graphics");
    let own = bind_layout(a.generation());
    let foreign = bind_layout(b.generation());
    let own_group = BindGroup::__backend_new(a.generation(), &own, &[]);
    let foreign_group = BindGroup::__backend_new(b.generation(), &foreign, &[]);

    let target_a = target(a.as_ref());
    let mut destroyed = ga.create_render_encoder(&target_a);
    ga.destroy_offscreen_target(target_a);
    let target_b = target(b.as_ref());
    let mut rejected = ga.create_render_encoder(&target_b);
    let mut other = gb.create_render_encoder(&target_b);
    for group in [&own_group, &foreign_group] {
        let r = ga.set_bind_group(&mut destroyed, 0, group, &[0]);
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))), "{r:?}");
        let r = ga.set_bind_group(&mut rejected, 0, group, &[0]);
        assert_eq!(r, Err(ContractError::DeviceMismatch));
        let r = ga.set_bind_group(&mut other, 0, group, &[0]);
        assert_eq!(r, Err(ContractError::DeviceMismatch));
    }
}

/// 範囲つきの描画の 2 操作を、0 個・通常・和があふれる範囲で呼び、（操作名, 結果）を返す。
fn call_draw_ops(g: &dyn GraphicsOps, enc: &mut RenderEncoder) -> OpResults {
    let mut results = OpResults::new();
    for (first, count) in [(0, 0), (0, 3), (u32::MAX, u32::MAX)] {
        let range = DrawRange {
            first_vertex: first,
            vertex_count: count,
            first_instance: first,
            instance_count: count,
        };
        results.push(("draw_range", g.draw_range(enc, range)));
        let range = IndexedDrawRange {
            first_index: first,
            index_count: count,
            base_vertex: -1,
            first_instance: first,
            instance_count: count,
        };
        results.push(("draw_indexed", g.draw_indexed(enc, range)));
    }
    results
}

/// どの範囲でも受理せず `Unsupported` を返し、記録先はその後も投入へ渡せる。
#[test]
fn draw_ops_are_unsupported_on_a_live_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    for (name, r) in call_draw_ops(g, &mut enc) {
        assert!(
            matches!(
                r,
                Err(ContractError::Unsupported { op, backend: BackendKind::Vulkan }) if op == name
            ),
            "{name}: {r:?}"
        );
    }
    assert!(g.submit_render(enc, &[]).is_ok());
}

/// 拒否つきの記録先・別の device の記録先・描画先を破棄した記録先は、非対応より先にその答えを返す。
#[test]
fn draw_ops_check_the_encoder_first() {
    let a = device();
    let b = device();
    let ga = a.graphics().expect("graphics");
    let gb = b.graphics().expect("graphics");
    let target_b = target(b.as_ref());
    let mut rejected = ga.create_render_encoder(&target_b);
    let mut other = gb.create_render_encoder(&target_b);
    for encoder in [&mut rejected, &mut other] {
        for (name, r) in call_draw_ops(ga, encoder) {
            assert_eq!(r, Err(ContractError::DeviceMismatch), "{name}");
        }
    }
    let target_a = target(a.as_ref());
    let mut destroyed = ga.create_render_encoder(&target_a);
    ga.destroy_offscreen_target(target_a);
    for (name, r) in call_draw_ops(ga, &mut destroyed) {
        assert!(
            matches!(r, Err(ContractError::InvalidArgument(_))),
            "{name}: {r:?}"
        );
    }
}
