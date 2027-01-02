//! 描画の比較の wgpu の腕（`draw_gate`。TASK-855 のポインタ）の試験。
//!
//! WGSL の解析・検証、描画の並び、要る機能の判定、bin の誤用は device を使わない。
//! 描く試験は device が要るので `#[ignore]`。

use std::process::{Command, Output};

use baseline_wgpu_gemm_arm::draw_gate::{
    DRAW_GATE_FRAGMENT_ENTRY, DRAW_GATE_INDIRECT_STRIDE, DRAW_GATE_VERTEX_ENTRIES, DRAW_GATE_WGSL,
    DrawPlan, WgpuDrawArm, adapter_meets_requirements, instance_flags, required_features,
    run_draw_gate,
};
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_DATA_STRIDE, DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT, DRAW_GATE_VALIDATION_ENVS,
    DRAW_GATE_WIDTH, DrawGateArm, DrawGateRow, DrawGateValidation, draw_gate_color,
    draw_gate_vertex_bytes,
};
use wgpu::naga::ShaderStage;
use wgpu::naga::valid::{Capabilities, ValidationFlags, Validator};

#[test]
fn wgsl_passes_without_capabilities_and_has_the_three_entries() {
    let module = wgpu::naga::front::wgsl::parse_str(DRAW_GATE_WGSL).expect("parse");
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .expect("validate");
    let entries: Vec<_> = module
        .entry_points
        .iter()
        .map(|e| (e.stage, e.name.as_str()))
        .collect();
    assert_eq!(
        entries,
        [
            (ShaderStage::Vertex, DRAW_GATE_VERTEX_ENTRIES[0]),
            (ShaderStage::Vertex, DRAW_GATE_VERTEX_ENTRIES[1]),
            (ShaderStage::Fragment, DRAW_GATE_FRAGMENT_ENTRY),
        ]
    );
    for expected in [
        format!("i % {DRAW_GATE_WIDTH}u"),
        format!("i / {DRAW_GATE_WIDTH}u"),
        format!("pixel.x / {DRAW_GATE_WIDTH}.0"),
        format!("pixel.y / {DRAW_GATE_HEIGHT}.0"),
    ] {
        assert!(DRAW_GATE_WGSL.contains(&expected), "{expected}");
    }
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_ne_bytes(bytes[offset..offset + 4].try_into().expect("word"))
}

/// 選んだパイプライン・頂点の印・開始の instance で引くデータから作る色が、正解の色になる。
/// 開始の instance は、直の描画の値と間接描画の引数の両方で確かめる。
#[test]
fn planned_inputs_produce_the_reference_color() {
    const SAMPLE: u32 = 32;
    for row in DrawGateRow::ALL {
        let plan = DrawPlan::new(row).expect("plan");
        let indirect = plan.indirect_bytes().expect("indirect");
        for frame in 0..DRAW_GATE_FRAME_COUNT {
            let mut data = row.initial_data_bytes().expect("data");
            let head = row.frame_data_bytes(frame).expect("frame data");
            data[..head.len()].copy_from_slice(&head);
            for index in (0..SAMPLE).chain(row.draws() - SAMPLE..row.draws()) {
                let group = plan
                    .groups()
                    .iter()
                    .find(|g| g.draws.contains(&index))
                    .expect("group");
                let vertices =
                    draw_gate_vertex_bytes(u32::try_from(group.vertex_buffer).expect("mark"));
                let pipeline = u32::try_from(group.pipeline).expect("pipeline");
                let combo = u8::try_from(pipeline | word(&vertices, 8) << 1).expect("combo");
                let draw = index as usize;
                let direct = plan.first_instances()[draw];
                let from_args = word(&indirect, draw * DRAW_GATE_INDIRECT_STRIDE + 12);
                for first_instance in [direct, from_args] {
                    let entry = first_instance as usize * DRAW_GATE_DATA_STRIDE;
                    let color = draw_gate_color(
                        word(&data, entry),
                        combo,
                        u8::try_from(word(&data, entry + 4)).expect("dyn"),
                    );
                    assert_eq!(
                        color,
                        row.color(index, frame),
                        "{} frame {frame} draw {index}",
                        row.name()
                    );
                }
            }
        }
    }
}

#[test]
fn groups_cover_every_draw_and_keep_one_state() {
    for row in DrawGateRow::ALL {
        let plan = DrawPlan::new(row).expect("plan");
        let mut next = 0;
        for group in plan.groups() {
            assert_eq!(group.draws.start, next, "{}", row.name());
            assert!(group.draws.end > next, "{}", row.name());
            for index in group.draws.clone() {
                assert_eq!(
                    (
                        usize::from(row.pipeline_index(index)),
                        usize::from(row.vertex_buffer_index(index))
                    ),
                    (group.pipeline, group.vertex_buffer),
                    "{} draw {index}",
                    row.name()
                );
            }
            next = group.draws.end;
        }
        assert_eq!(next, row.draws());
        assert_eq!(plan.first_instances().len(), row.draws() as usize);

        let indirect = plan.indirect_bytes().expect("indirect");
        assert_eq!(
            indirect.len(),
            row.draws() as usize * DRAW_GATE_INDIRECT_STRIDE
        );
        let (args, _) = indirect.as_chunks::<DRAW_GATE_INDIRECT_STRIDE>();
        for (arg, &first_instance) in args.iter().zip(plan.first_instances()) {
            let words = [word(arg, 0), word(arg, 4), word(arg, 8), word(arg, 12)];
            assert_eq!(words, [3, 1, 0, first_instance], "{}", row.name());
        }
    }
}

