//! feature `test-support` と `graphics` の試験用の device で、デバッグ用のマーカーとグループの
//! 3 操作の返しを公開のパスだけで確かめる統合テスト（TASK-840）。
//!
//! `backend` は `BackendKind::Vulkan`、所有形態は `DeviceOwnership::ProductIndependent` に固定する。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::graphics::{GraphicsOps, PixelFormat, RenderEncoder};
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

fn target(d: &dyn Device) -> RenderTargetHandle {
    d.graphics()
        .expect("graphics")
        .create_offscreen_target(16, 16, PixelFormat::Rgba8Unorm)
        .expect("target")
}

/// push → marker → pop の順に 1 回ずつ呼び、（操作名, 結果）を返す。
fn call_debug_ops(g: &dyn GraphicsOps, enc: &mut RenderEncoder) -> OpResults {
    vec![
        ("push_debug_group", g.push_debug_group(enc, "group")),
        ("insert_debug_marker", g.insert_debug_marker(enc, "marker")),
        ("pop_debug_group", g.pop_debug_group(enc)),
    ]
}

fn is_invalid<T>(r: &Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

#[test]
fn debug_ops_succeed_on_live_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    for (name, r) in call_debug_ops(g, &mut enc) {
        assert_eq!(r, Ok(()), "{name}");
    }
    assert_eq!(g.push_debug_group(&mut enc, "a"), Ok(()));
    assert_eq!(g.push_debug_group(&mut enc, "b"), Ok(()));
    assert_eq!(g.pop_debug_group(&mut enc), Ok(()));
    assert_eq!(g.pop_debug_group(&mut enc), Ok(()));
}

#[test]
fn pop_without_push_is_invalid_argument() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    assert!(is_invalid(&g.pop_debug_group(&mut enc)));
}

#[test]
fn nul_label_is_rejected_without_changing_count() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    assert_eq!(g.push_debug_group(&mut enc, "a"), Ok(()));
    assert!(is_invalid(&g.push_debug_group(&mut enc, "a\0b")));
    assert!(is_invalid(&g.insert_debug_marker(&mut enc, "m\0")));
    assert_eq!(g.pop_debug_group(&mut enc), Ok(()));
    assert!(is_invalid(&g.pop_debug_group(&mut enc)));
}

#[test]
fn debug_ops_reject_other_device_encoder() {
    let a = device();
    let b = device();
    let foreign = target(b.as_ref());
    let ga = a.graphics().expect("graphics");
    let mut enc = ga.create_render_encoder(&foreign);
    for (name, r) in call_debug_ops(ga, &mut enc) {
        assert_eq!(r, Err(ContractError::DeviceMismatch), "{name}");
    }
}

#[test]
fn debug_ops_reject_destroyed_target_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    g.destroy_offscreen_target(t);
    let results = call_debug_ops(g, &mut enc);
    let first = results[0].1.clone();
    assert!(is_invalid(&first));
    for (name, r) in &results {
        assert_eq!(*r, first, "{name}");
        assert!(
            !matches!(r, Err(ContractError::Unsupported { .. })),
            "{name}"
        );
    }
}

#[test]
fn debug_ops_do_not_consume_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t = target(d.as_ref());
    let mut enc = g.create_render_encoder(&t);
    let _ = call_debug_ops(g, &mut enc);
    let _ = g.submit_render(enc, &[]);
}

#[test]
fn group_counts_are_independent_per_encoder() {
    let d = device();
    let g = d.graphics().expect("graphics");
    let t1 = target(d.as_ref());
    let t2 = target(d.as_ref());
    let mut a = g.create_render_encoder(&t1);
    let mut b = g.create_render_encoder(&t2);
    assert_eq!(g.push_debug_group(&mut a, "a"), Ok(()));
    assert!(is_invalid(&g.pop_debug_group(&mut b)));
    assert_eq!(g.pop_debug_group(&mut a), Ok(()));
}
