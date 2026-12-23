//! 実行時の検査の指定と、選択つきの WGSL の入力の扱いを確かめる（TASK-1684 のポインタ）。
//!
//! 試験用の device（`StubDevice`）と、背後実装ごとの受け付けの表を使う。機材には触れない。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, CacheKey, PipelineInput};
use fandhe_silicon_core::pipeline_input_kind::{
    __backend_check_pipeline_input, PipelineInputKind, accepted_pipeline_inputs,
};
use fandhe_silicon_core::shader_runtime_checks::{
    __backend_check_wgsl_options, ShaderRuntimeChecks, WgslOptions,
};
use fandhe_silicon_core::stub_device::StubDevice;

/// 2 つの有無の 4 組。
fn all_checks() -> [ShaderRuntimeChecks; 4] {
    let checked = ShaderRuntimeChecks::checked();
    [(true, true), (false, true), (true, false), (false, false)].map(|(bounds, loops)| {
        let checks = checked.with_bounds_checks(bounds).with_loop_bounding(loops);
        assert_eq!(
            (checks.bounds_checks(), checks.loop_bounding()),
            (bounds, loops)
        );
        checks
    })
}

fn input(checks: ShaderRuntimeChecks) -> PipelineInput<'static> {
    PipelineInput::WgslWithOptions {
        source: "source-text",
        entry_point: "entry-name",
        options: WgslOptions::new().with_runtime_checks(checks),
    }
}

fn stub(profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::Shared,
    })
}

#[test]
fn the_default_has_both_checks() {
    let checked = ShaderRuntimeChecks::checked();
    assert_eq!(ShaderRuntimeChecks::default(), checked);
    assert_eq!(WgslOptions::default(), WgslOptions::new());
    assert_eq!(WgslOptions::new().runtime_checks, checked);
    assert!(checked.bounds_checks() && checked.loop_bounding());
}

#[test]
fn the_four_values_are_distinct() {
    let all = all_checks();
    for (i, a) in all.iter().enumerate() {
        for (j, b) in all.iter().enumerate() {
            assert_eq!(a == b, i == j);
        }
    }
}

#[test]
fn disabling_loop_bounding_is_the_only_rejected_option() {
    for checks in all_checks() {
        let result = __backend_check_wgsl_options(&WgslOptions::new().with_runtime_checks(checks));
        if checks.loop_bounding() {
            assert_eq!(result, Ok(()));
        } else {
            assert!(matches!(result, Err(ContractError::InvalidCombination(_))));
        }
    }
}

#[test]
fn every_backend_table_refuses_the_input_whatever_the_options_are() {
    for backend in [
        BackendKind::Metal,
        BackendKind::Vulkan,
        BackendKind::Cuda,
        BackendKind::Dx12Compute,
        BackendKind::Gl,
    ] {
        assert!(!accepted_pipeline_inputs(backend).contains(PipelineInputKind::WgslWithOptions));
        for checks in all_checks() {
            assert_eq!(
                __backend_check_pipeline_input(backend, &input(checks)),
                Err(ContractError::Unsupported {
                    op: "create_pipeline",
                    backend,
                })
            );
        }
    }
}

#[test]
fn a_device_that_accepts_the_input_still_refuses_unbounded_loops() {
    let device = stub(Profile::ComputeOnly);
    let ops = device.compute().expect("compute");
    let layout = BindingLayout::new(Vec::new());
    let mut last = 0;
    for checks in all_checks() {
        let results = [
            ops.create_pipeline(input(checks), &layout),
            ops.create_pipeline_checked(input(checks), &layout, &[]),
            ops.create_pipeline_with_requirements(input(checks), &layout, &[]),
        ];
        for result in results {
            if checks.loop_bounding() {
                // 拒否は通し番号を進めないので、成功した分だけ 1 ずつ増える。
                last += 1;
                assert_eq!(result.expect("accepted").__backend_id(), last);
            } else {
                assert!(matches!(result, Err(ContractError::InvalidCombination(_))));
            }
        }
    }
    assert_eq!(last, 6);
}

#[cfg(feature = "graphics")]
#[test]
fn render_pipelines_refuse_unbounded_loops_in_either_stage() {
    let device = stub(Profile::Graphics);
    let gfx = device.graphics().expect("graphics");
    let layout = BindingLayout::new(Vec::new());
    let on = ShaderRuntimeChecks::checked();
    let off = on.with_loop_bounding(false);
    for (vs, fs) in [(on, on), (on, off), (off, on), (off, off)] {
        let results = [
            gfx.create_render_pipeline(input(vs), input(fs), &layout),
            gfx.create_render_pipeline_with_depth(
                input(vs),
                input(fs),
                &layout,
                fandhe_silicon_core::graphics::DepthFormat::Depth32Float,
            ),
            gfx.create_render_pipeline_with_requirements(input(vs), input(fs), &layout, &[]),
            gfx.create_render_pipeline_with_depth_and_requirements(
                input(vs),
                input(fs),
                &layout,
                fandhe_silicon_core::graphics::DepthFormat::Depth32Float,
                &[],
            ),
        ];
        for result in results {
            if vs.loop_bounding() && fs.loop_bounding() {
                assert!(result.is_ok());
            } else {
                assert!(matches!(result, Err(ContractError::InvalidCombination(_))));
            }
        }
    }
}

#[test]
fn the_bounds_checks_flag_separates_cache_keys() {
    let key = |checks: ShaderRuntimeChecks| CacheKey {
        source_hash: 1,
        compiler_id: "c",
        compiler_version: 1,
        target: "t",
        options_hash: 1,
        bounds_checked: checks.bounds_checks(),
        specialization_hash: 1,
        driver_version: None,
    };
    let checked = ShaderRuntimeChecks::checked();
    assert_ne!(key(checked), key(checked.with_bounds_checks(false)));
    assert_eq!(key(checked), key(checked.with_loop_bounding(false)));
}

#[test]
fn a_refusal_shows_neither_the_source_nor_the_entry_point() {
    let off = ShaderRuntimeChecks::checked().with_loop_bounding(false);
    let device = stub(Profile::ComputeOnly);
    let error = device
        .compute()
        .expect("compute")
        .create_pipeline(input(off), &BindingLayout::new(Vec::new()))
        .expect_err("refused");
    let text = format!("{error} {error:?}");
    assert!(!text.contains("source-text") && !text.contains("entry-name"));
}
