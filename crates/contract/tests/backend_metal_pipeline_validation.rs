//! Metal の背後実装が、検証を有効にした指定でパイプラインを作れることの、公開の口の試験（TASK-1570 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。作った状態が有効と読み戻せなければ、
//! 作成が失敗するので、この試験も落ちる。
#![cfg(all(feature = "shader-validation", target_os = "macos"))]

use std::io::Write;

use fandhe_silicon_contract::backend_metal::MetalDeviceProvider;
use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel};
use fandhe_silicon_core::debug_capability_key::PIPELINE_SHADER_VALIDATION;
use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, DType, OperandSpec, PipelineInput, PipelineShaderValidation,
};

const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void write_one(device uint *out [[buffer(0)]]) { out[0] = 1u; }\n";

#[test]
#[ignore = "requires a Metal device"]
fn metal_creates_validated_pipelines_where_the_key_is_available() {
    let device = match MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    }) {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    };
    let level = device.query(PIPELINE_SHADER_VALIDATION);
    let compute = device.compute().expect("compute ops");
    let input = || PipelineInput::Msl {
        source: KERNEL,
        entry_point: "write_one",
    };
    let layout = BindingLayout::new(vec![0]);
    let declared = [OperandSpec {
        slot: 0,
        dtype: DType::U32,
        shape: &[1],
        stride: &[1],
        alignment: 4,
    }];
    let enabled = PipelineShaderValidation::Enabled;
    let plain = compute.create_pipeline_with_validation(input(), &layout, enabled);
    let checked =
        compute.create_pipeline_checked_with_validation(input(), &layout, &declared, enabled);

    // 通った枝は、試験の出力の取り込みを受けない標準エラーへ直接書く。
    let supported = level == CapabilityLevel::S2;
    writeln!(
        std::io::stderr(),
        "pipeline shader validation: key={level:?} branch={}",
        if supported { "created" } else { "unsupported" }
    )
    .expect("write to stderr");

    if supported {
        if let Err(e) = plain {
            panic!("create_pipeline_with_validation: {e:?}");
        }
        if let Err(e) = checked {
            panic!("create_pipeline_checked_with_validation: {e:?}");
        }
    } else {
        let refused = |op| {
            Some(ContractError::Unsupported {
                op,
                backend: BackendKind::Metal,
            })
        };
        assert_eq!(plain.err(), refused("create_pipeline_with_validation"));
        assert_eq!(
            checked.err(),
            refused("create_pipeline_checked_with_validation")
        );
    }
}
