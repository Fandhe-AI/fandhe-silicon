//! 描画の比較の、Metal を直に呼ぶ腕（`draw_gate`。TASK-855 のポインタ）の試験。
//!
//! どの試験も device を使わないので、どの OS でも流れる。MSL のコンパイルと描画はここでは確かめない。

use std::process::{Command, Output};

use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_DATA_STRIDE, DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT, DRAW_GATE_VALIDATION_ENVS,
    DRAW_GATE_VERTEX_BYTES, DRAW_GATE_WIDTH, DrawGateArm, DrawGateRow, draw_gate_color,
};
use measure_metal_gemm_arm::ArmError;
use measure_metal_gemm_arm::draw_gate::{
    DRAW_GATE_COMMAND_VERTEX_BINDINGS, DRAW_GATE_FRAGMENT_ENTRY, DRAW_GATE_INDIRECT_STRIDE,
    DRAW_GATE_MAX_EXECUTION_RANGE, DRAW_GATE_MSL, MetalDrawArm, PlannedCommand, PlannedDraw,
    check_command_range, check_indirect_range, check_readback_range, check_vertex_range,
    constant_entries, execution_ranges, indirect_argument_bytes, planned_commands, planned_draws,
};

#[test]
fn msl_defines_each_entry_once_and_uses_the_target_size() {
    for arm in MetalDrawArm::ALL {
        for entry in arm.vertex_entries() {
            let definition = format!("vertex VertexOutput {entry}(");
            assert_eq!(DRAW_GATE_MSL.matches(&definition).count(), 1, "{entry}");
        }
    }
    assert_eq!(
        MetalDrawArm::Plain.vertex_entries(),
        ["vs_constant_pipeline0", "vs_constant_pipeline1"]
    );
    assert_eq!(
        MetalDrawArm::Indirect.vertex_entries(),
        ["vs_instance_pipeline0", "vs_instance_pipeline1"]
    );
    assert_eq!(
        MetalDrawArm::CommandBuffer.vertex_entries(),
        ["vs_instance_pipeline0", "vs_instance_pipeline1"]
    );
    // 間接コマンドバッファ用のパイプラインを作るのは、その腕だけ。
    assert_eq!(
        MetalDrawArm::ALL.map(MetalDrawArm::supports_indirect_commands),
        [false, false, true]
    );
    let definition = format!("fragment float4 {DRAW_GATE_FRAGMENT_ENTRY}(");
    assert_eq!(DRAW_GATE_MSL.matches(&definition).count(), 1);
    for expected in [
        format!("i % {DRAW_GATE_WIDTH}u"),
        format!("i / {DRAW_GATE_WIDTH}u"),
        format!("pixel.x / {DRAW_GATE_WIDTH}.0"),
        format!("pixel.y / {DRAW_GATE_HEIGHT}.0"),
        "uint instance [[instance_id]]".to_owned(),
    ] {
        assert!(DRAW_GATE_MSL.contains(&expected), "{expected}");
    }
}

/// MSL の中の頂点の入口 `entry` の、引数の宣言と本体。
fn entry_source(entry: &str) -> &'static str {
    let start = DRAW_GATE_MSL
        .find(&format!("vertex VertexOutput {entry}("))
        .expect("entry");
    let rest = &DRAW_GATE_MSL[start..];
    &rest[..rest.find("\n}").expect("end of entry")]
}

/// 腕の入口の配列の順がパイプラインの番号で、定数の腕は `data`、instance の腕は `data[instance]` を渡す。
#[test]
fn msl_entries_pass_their_pipeline_number_and_data() {
    for (arm, declaration, data) in [
        (
            MetalDrawArm::Plain,
            "constant uint2& data [[buffer(1)]]",
            "data",
        ),
        (
            MetalDrawArm::Indirect,
            "const device uint2* data [[buffer(1)]]",
            "data[instance]",
        ),
        (
            MetalDrawArm::CommandBuffer,
            "const device uint2* data [[buffer(1)]]",
            "data[instance]",
        ),
    ] {
        for (pipeline, entry) in arm.vertex_entries().into_iter().enumerate() {
            let source = entry_source(entry);
            let call = format!("return draw_gate_vertex({pipeline}u, vertices[id], {data});");
            assert!(source.contains(declaration), "{entry}");
            assert!(source.contains(&call), "{entry}");
        }
    }
}

