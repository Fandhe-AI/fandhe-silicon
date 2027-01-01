//! 検証を打ち消す変数の対象にしたパイプラインの作成の、device の要る試験（TASK-1570 のポインタ）。
//!
//! 打ち消しはパイプラインのラベルで指定する。公開の口のパイプラインはラベルを持たないので、記述子に
//! ラベルだけを足し、作成と読み戻しの照らしは公開の口と同じ関数を通す。

use super::super::*;
use super::validated_descriptor;
use fandhe_silicon_core::debug_capability_key::PIPELINE_SHADER_VALIDATION;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::execution::Binding;
use std::process::Command;
use std::time::Duration;

/// 子の役を渡す変数。無いとき `child` は何もしない。値が `detect` なら、作成が成功したときに投入もする。
const CHILD: &str = "FS_TEST_DISABLED_PIPELINE_CHILD";

const LABEL: &str = "fandhe_test_disabled_pipeline";

const OP: &str = "create_pipeline_with_validation";

/// 16 語の `src` の終わりより後ろの 1 語を読む。
const KERNEL: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void read_past_end(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = src[20];\n\
    }\n";

/// 範囲の外の読みを 1 回投入して、待った結果を返す。検証が入っていれば `ValidationFailed`。
fn submit_past_end(device: &MetalDevice, pipeline: &PipelineHandle) -> String {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let memory = device.memory();
    let src = memory.allocate(64, usage).expect("allocate");
    memory.upload(&src, 0, &[0; 64]).expect("upload");
    let dst = memory.allocate(4, usage).expect("allocate");
    let queue = device.queue();
    let mut encoder = queue.create_encoder();
    queue
        .dispatch(
            &mut encoder,
            pipeline,
            &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
            [1, 1, 1],
        )
        .expect("dispatch");
    let token = queue.submit(encoder, &[]).expect("submit");
    match queue.wait_blocking(token, Some(Duration::from_secs(10))) {
        Ok(()) => "no-report".to_owned(),
        Err(ContractError::ValidationFailed(_)) => "report".to_owned(),
        Err(other) => format!("{other:?}"),
    }
}

/// ラベル付きの記述子でパイプラインを作り、鍵の値と作成の結果を 1 行で出力する。合否は親が決める。
#[test]
#[ignore = "touches the Metal device; started by the other test of this module"]
fn child() {
    let Some(role) = std::env::var_os(CHILD) else {
        return;
    };
    let native = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = native.newCommandQueue().expect("queue");
    let device = MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes: 1 << 20,
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        native,
        queue,
    );
    let level = device.query(PIPELINE_SHADER_VALIDATION);
    // 読み戻しは、鍵が `S2` の device でだけ呼べる。
    assert_eq!(level, CapabilityLevel::S2);
    let created = device.create_pipeline_by(
        PipelineInput::Msl {
            source: KERNEL,
            entry_point: "read_past_end",
        },
        &BindingLayout::new(vec![0, 1]),
        PipelineOrigin::Caller,
        true,
        |function| {
            let descriptor = validated_descriptor(function);
            descriptor.setLabel(Some(&NSString::from_str(LABEL)));
            device.create_read_back_state(OP, &descriptor)
        },
    );
    let outcome = match created {
        Ok(handle) if role == "detect" => {
            let handle = device.note_validated(handle);
            format!("created dispatch={}", submit_past_end(&device, &handle))
        }
        Ok(_) => "created".to_owned(),
        Err(e) => format!("{e:?}"),
    };
    println!("disabled: key={level:?} result={outcome}");
}

/// 検証の変数を `variables` だけにした子を流し、子が出力した行を返す。このプロセスの環境は書き換えない。
fn line_of_a_child(role: &str, variables: &[(&str, &str)]) -> String {
    let (_, module) = module_path!().split_once("::").expect("module path");
    let mut command = Command::new(std::env::current_exe().expect("current_exe"));
    command
        .arg("--ignored")
        .arg("--exact")
        .arg(format!("{module}::child"))
        .args(["--test-threads=1", "--nocapture"]);
    for (name, _) in std::env::vars_os() {
        let text = name.to_string_lossy();
        if text.starts_with("MTL_SHADER_VALIDATION") || text.starts_with("MTL_DEBUG_LAYER") {
            command.env_remove(&name);
        }
    }
    command.env(CHILD, role).envs(variables.iter().copied());
    let output = command.output().expect("spawn the child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{variables:?}: {}: {stdout}\n{stderr}",
        output.status
    );
    let start = stdout
        .find("disabled: ")
        .unwrap_or_else(|| panic!("{variables:?}: no result line: {stdout}"));
    let line = stdout[start..].lines().next().expect("the result line");
    line.to_owned()
}

/// 打ち消しの対象にしたパイプラインの作成は、公開の口と同じ `BackendFailure`。対象にしなければ成功する。
#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn a_pipeline_disabled_by_label_is_rejected() {
    let on = ("MTL_SHADER_VALIDATION", "1");
    let disable = ("MTL_SHADER_VALIDATION_DISABLE_PIPELINES", LABEL);
    let none = ("MTL_SHADER_VALIDATION_DEFAULT_STATE", "none");
    let disabled = line_of_a_child("detect", &[on, disable]);
    // 打ち消しの一覧は既定の状態が `all` のときの指定で、`none` のときの結果は定まらないので、残すだけにする。
    let disabled_with_none = line_of_a_child("create", &[on, disable, none]);
    let control = line_of_a_child("create", &[on]);
    println!("all: {disabled}\nnone: {disabled_with_none}\ncontrol: {control}");

    assert_eq!(control, "disabled: key=S2 result=created");
    // 読み戻した値は固定しない。打ち消されたときの値は、ここでは照らさない。
    let refused = format!(
        "disabled: key=S2 result=BackendFailure {{ op: {OP:?}, backend: Metal, detail: \"shader validation of the created pipeline reads back as "
    );
    assert!(disabled.starts_with(&refused), "{disabled}");
}
