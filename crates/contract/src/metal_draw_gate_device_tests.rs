//! Metal の描画の口で比較の行を描き、正解の画像と照らす試験（TASK-855 のポインタ）。
//!
//! 入力・正解の画像・記録の行は core の `parity::draw_gate_inputs`。流し方は `docs/draw-gate.md`。
//! 描く部分は crate の中の単体試験に置く（`tests/` のビルドでは描画の投入が `Unsupported` になる）。
//! 添字と定数の選び方・結果の出力は device を使わないので、どの OS でも試験する。

use std::io::Write;

use fandhe_silicon_core::parity::cpu_reference::ReferenceError;
use fandhe_silicon_core::parity::draw_gate_inputs::{
    DRAW_GATE_DATA_STRIDE, DRAW_GATE_VERTEX_BYTES, DrawGateArm, DrawGateRecord, DrawGateRow,
    DrawGateValidation, draw_gate_vertex_bytes,
};

/// パイプラインの番号ごとの頂点の入口。
const VERTEX_ENTRIES: [&str; 2] = ["vs_pipeline0", "vs_pipeline1"];
const FRAGMENT_ENTRY: &str = "fs_main";

/// 描画 i は行優先の添字 i の画素の中心を覆う。色は `draw_gate_color` と同じ規則で作る。
/// slot 0 が 16 バイトの頂点、slot 1 が描画ごとの `[i, dyn]`。512 は描画先の幅と高さ。
const SHADERS: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    struct Vertex { float2 offset; uint mark; uint pad; };\n\
    struct VertexOutput { float4 position [[position]]; float4 color [[flat]]; };\n\
    static VertexOutput draw_gate_vertex(uint pipeline, Vertex input, uint2 data) {\n\
        uint i = data.x;\n\
        uint dyn = data.y;\n\
        float2 pixel = float2(float(i % 512u) + 0.5, float(i / 512u) + 0.5) + input.offset;\n\
        uint combo = pipeline | (input.mark << 1);\n\
        uint4 bytes = uint4(i & 255u, (i >> 8) & 255u,\n\
            ((i >> 16) & 1u) | (combo << 1) | ((dyn & 31u) << 3),\n\
            128u | ((dyn >> 5) << 2));\n\
        VertexOutput out;\n\
        out.position = float4(pixel.x / 512.0 * 2.0 - 1.0, 1.0 - pixel.y / 512.0 * 2.0, 0.0, 1.0);\n\
        out.color = float4(bytes) / 255.0;\n\
        return out;\n\
    }\n\
    vertex VertexOutput vs_pipeline0(uint id [[vertex_id]],\n\
        const device Vertex* vertices [[buffer(0)]],\n\
        constant uint2& data [[buffer(1)]]) {\n\
        return draw_gate_vertex(0u, vertices[id], data);\n\
    }\n\
    vertex VertexOutput vs_pipeline1(uint id [[vertex_id]],\n\
        const device Vertex* vertices [[buffer(0)]],\n\
        constant uint2& data [[buffer(1)]]) {\n\
        return draw_gate_vertex(1u, vertices[id], data);\n\
    }\n\
    fragment float4 fs_main(VertexOutput in [[stage_in]]) {\n\
        return in.color;\n\
    }\n";

/// 試験 1 本が受け持つ描画の数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DrawCount {
    N1000,
    N10000,
    N100000,
}

impl DrawCount {
    const fn draws(self) -> u32 {
        match self {
            Self::N1000 => 1_000,
            Self::N10000 => 10_000,
            Self::N100000 => 100_000,
        }
    }

    /// 受け持つ行。並びは [`DrawGateRow::ALL`] の順。
    fn rows(self) -> impl Iterator<Item = DrawGateRow> {
        DrawGateRow::ALL
            .into_iter()
            .filter(move |row| row.draws() == self.draws())
    }
}

/// 1 フレームの描画の列。引数の番号は描画の数より小さいこと。
struct DrawList {
    row: DrawGateRow,
    data: Vec<u8>,
}

impl DrawList {
    /// 最初のデータの先頭を、フレームの動的な部分で上書きして持つ。
    fn new(row: DrawGateRow, frame: u32) -> Result<Self, ReferenceError> {
        let mut data = row.initial_data_bytes()?;
        let head = row.frame_data_bytes(frame)?;
        data[..head.len()].copy_from_slice(&head);
        Ok(Self { row, data })
    }

    fn pipeline(&self, index: u32) -> usize {
        usize::from(self.row.pipeline_index(index))
    }

    fn vertex_buffer(&self, index: u32) -> usize {
        usize::from(self.row.vertex_buffer_index(index))
    }