/// [`DRAW_GATE_MSL`] の色の式を Rust で書き直したもの。式の文字列は下の試験が固定する。
fn msl_color(i: u32, dynamic: u32, pipeline: u32, mark: u32) -> [u32; 4] {
    let combo = pipeline | (mark << 1);
    [
        i & 255,
        (i >> 8) & 255,
        ((i >> 16) & 1) | (combo << 1) | ((dynamic & 31) << 3),
        128 | ((dynamic >> 5) << 2),
    ]
}

#[test]
fn msl_color_and_position_expressions_are_fixed_and_match_the_reference() {
    for expected in [
        "float2 pixel = float2(float(i % 512u) + 0.5, float(i / 512u) + 0.5) + input.offset;",
        "uint combo = pipeline | (input.mark << 1);",
        "uint4 bytes = uint4(i & 255u, (i >> 8) & 255u,
        ((i >> 16) & 1u) | (combo << 1) | ((dyn & 31u) << 3),
        128u | ((dyn >> 5) << 2));",
        "out.position = float4(pixel.x / 512.0 * 2.0 - 1.0, 1.0 - pixel.y / 512.0 * 2.0, 0.0, 1.0);",
        "out.color = float4(bytes) / 255.0;",
    ] {
        assert!(DRAW_GATE_MSL.contains(expected), "{expected}");
    }
    for i in [0, 1, 255, 256, 65_535, 65_536, 99_999] {
        for dynamic in [0_u8, 1, 3, 31, 32, 255] {
            for (pipeline, mark) in [(0_u8, 0_u8), (1, 0), (0, 1), (1, 1)] {
                let shader = msl_color(i, dynamic.into(), pipeline.into(), mark.into());
                let core = draw_gate_color(i, pipeline | (mark << 1), dynamic);
                assert_eq!(
                    shader,
                    core.map(u32::from),
                    "{i} {dynamic} {pipeline} {mark}"
                );
            }
        }
    }
}

#[test]
fn arm_names_resolve_to_the_direct_arms_only() {
    assert_eq!(
        MetalDrawArm::from_name("D-plain"),
        Some(MetalDrawArm::Plain)
    );
    assert_eq!(
        MetalDrawArm::from_name("D-ind"),
        Some(MetalDrawArm::Indirect)
    );
    assert_eq!(
        MetalDrawArm::from_name("D-icb"),
        Some(MetalDrawArm::CommandBuffer)
    );
    assert_eq!(MetalDrawArm::Plain.arm(), DrawGateArm::DPlain);
    assert_eq!(MetalDrawArm::Indirect.arm(), DrawGateArm::DInd);
    assert_eq!(MetalDrawArm::CommandBuffer.arm(), DrawGateArm::DIcb);
    for other in ["B", "W1", "d-icb", "d-plain", ""] {
        assert_eq!(MetalDrawArm::from_name(other), None, "{other}");
    }
}

