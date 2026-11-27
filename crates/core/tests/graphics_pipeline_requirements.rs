//! 試験用の device の描画の口の、能力の要求を受ける 2 つの作る操作と、`draw`・`draw_ex` の要求の当て直しを、
//! 外の crate から公開のパスだけで確かめる統合テスト（TASK-2961 のポインタ）。
//!
//! 作る操作が宣言を照らして能力の問合せの値に当て、印に要求の列を持たせること、拒否で通し番号が進まないこと、
//! `draw`・`draw_ex` が既存の照らしの後に印の要求の列を当て直すことを固定する。

use fandhe_silicon_core::capability::{
    API_DEVICE_CREATE_SAMPLER, API_DEVICE_CREATE_TEXTURE, BackendKind, CapabilityLevel, FeatureId,
};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::graphics::{DepthFormat, GraphicsOps, PixelFormat};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

use CapabilityLevel::{S0, S1, S2, S3, Unsupported};

const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];
const OTHER: FeatureId = FeatureId("feature:test-requirement-other");

fn device_for(backend: BackendKind) -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

fn req(feature: FeatureId, required: CapabilityLevel) -> Requirement {
    Requirement { feature, required }
}

fn source() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "",
        entry_point: "main",
    }
}

fn insufficient(
    feature: FeatureId,
    required: CapabilityLevel,
    actual: CapabilityLevel,
) -> ContractError {
    ContractError::CapabilityInsufficient {
        feature,
        required,
        actual,
    }
}

/// 2 つの作る操作を同じ宣言で呼ぶ。
fn create_both(
    g: &dyn GraphicsOps,
    list: &[Requirement],
) -> [Result<PipelineHandle, ContractError>; 2] {
    let layout = BindingLayout::new(vec![]);
    [
        g.create_render_pipeline_with_requirements(source(), source(), &layout, list),
        g.create_render_pipeline_with_depth_and_requirements(
            source(),
            source(),
            &layout,
            DepthFormat::Depth32Float,
            list,
        ),
    ]
}

/// 作った描画先の記録先で `draw`・`draw_ex` を呼ぶ。
fn draw_both(d: &dyn Device, p: &PipelineHandle) -> [Result<(), ContractError>; 2] {
    let g = d.graphics().expect("graphics");
    let buf = d.memory().allocate(16, BufferUsage::STORAGE).expect("buf");
    let target = g
        .create_offscreen_target(16, 16, PixelFormat::Rgba8Unorm)
        .expect("target");
    let mut render = g.create_render_encoder(&target);
    [
        g.draw(&mut render, p, &buf, 3),
        g.draw_ex(&mut render, p, &buf, 3, &[]),
    ]
}

#[test]
fn stub_render_pipelines_hold_the_merged_requirements() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let g = d.graphics().expect("graphics");
        let list = [
            req(API_DEVICE_CREATE_SAMPLER, S1),
            req(API_DEVICE_CREATE_TEXTURE, S1),
            req(API_DEVICE_CREATE_SAMPLER, S2),
        ];
        for r in create_both(g, &list) {
            let p = r.expect("pipeline");
            assert_eq!(
                p.__backend_requirements(),
                &[
                    req(API_DEVICE_CREATE_SAMPLER, S2),
                    req(API_DEVICE_CREATE_TEXTURE, S1)
                ],
                "{backend:?}"
            );
            assert_eq!(p.__backend_device_id(), d.generation());
        }
        for r in create_both(g, &[]) {
            assert!(r.expect("pipeline").__backend_requirements().is_empty());
        }
    }
}

#[test]
fn stub_render_pipeline_rejections_do_not_advance_the_serial() {
    let d = device_for(BackendKind::Metal);
    let g = d.graphics().expect("graphics");
    let layout = BindingLayout::new(vec![]);
    let before = g
        .create_render_pipeline(source(), source(), &layout)
        .expect("pipeline");
    for r in create_both(g, &[req(API_DEVICE_CREATE_TEXTURE, S3)]) {
        assert_eq!(
            r.unwrap_err(),
            insufficient(API_DEVICE_CREATE_TEXTURE, S3, S2)
        );
    }
    for r in create_both(g, &[req(API_DEVICE_CREATE_TEXTURE, S1), req(OTHER, S1)]) {
        assert_eq!(r.unwrap_err(), insufficient(OTHER, S1, Unsupported));
    }
    for bad in [S0, Unsupported] {
        for r in create_both(g, &[req(OTHER, bad)]) {
            assert!(
                matches!(r, Err(ContractError::InvalidArgument(_))),
                "{bad:?}"
            );
        }
    }
    let after = g
        .create_render_pipeline(source(), source(), &layout)
        .expect("pipeline");
    assert_eq!(after.__backend_id(), before.__backend_id() + 1);
}

#[test]
fn stub_draw_rechecks_the_pipeline_requirements() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let g = d.graphics().expect("graphics");
        let [met, _] = create_both(g, &[req(API_DEVICE_CREATE_TEXTURE, S2)]);
        let met = met.expect("pipeline");
        let [a, b] = draw_both(&*d, &met);
        assert!(
            matches!(a, Err(ContractError::Unsupported { op: "draw", .. })),
            "{a:?}"
        );
        assert!(
            matches!(b, Err(ContractError::Unsupported { op: "draw_ex", .. })),
            "{b:?}"
        );
        let forged = PipelineHandle::__backend_new_with_requirements(
            1,
            d.generation(),
            vec![req(API_DEVICE_CREATE_TEXTURE, S3), req(OTHER, S1)],
        );
        for r in draw_both(&*d, &forged) {
            assert_eq!(
                r.unwrap_err(),
                insufficient(API_DEVICE_CREATE_TEXTURE, S3, S2),
                "{backend:?}"
            );
        }
    }
}

#[test]
fn stub_draw_checks_the_device_before_the_pipeline_requirements() {
    let d = device_for(BackendKind::Vulkan);
    let forged = PipelineHandle::__backend_new_with_requirements(
        1,
        d.generation().wrapping_add(1_000_000),
        vec![req(OTHER, S1)],
    );
    for r in draw_both(&*d, &forged) {
        assert_eq!(r.unwrap_err(), ContractError::DeviceMismatch);
    }
}

#[test]
fn stub_set_pipeline_does_not_recheck_the_pipeline_requirements() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let g = d.graphics().expect("graphics");
        let forged = PipelineHandle::__backend_new_with_requirements(
            1,
            d.generation(),
            vec![req(API_DEVICE_CREATE_TEXTURE, S3), req(OTHER, S1)],
        );
        let target = g
            .create_offscreen_target(16, 16, PixelFormat::Rgba8Unorm)
            .expect("target");
        let mut render = g.create_render_encoder(&target);
        let r = g.set_pipeline(&mut render, &forged);
        assert!(
            matches!(
                r,
                Err(ContractError::Unsupported {
                    op: "set_pipeline",
                    ..
                })
            ),
            "{backend:?}: {r:?}"
        );
    }
}