    /// 描画 `index` の定数。描画の数以上の番号は `None`。
    fn constants(&self, index: u32) -> Option<&[u8]> {
        let position = usize::try_from(self.row.data_position(index)?).ok()?;
        let (entries, _) = self.data.as_chunks::<DRAW_GATE_DATA_STRIDE>();
        entries
            .get(position)
            .map(<[u8; DRAW_GATE_DATA_STRIDE]>::as_slice)
    }
}

/// 頂点バッファの番号ごとの中身。
fn vertex_buffers() -> [[u8; DRAW_GATE_VERTEX_BYTES]; 2] {
    [draw_gate_vertex_bytes(0), draw_gate_vertex_bytes(1)]
}

/// 記録の行を書き、正解と違ったフレームを集める。
struct Report<W> {
    out: W,
    validation: DrawGateValidation,
    differing: Vec<String>,
}

impl<W: Write> Report<W> {
    /// 先に改行を書く（`--nocapture` で、最初の記録の行が libtest の行につながらないようにする）。
    fn new(mut out: W, validation: DrawGateValidation) -> Result<Self, String> {
        writeln!(out).map_err(|e| format!("failed to write the report: {e}"))?;
        Ok(Self {
            out,
            validation,
            differing: Vec::new(),
        })
    }

    /// 1 フレーム分の行を書く。正解と違うだけならエラーにしない。
    fn frame(&mut self, row: DrawGateRow, frame: u32, actual: &[u8]) -> Result<(), String> {
        let (record, comparison) =
            DrawGateRecord::new(DrawGateArm::B, row, frame, self.validation, actual)
                .map_err(|e| format!("{} frame {frame}: {e}", row.name()))?;
        writeln!(self.out, "{record}")
            .and_then(|()| self.out.flush())
            .map_err(|e| format!("failed to write the report: {e}"))?;
        if !comparison.is_match() {
            self.differing.push(format!("{} frame {frame}", row.name()));
        }
        Ok(())
    }

    /// 正解と違うフレームが 1 つでもあればエラー。
    fn finish(self) -> Result<(), String> {
        if self.differing.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "images differ from the reference: {}",
                self.differing.join(", ")
            ))
        }
    }
}

mod parts {
    use fandhe_silicon_core::parity::draw_gate_inputs::{
        DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT, DRAW_GATE_VERTEX_STRIDE, DRAW_GATE_WIDTH,
        draw_gate_color, reference_image,
    };

    use super::*;

    const COUNTS: [DrawCount; 3] = [DrawCount::N1000, DrawCount::N10000, DrawCount::N100000];

    fn row(name: &str) -> DrawGateRow {
        DrawGateRow::from_name(name).expect("row name")
    }

    fn data(index: u32, dynamic: u32) -> [u8; DRAW_GATE_DATA_STRIDE] {
        let mut out = [0; DRAW_GATE_DATA_STRIDE];
        out[..4].copy_from_slice(&index.to_ne_bytes());
        out[4..].copy_from_slice(&dynamic.to_ne_bytes());
        out
    }

    #[test]
    fn every_row_belongs_to_exactly_one_test() {
        for row in DrawGateRow::ALL {
            let owners = COUNTS
                .iter()
                .flat_map(|count| count.rows())
                .filter(|&owned| owned == row)
                .count();
            assert_eq!(owners, 1, "{}", row.name());
        }
        for count in COUNTS {
            assert!(count.rows().next().is_some(), "{count:?}");
        }
    }

    #[test]
    fn pipeline_and_vertex_buffer_follow_the_row() {
        // 行の名前と、（描画の番号, パイプライン, 頂点バッファ）の列。
        type Case = (&'static str, &'static [(u32, usize, usize)]);
        let cases: [Case; 3] = [
            (
                "n1000_s0_d0",
                &[(0, 0, 0), (1, 0, 0), (10, 0, 0), (999, 0, 0)],
            ),
            (
                "n1000_s10_d0",
                &[(9, 0, 0), (10, 1, 0), (20, 0, 1), (30, 1, 1), (40, 0, 0)],
            ),
            (
                "n1000_s1_d0",
                &[(0, 0, 0), (1, 1, 0), (2, 0, 1), (3, 1, 1), (4, 0, 0)],
            ),
        ];
        for (name, expected) in cases {
            let list = DrawList::new(row(name), 0).expect("draw list");
            for &(index, pipeline, vertex_buffer) in expected {
                let actual = (list.pipeline(index), list.vertex_buffer(index));
                assert_eq!(actual, (pipeline, vertex_buffer), "{name} draw {index}");
            }
        }
    }