#[test]
fn indirect_arguments_start_at_the_data_position_of_each_draw() {
    let row = DrawGateRow::from_name("n1000_s1_d10").expect("row");
    let bytes = indirect_argument_bytes(&planned_draws(row).expect("plan")).expect("arguments");
    assert_eq!(bytes.len(), 1000 * DRAW_GATE_INDIRECT_STRIDE);
    let (words, rest) = bytes.as_chunks::<4>();
    assert!(rest.is_empty());
    let words: Vec<u32> = words.iter().map(|w| u32::from_ne_bytes(*w)).collect();
    // 描画 0 は動的な先頭、描画 1 は静的な先頭（動的な 100 件の後ろ）、描画 10 は動的な 2 件目。
    assert_eq!(words[..4], [3, 1, 0, 0]);
    assert_eq!(words[4..8], [3, 1, 0, 100]);
    assert_eq!(words[40..44], [3, 1, 0, 1]);
    for (index, argument) in (0..).zip(words.as_chunks::<4>().0) {
        assert_eq!(argument[3], row.data_position(index).expect("position"));
    }
}

/// 組の番号と、データの位置で引く `[i, dyn]` から作る色が、正解の色になる。
#[test]
fn planned_inputs_produce_the_reference_color() {
    for row in DrawGateRow::ALL {
        let draws = planned_draws(row).expect("plan");
        let mut data = row.initial_data_bytes().expect("data");
        for frame in 0..DRAW_GATE_FRAME_COUNT {
            let head = row.frame_data_bytes(frame).expect("head");
            data[..head.len()].copy_from_slice(&head);
            let constants = constant_entries(&data, &draws).expect("constants");
            assert_eq!(constants.len(), draws.len());
            for (index, (draw, constant)) in (0..).zip(draws.iter().zip(&constants)) {
                let (words, _) = constant.as_chunks::<4>();
                let [i, dynamic] = [words[0], words[1]].map(u32::from_ne_bytes);
                let color = draw_gate_color(
                    i,
                    draw.pipeline | (draw.vertex_buffer << 1),
                    u8::try_from(dynamic).expect("dyn"),
                );
                assert_eq!(color, row.color(index, frame), "{} {index}", row.name());
            }
        }
    }
}

#[test]
fn vertex_range_must_fit_the_buffer() {
    assert_eq!(check_vertex_range(0, 3, DRAW_GATE_VERTEX_BYTES), Ok(()));
    assert_eq!(
        check_vertex_range(0, 3, DRAW_GATE_VERTEX_BYTES - 1),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_vertex_range(1, 3, DRAW_GATE_VERTEX_BYTES),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_vertex_range(u32::MAX, 1, usize::MAX),
        Err(ArmError::Overflow)
    );
}

#[test]
fn constants_outside_the_data_are_refused() {
    let draw = |data_position| PlannedDraw {
        pipeline: 0,
        vertex_buffer: 0,
        data_position,
    };
    let data = [0; 2 * DRAW_GATE_DATA_STRIDE];
    assert!(constant_entries(&data, &[draw(1)]).is_ok());
    assert_eq!(
        constant_entries(&data, &[draw(2)]),
        Err(ArmError::LengthMismatch)
    );
}

#[test]
fn indirect_range_refuses_every_read_outside_the_buffers() {
    const DRAWS: u32 = 2;
    let arguments = |words: [[u32; 4]; 2]| -> Vec<u8> {
        words
            .into_iter()
            .flatten()
            .flat_map(u32::to_ne_bytes)
            .collect()
    };
    let good = arguments([[3, 1, 0, 0], [3, 1, 0, 1]]);
    let len = 2 * DRAW_GATE_INDIRECT_STRIDE;
    let data = 2 * DRAW_GATE_DATA_STRIDE;
    let check = |bytes: &[u8], arguments_len, vertex_len, data_len| {
        check_indirect_range(bytes, arguments_len, DRAWS, vertex_len, data_len)
    };
    let refused = Err(ArmError::LengthMismatch);

    assert_eq!(check(&good, len, DRAW_GATE_VERTEX_BYTES, data), Ok(()));
    // 引数のバッファが短い、引数の列が描画の数と合わない。
    assert_eq!(check(&good, len - 1, DRAW_GATE_VERTEX_BYTES, data), refused);
    assert_eq!(
        check(&good[..len - 1], len, DRAW_GATE_VERTEX_BYTES, data),
        refused
    );
    // 頂点バッファ・データのバッファが短い。
    assert_eq!(check(&good, len, DRAW_GATE_VERTEX_BYTES - 1, data), refused);
    assert_eq!(check(&good, len, DRAW_GATE_VERTEX_BYTES, data - 1), refused);
    // 2 件目の頂点の数・instance の数・開始の頂点・開始の instance が外れる。
    for bad in [[4, 1, 0, 1], [3, 2, 0, 1], [3, 1, 1, 1], [3, 1, 0, 2]] {
        let bytes = arguments([[3, 1, 0, 0], bad]);
        assert_eq!(
            check(&bytes, len, DRAW_GATE_VERTEX_BYTES, usize::MAX),
            refused,
            "{bad:?}"
        );
    }
}

