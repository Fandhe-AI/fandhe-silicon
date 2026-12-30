//! Metal の背後実装が、検証を有効にした指定でパイプラインを作れることの、公開の口の試験（TASK-1570 のポインタ）。
//!
//! device に触るので `#[ignore]` を付け、`--ignored` のときだけ走る。鍵が `S2` の device では作成が成功し、
//! `Unsupported` の device では作成も `Unsupported`。
//!
//! 鍵の値は、プロセスの開始の前に付けた Metal の検証の変数で変わる。変数の有無による違いは、変数を
//! 付けた子のプロセスと付けない子のプロセスで照らす。このプロセスの環境は書き換えない。
#![cfg(all(feature = "shader-validation", target_os = "macos"))]

use std::io::Write;
use std::process::Command;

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

/// 子の役を渡す変数。無いとき `child` は何もしない。
const CHILD: &str = "FS_TEST_VALIDATION_KEY_CHILD";

/// 子の本体。device を開き、鍵の値と、指定した作成の結果が合うことを照らして、鍵の値を出力する。
#[test]
#[ignore = "requires a Metal device; started by the test of the validation variable"]
fn child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let device = MetalDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    });
    let device = match device {
        Ok(d) => d,
        Err(e) => panic!("request failed: {e:?}"),
    };
    let level = device.query(PIPELINE_SHADER_VALIDATION);
    let created = device
        .compute()
        .expect("compute ops")
        .create_pipeline_with_validation(
            PipelineInput::Msl {
                source: KERNEL,
                entry_point: "write_one",
            },
            &BindingLayout::new(vec![0]),
            PipelineShaderValidation::Enabled,
        )
        .map(drop);
    let refused = Err(ContractError::Unsupported {
        op: "create_pipeline_with_validation",
        backend: BackendKind::Metal,
    });
    match level {
        CapabilityLevel::S2 => assert_eq!(created, Ok(())),
        _ => assert_eq!(created, refused),
    }
    println!("key={level:?}");
}

/// 変数を `variables` だけにした子を流し、子が出力した鍵の値の行を返す。
fn key_of_a_child(variables: &[(&str, &str)]) -> String {
    let mut command = Command::new(std::env::current_exe().expect("current_exe"));
    command.args(["--ignored", "--exact", "child", "--nocapture"]);
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("MTL_SHADER_VALIDATION") || text.starts_with("MTL_DEBUG_LAYER") {
            command.env_remove(&name);
        }
    }
    command.env(CHILD, "1").envs(variables.iter().copied());
    let output = command.output().expect("spawn the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{variables:?}: {:?}: {stdout}",
        output.status
    );
    let start = stdout
        .find("key=")
        .unwrap_or_else(|| panic!("{variables:?}: no key line: {stdout}"));
    let line = stdout[start..].lines().next().expect("the line of the key");
    line.to_owned()
}

/// Apple6 以降で macOS 15 以降の device で流す。`MTL_SHADER_VALIDATION=1` を付けたプロセスでは鍵が `S2`、
/// 付けないプロセスでは `Unsupported`。
#[test]
#[ignore = "requires a Metal device with Apple6 and macOS 15 or later"]
fn the_key_follows_the_validation_variable_of_the_process() {
    let on = [("MTL_SHADER_VALIDATION", "1")];
    let designated_only = [
        ("MTL_SHADER_VALIDATION", "1"),
        ("MTL_SHADER_VALIDATION_DEFAULT_STATE", "none"),
    ];
    assert_eq!(key_of_a_child(&on), "key=S2");
    assert_eq!(key_of_a_child(&designated_only), "key=S2");
    assert_eq!(key_of_a_child(&[]), "key=Unsupported");
}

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