    #[test]
    fn constants_hold_the_draw_index_and_the_dynamic_value() {
        for frame in [0, 3] {
            let cases = [
                ("n1000_s0_d0", [(0, 0), (1, 0), (10, 0)]),
                ("n1000_s0_d10", [(0, frame), (1, 0), (10, frame)]),
                ("n1000_s0_d100", [(0, frame), (1, frame), (10, frame)]),
            ];
            for (name, expected) in cases {
                let list = DrawList::new(row(name), frame).expect("draw list");
                for (index, dynamic) in expected {
                    assert_eq!(
                        list.constants(index),
                        Some(&data(index, dynamic)[..]),
                        "{name} frame {frame} draw {index}"
                    );
                }
                assert_eq!(list.constants(1_000), None);
            }
        }
    }

    /// 選んだパイプライン・頂点の印・定数から作る色が、正解の色になる。
    #[test]
    fn selected_inputs_produce_the_reference_color() {
        const SAMPLE: u32 = 32;
        let buffers = vertex_buffers();
        for row in DrawGateRow::ALL {
            for frame in 0..DRAW_GATE_FRAME_COUNT {
                let list = DrawList::new(row, frame).expect("draw list");
                for index in (0..SAMPLE).chain(row.draws() - SAMPLE..row.draws()) {
                    let vertices = &buffers[list.vertex_buffer(index)];
                    let mark = u32::from_ne_bytes(vertices[8..12].try_into().expect("mark"));
                    let constants = list.constants(index).expect("constants");
                    let draw = u32::from_ne_bytes(constants[..4].try_into().expect("index"));
                    let dynamic = u32::from_ne_bytes(constants[4..].try_into().expect("dyn"));
                    let combo = u32::try_from(list.pipeline(index)).expect("pipeline") | mark << 1;
                    assert_eq!(
                        draw_gate_color(
                            draw,
                            u8::try_from(combo).expect("combo"),
                            u8::try_from(dynamic).expect("dyn"),
                        ),
                        row.color(index, frame),
                        "{} frame {frame} draw {index}",
                        row.name()
                    );
                }
            }
        }
    }

    #[test]
    fn shader_source_matches_the_names_and_the_sizes() {
        for entry in VERTEX_ENTRIES {
            let definition = format!("vertex VertexOutput {entry}(");
            assert_eq!(SHADERS.matches(&definition).count(), 1, "{entry}");
        }
        let definition = format!("fragment float4 {FRAGMENT_ENTRY}(");
        assert_eq!(SHADERS.matches(&definition).count(), 1);
        for expected in [
            format!("i % {DRAW_GATE_WIDTH}u"),
            format!("i / {DRAW_GATE_WIDTH}u"),
            format!("pixel.x / {DRAW_GATE_WIDTH}.0"),
            format!("pixel.y / {DRAW_GATE_HEIGHT}.0"),
        ] {
            assert!(SHADERS.contains(&expected), "{expected}");
        }
        // MSL の `Vertex` は `float2` と `uint` 2 個の 16 バイト。
        assert_eq!(DRAW_GATE_VERTEX_STRIDE, 16);
    }

    #[test]
    fn report_writes_every_line_and_then_fails_on_a_differing_image() {
        let row = row("n1000_s1_d100");
        let good = reference_image(row, 1).expect("reference");
        let mut bad = reference_image(row, 0).expect("reference");
        bad[0] ^= 1;

        let mut out = Vec::new();
        let mut report = Report::new(&mut out, DrawGateValidation::Disabled).expect("report");
        report.frame(row, 0, &bad).expect("first line");
        report.frame(row, 1, &good).expect("second line");
        assert_eq!(
            report.finish(),
            Err("images differ from the reference: n1000_s1_d100 frame 0".to_owned())
        );

        let text = String::from_utf8(out).expect("utf-8");
        let lines = text.strip_prefix('\n').expect("leading newline");
        let records: Vec<DrawGateRecord> = lines
            .lines()
            .map(|line| line.parse().expect("record line"))
            .collect();
        let frames: Vec<u32> = records.iter().map(DrawGateRecord::frame).collect();
        assert_eq!(frames, [0, 1]);
        assert!(records.iter().all(|r| r.arm() == DrawGateArm::B));

        let mut out = Vec::new();
        let mut report = Report::new(&mut out, DrawGateValidation::Disabled).expect("report");
        report.frame(row, 1, &good).expect("line");
        assert_eq!(report.finish(), Ok(()));
    }

    #[test]
    fn report_rejects_an_image_of_the_wrong_size() {
        let mut report =
            Report::new(Vec::new(), DrawGateValidation::Disabled).expect("report header");
        assert!(report.frame(row("n1000_s0_d0"), 0, &[0; 4]).is_err());
    }
}

