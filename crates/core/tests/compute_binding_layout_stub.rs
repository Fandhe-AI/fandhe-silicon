//! feature `test-support` の試験用の device で、compute のパイプラインから `BindingLayout` を取り出す操作の
//! 型と返し（TASK-778）を、公開のパスだけで確かめる統合テスト。GPU は要らない。
//!
//! `backend` は `BackendKind::Vulkan`、所有形態は `DeviceOwnership::ProductIndependent` に固定する。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, DType, OperandSpec, PipelineHandle, PipelineInput,
};
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::stub_device::StubDeviceProvider;

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile: Profile::Graphics,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device")
}

fn compute(d: &dyn Device) -> &dyn ComputeOps {
    d.compute().expect("compute")
}

fn input() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "",
        entry_point: "main",
    }
}

fn pipeline(d: &dyn Device, slots: &[u32]) -> PipelineHandle {
    compute(d)
        .create_pipeline(input(), &BindingLayout::new(slots.to_vec()))
        .expect("pipeline")
}

/// 拒否が、操作の名前と未知のパイプラインであることを載せた `InvalidArgument` であること。
fn assert_unknown(r: Result<BindingLayout, ContractError>) {
    match r {
        Err(ContractError::InvalidArgument(message)) => {
            assert!(message.contains("pipeline_binding_layout"), "{message}");
            assert!(message.contains("unknown pipeline"), "{message}");
        }
        other => panic!("{other:?}"),
    }
}

/// 作る操作のどれで作っても、渡した配置と等しい値が返る。slot の順・重なり・空も変えない。
fn check_every_create_operation(d: &dyn Device) {
    let c = compute(d);
    let layouts = [
        BindingLayout::new(vec![5, 2, 2]),
        BindingLayout::new(vec![7, 3]),
        BindingLayout::new(vec![]),
        BindingLayout::new(vec![u32::MAX]),
    ];
    // `create_pipeline_checked` 系は、配置の並びに合う宣言を渡して通す。
    let spec = |slot| OperandSpec {
        slot,
        dtype: DType::F32,
        shape: &[4],
        stride: &[1],
        alignment: 4,
    };
    let declared = [spec(7), spec(3)];
    let pipelines = [
        c.create_pipeline(input(), &layouts[0]),
        c.create_pipeline_checked(input(), &layouts[1], &declared),
        c.create_pipeline_with_requirements(input(), &layouts[2], &[]),
        c.create_pipeline_checked_with_requirements(input(), &layouts[3], &[spec(u32::MAX)], &[]),
    ]
    .map(|p| p.expect("pipeline"));
    // 全部を作った後に、作った順と逆の順で引く。
    for (pipeline, layout) in pipelines.iter().zip(&layouts).rev() {
        assert_eq!(c.pipeline_binding_layout(pipeline).as_ref(), Ok(layout));
    }
}

#[test]
fn binding_layout_op_signature_has_listed_types() {
    let _: fn(&dyn ComputeOps, &PipelineHandle) -> Result<BindingLayout, ContractError> =
        |c, p| c.pipeline_binding_layout(p);
}

#[test]
fn every_create_operation_keeps_its_layout() {
    check_every_create_operation(device().as_ref());
}

/// 返る値は写しで、渡した値と返した値を書き換えても次の答えは変わらない。
#[test]
fn the_returned_layout_is_a_copy() {
    let d = device();
    let c = compute(d.as_ref());
    let mut given = BindingLayout::new(vec![3, 4]);
    let pipeline = c.create_pipeline(input(), &given).expect("pipeline");
    given.slots.push(9);
    let mut first = c.pipeline_binding_layout(&pipeline).expect("layout");
    assert_eq!(first.slots, [3, 4]);
    first.slots.clear();
    for _ in 0..2 {
        let again = c.pipeline_binding_layout(&pipeline).expect("layout");
        assert_eq!(again.slots, [3, 4]);
    }
}

/// 別の device のパイプラインは、番号がこの device の表にあっても無くても `DeviceMismatch`。
#[test]
fn a_pipeline_of_another_device_is_rejected_first() {
    let a = device();
    let b = device();
    let own = pipeline(a.as_ref(), &[1]);
    let foreign = pipeline(b.as_ref(), &[2]);
    assert_eq!(own.__backend_id(), foreign.__backend_id());
    let ca = compute(a.as_ref());
    let unknown = PipelineHandle::__backend_new(u64::MAX, b.generation());
    for pipeline in [&foreign, &unknown] {
        assert_eq!(
            ca.pipeline_binding_layout(pipeline),
            Err(ContractError::DeviceMismatch)
        );
    }
    let layout = ca.pipeline_binding_layout(&own).expect("layout");
    assert_eq!(layout.slots, [1]);
}

/// 作っていない番号の印は `InvalidArgument`。
#[test]
fn a_pipeline_that_was_not_created_is_rejected() {
    let d = device();
    let made = pipeline(d.as_ref(), &[1]);
    let next = made.__backend_id() + 1;
    for id in [0, next, next + 1, u64::MAX] {
        let forged = PipelineHandle::__backend_new(id, d.generation());
        assert_unknown(compute(d.as_ref()).pipeline_binding_layout(&forged));
    }
}

/// 描画のパイプラインは compute の表に無いので `InvalidArgument`。
#[cfg(feature = "graphics")]
#[test]
fn a_render_pipeline_is_rejected() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let layout = BindingLayout::new(vec![8]);
    let made = pipeline(d.as_ref(), &[1]);
    let render = g
        .create_render_pipeline(input(), input(), &layout)
        .expect("render pipeline");
    assert_ne!(made.__backend_id(), render.__backend_id());
    assert_unknown(compute(d.as_ref()).pipeline_binding_layout(&render));
}

/// 包む型を通しても、値と失敗は中の device と同じ。
#[test]
fn the_scoped_wrapper_returns_the_same_answers() {
    let d = __backend_scoped(device());
    check_every_create_operation(d.as_ref());
    check_rejections_through(d.as_ref());
}

#[cfg(feature = "api-validation")]
#[test]
fn the_validation_layer_returns_the_same_answers() {
    let d = fandhe_silicon_core::validation_layer::ValidationLayer::new(device());
    check_every_create_operation(&d);
    check_rejections_through(&d);
}

fn check_rejections_through(d: &dyn Device) {
    let other = device();
    let foreign = pipeline(other.as_ref(), &[2]);
    assert_eq!(
        compute(d).pipeline_binding_layout(&foreign),
        Err(ContractError::DeviceMismatch)
    );
    let forged = PipelineHandle::__backend_new(u64::MAX, d.generation());
    assert_unknown(compute(d).pipeline_binding_layout(&forged));
}