/// 命令は描画の順で、描画の組・頂点 0〜2・instance 1 つ・データの位置を持つ。
#[test]
fn commands_record_the_state_and_data_position_of_each_draw() {
    for row in DrawGateRow::ALL {
        let commands = planned_commands(&planned_draws(row).expect("plan")).expect("commands");
        assert_eq!(commands.len(), row.draws() as usize);
        for (index, command) in (0..).zip(&commands) {
            let expected = PlannedCommand {
                pipeline: row.pipeline_index(index),
                vertex_buffer: row.vertex_buffer_index(index),
                vertex_start: 0,
                vertex_count: 3,
                instance_count: 1,
                first_instance: row.data_position(index).expect("position"),
            };
            assert_eq!(*command, expected, "{} {index}", row.name());
        }
    }
    // 頂点の段の番号 0 と 1 を束縛する。
    assert_eq!(DRAW_GATE_COMMAND_VERTEX_BINDINGS, 2);
}

#[test]
fn command_range_refuses_wrong_counts_and_every_read_outside_the_buffers() {
    const DRAWS: u32 = 2;
    let command = |first_instance| PlannedCommand {
        pipeline: 0,
        vertex_buffer: 0,
        vertex_start: 0,
        vertex_count: 3,
        instance_count: 1,
        first_instance,
    };
    let data = 2 * DRAW_GATE_DATA_STRIDE;
    let check = |commands: &[PlannedCommand], vertex_len, data_len| {
        check_command_range(commands, DRAWS, vertex_len, data_len)
    };
    let refused = Err(ArmError::LengthMismatch);
    let good = [command(0), command(1)];

    assert_eq!(check(&good, DRAW_GATE_VERTEX_BYTES, data), Ok(()));
    assert_eq!(check(&good[..1], DRAW_GATE_VERTEX_BYTES, data), refused);
    assert_eq!(
        check(&[command(0); 3], DRAW_GATE_VERTEX_BYTES, data),
        refused
    );
    assert_eq!(
        check_command_range(&[], 0, DRAW_GATE_VERTEX_BYTES, data),
        refused
    );
    assert_eq!(check(&good, DRAW_GATE_VERTEX_BYTES - 1, data), refused);
    assert_eq!(check(&good, DRAW_GATE_VERTEX_BYTES, data - 1), refused);
    let ok = command(1);
    for bad in [
        PlannedCommand { pipeline: 2, ..ok },
        PlannedCommand {
            vertex_buffer: 2,
            ..ok
        },
        PlannedCommand {
            vertex_start: 1,
            ..ok
        },
        PlannedCommand {
            vertex_count: 4,
            ..ok
        },
        PlannedCommand {
            instance_count: 2,
            ..ok
        },
        command(2),
    ] {
        assert_eq!(
            check(&[command(0), bad], DRAW_GATE_VERTEX_BYTES, usize::MAX),
            refused,
            "{bad:?}"
        );
    }
}