#[cfg(all(target_os = "macos", feature = "native-blocking-wait"))]
mod device {
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::execution::{BindingLayout, ConstantBinding, PipelineInput};
    use fandhe_silicon_core::graphics::PixelFormat;
    use fandhe_silicon_core::memory::BufferUsage;
    use fandhe_silicon_core::parity::draw_gate_inputs::{
        DRAW_GATE_FRAME_COUNT, DRAW_GATE_HEIGHT, DRAW_GATE_VALIDATION_ENVS, DRAW_GATE_WIDTH,
    };
    use fandhe_silicon_core::parity::pixel::CHANNELS_PER_PIXEL;

    use super::*;
    use crate::backend_metal::MetalDeviceProvider;

    const IMAGE_BYTES: u64 =
        DRAW_GATE_WIDTH as u64 * DRAW_GATE_HEIGHT as u64 * CHANNELS_PER_PIXEL as u64;
    const VERTEX_COUNT: u32 = 3;

    fn msl(entry_point: &str) -> PipelineInput<'_> {
        PipelineInput::Msl {
            source: SHADERS,
            entry_point,
        }
    }

    /// 1 行の全フレームを同じ描画先に描き、読み戻した画像を `report` へ渡す。
    fn draw_row<W: Write>(device: &dyn Device, row: DrawGateRow, report: &mut Report<W>) {
        let graphics = device.graphics().expect("graphics ops");
        let memory = device.memory();
        let queue = device.queue();

        let pipelines = VERTEX_ENTRIES.map(|entry| {
            graphics
                .create_render_pipeline(
                    msl(entry),
                    msl(FRAGMENT_ENTRY),
                    &BindingLayout::new(vec![0, 1]),
                )
                .expect("render pipeline")
        });
        // 製品の照らしは 1 頂点 4 バイトの下限だけ。シェーダーが読む 3 頂点分は、中身の配列の型で足りる。
        let buffers = vertex_buffers().map(|bytes| {
            let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
            let buffer = memory
                .allocate(bytes.len() as u64, usage)
                .expect("vertex buffer");
            memory.upload(&buffer, 0, &bytes).expect("upload vertices");
            buffer
        });
        let color = graphics
            .create_offscreen_target(DRAW_GATE_WIDTH, DRAW_GATE_HEIGHT, PixelFormat::Rgba8Unorm)
            .expect("color target");
        let destination = memory
            .allocate(IMAGE_BYTES, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
            .expect("destination buffer");

        for frame in 0..DRAW_GATE_FRAME_COUNT {
            let list = DrawList::new(row, frame).expect("draw list");
            let mut encoder = graphics.create_render_encoder(&color);
            for index in 0..row.draws() {
                let constants = list.constants(index).expect("constants");
                graphics
                    .draw_ex(
                        &mut encoder,
                        &pipelines[list.pipeline(index)],
                        &buffers[list.vertex_buffer(index)],
                        VERTEX_COUNT,
                        &[ConstantBinding::new(1, constants)],
                    )
                    .expect("draw");
            }
            let token = graphics.submit_render(encoder, &[]).expect("submit render");
            queue.wait_blocking(token, None).expect("render completes");

            let mut copy = queue.create_encoder();
            graphics
                .copy_target_to_buffer(&mut copy, &color, &destination, 0)
                .expect("record copy");
            let token = queue.submit(copy, &[]).expect("submit copy");
            queue.wait_blocking(token, None).expect("copy completes");
            let image = memory
                .download_blocking(&destination, 0, IMAGE_BYTES)
                .expect("download");
            report
                .frame(row, frame, &image)
                .unwrap_or_else(|e| panic!("{e}"));
        }

        // ここまで来れば全部の投入の待ちが成功している。
        memory.free(destination);
        for buffer in buffers {
            memory.free(buffer);
        }
        graphics.destroy_offscreen_target(color);
    }

    /// `count` の行を 1 つの device で描く。検証の指定が決まらなければ、device に触れる前に失敗する。
    fn run(count: DrawCount) {
        let validation =
            DrawGateValidation::from_values(&DRAW_GATE_VALIDATION_ENVS.map(std::env::var_os))
                .unwrap_or_else(|e| panic!("{e}"));
        let device = MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::Graphics,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .unwrap_or_else(|e| panic!("request must succeed: {e:?}"));
        let mut report =
            Report::new(std::io::stdout(), validation).unwrap_or_else(|e| panic!("{e}"));
        for row in count.rows() {
            draw_row(&*device, row, &mut report);
        }
        if let Err(message) = report.finish() {
            panic!("{message}");
        }
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn thousand_draw_rows_match_the_reference() {
        run(DrawCount::N1000);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn ten_thousand_draw_rows_match_the_reference() {
        run(DrawCount::N10000);
    }

    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn hundred_thousand_draw_rows_match_the_reference() {
        run(DrawCount::N100000);
    }
}