#[test]
fn only_the_three_wgpu_arm_names_are_accepted() {
    for (name, arm) in [
        ("W1", DrawGateArm::W1),
        ("W2", DrawGateArm::W2),
        ("W3", DrawGateArm::W3),
    ] {
        assert_eq!(
            WgpuDrawArm::from_name(name).map(WgpuDrawArm::arm),
            Some(arm)
        );
    }
    for name in ["", "w1", "B", "D-plain", "W4"] {
        assert_eq!(WgpuDrawArm::from_name(name), None, "{name}");
    }
}

#[test]
fn validation_decides_the_instance_flags() {
    assert_eq!(
        instance_flags(DrawGateValidation::Enabled),
        wgpu::InstanceFlags::debugging()
    );
    assert_eq!(
        instance_flags(DrawGateValidation::Disabled),
        wgpu::InstanceFlags::empty()
    );
}

#[test]
fn each_missing_requirement_is_rejected() {
    use wgpu::DownlevelFlags as D;

    let common = D::VERTEX_STORAGE | D::BASE_VERTEX;
    let all = common | D::INDIRECT_EXECUTION;
    let features = wgpu::Features::INDIRECT_FIRST_INSTANCE;
    for arm in WgpuDrawArm::ALL {
        assert!(adapter_meets_requirements(arm, features, all), "{arm:?}");
        for missing in [D::VERTEX_STORAGE, D::BASE_VERTEX] {
            assert!(
                !adapter_meets_requirements(arm, features, all - missing),
                "{arm:?} {missing:?}"
            );
        }
    }
    for arm in [WgpuDrawArm::W1, WgpuDrawArm::W2] {
        assert_eq!(required_features(arm), wgpu::Features::empty());
        assert!(adapter_meets_requirements(
            arm,
            wgpu::Features::empty(),
            common
        ));
    }
    assert_eq!(required_features(WgpuDrawArm::W3), features);
    assert!(!adapter_meets_requirements(
        WgpuDrawArm::W3,
        wgpu::Features::empty(),
        all
    ));
    assert!(!adapter_meets_requirements(
        WgpuDrawArm::W3,
        features,
        common
    ));
}

/// 検証の環境変数を全部消してから、`envs` だけを設定して bin を流す。
///
/// 正しい腕の名前と、正しい検証の指定を一緒に渡すと device に触れるので、その組では呼ばない。
fn run_bin(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_draw-gate-wgpu"));
    command.args(args);
    for name in DRAW_GATE_VALIDATION_ENVS {
        command.env_remove(name);
    }
    command.envs(envs.iter().copied());
    command.output().expect("spawn the bin")
}

fn assert_refused(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty(), "stdout must stay empty");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn bin_refuses_wrong_arguments_without_echo() {
    for args in [
        &[][..],
        &["W1", "W2"],
        &[""],
        &["w1"],
        &["no-such-arm"],
        &["B"],
        &["D-plain"],
    ] {
        let err = assert_refused(&run_bin(args, &[]));
        assert!(err.starts_with("usage:"), "{args:?}: {err}");
        assert!(!err.contains("no-such-arm"));
    }
}

#[test]
fn bin_refuses_a_partial_or_unknown_validation_setting_without_echo() {
    let partial = (DRAW_GATE_VALIDATION_ENVS[0], "1");
    let unknown = (DRAW_GATE_VALIDATION_ENVS[0], "not-a-setting");
    for env in [partial, unknown] {
        let err = assert_refused(&run_bin(&["W1"], &[env]));
        assert!(err.starts_with("error:"), "{err}");
        assert!(!err.contains("not-a-setting"));
    }
}

#[test]
#[ignore = "needs a Metal or Vulkan adapter"]
fn every_arm_matches_the_reference_on_one_row() {
    let validation =
        DrawGateValidation::from_values(&DRAW_GATE_VALIDATION_ENVS.map(std::env::var_os))
            .expect("validation setting");
    let row = DrawGateRow::from_name("n1000_s10_d10").expect("row");
    for arm in WgpuDrawArm::ALL {
        let results = run_draw_gate(arm, validation, &[row]).expect("draw");
        let frames: Vec<u32> = results.iter().map(|(record, _)| record.frame()).collect();
        assert_eq!(frames, [0, 1, 2, 3], "{arm:?}");
        for (record, comparison) in &results {
            println!("{record}");
            assert!(comparison.is_match(), "{arm:?} frame {}", record.frame());
        }
    }
}