#[test]
fn execution_ranges_cover_every_command_once_within_the_limit() {
    assert_eq!(DRAW_GATE_MAX_EXECUTION_RANGE, 16_384);
    for count in [0, 1, 1_000, 10_000, 16_383, 16_384, 16_385, 100_000] {
        let mut next = 0;
        for range in execution_ranges(count) {
            assert_eq!(range.start, next, "{count}");
            assert!(!range.is_empty() && range.len() <= 16_384, "{count}");
            next = range.end;
        }
        assert_eq!(next, count);
    }
    let ranges = |count| execution_ranges(count).collect::<Vec<_>>();
    let full = ranges(16_384);
    assert_eq!((full.len(), full[0].clone()), (1, 0..16_384));
    assert_eq!(ranges(16_385), [0..16_384, 16_384..16_385]);
    let large = ranges(100_000);
    assert_eq!(large.len(), 7);
    assert_eq!(large[6], 98_304..100_000);
}

/// 橋の module のソース。macOS の外ではコンパイルされないので、呼び出しを文字列で固定する。
const BRIDGE: &str = include_str!("../src/metal.rs");

/// 橋の module の関数 `name` の、宣言から本体の終わりまで。
fn bridge_function(name: &str) -> &'static str {
    let start = BRIDGE.find(&format!("\nfn {name}(")).expect("function");
    let rest = &BRIDGE[start..];
    &rest[..rest.find("\n}\n").expect("end of function")]
}

#[test]
fn bridge_marks_the_pipeline_and_executes_the_commands_by_ranges() {
    assert!(bridge_function("new_draw_pipeline").contains(
        "if indirect_commands {\n        descriptor.setSupportIndirectCommandBuffers(true);\n    }"
    ));
    assert!(BRIDGE.contains(
        "new_draw_pipeline(device, &vertex, &fragment, arm.supports_indirect_commands())"
    ));
    let execute = bridge_function("execute_commands");
    assert!(execute.contains("for range in execution_ranges(count) {"));
    assert!(execute.contains("executeCommandsInBuffer_withRange(commands, range.into());"));
    assert_eq!(
        BRIDGE.matches("executeCommandsInBuffer_withRange(").count(),
        1
    );
}

#[test]
fn readback_layout_must_fit_the_buffer() {
    let (width, height) = (DRAW_GATE_WIDTH as usize, DRAW_GATE_HEIGHT as usize);
    let row = width * 4;
    assert_eq!(
        check_readback_range(width, height, row, row * height),
        Ok(())
    );
    assert_eq!(
        check_readback_range(width, height, row, row * height - 1),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_readback_range(width, height, row - 4, row * height),
        Err(ArmError::LengthMismatch)
    );
    assert_eq!(
        check_readback_range(width, height, usize::MAX, usize::MAX),
        Err(ArmError::Overflow)
    );
}

/// bin を、検証の変数を全部消してから `envs` を足して流す。
fn run_bin(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_draw-gate-metal"));
    for name in DRAW_GATE_VALIDATION_ENVS {
        command.env_remove(name);
    }
    command
        .args(args)
        .envs(envs.iter().copied())
        .output()
        .expect("run the bin")
}

fn assert_refused(output: &Output, message: &str) {
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("{message}\n")
    );
}

/// 引数と検証の指定の誤りは、device に触れる前に終了コード 2 で断る。
#[test]
fn bin_refuses_wrong_arguments_and_mixed_validation() {
    for args in [&[][..], &["B"], &["d-icb"], &["D-plain", "D-ind"]] {
        assert_refused(
            &run_bin(args, &[]),
            "usage: draw-gate-metal <D-plain|D-ind|D-icb>",
        );
    }
    assert_refused(
        &run_bin(&["D-plain"], &[(DRAW_GATE_VALIDATION_ENVS[0], "1")]),
        "error: the validation variables are only partly enabled",
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn bin_refuses_to_run_outside_macos() {
    assert_refused(
        &run_bin(&["D-ind"], &[]),
        "error: this command runs only on macOS",
    );
}
