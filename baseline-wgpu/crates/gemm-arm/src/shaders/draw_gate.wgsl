// 描画の比較の腕のシェーダー（TASK-855 のポインタ）。
// 描画 i は行優先の添字 i の画素の中心を覆う。色は `draw_gate_color` と同じ規則で作る。
// 描画ごとの `[i, dyn]` は instance の番号で引く。512 は描画先の幅と高さ。

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> draws: array<vec2<u32>>;

fn draw_gate_vertex(
    pipeline_index: u32,
    corner: vec2<f32>,
    mark: u32,
    data: vec2<u32>,
) -> VertexOutput {
    let i = data.x;
    let value = data.y;
    let pixel = vec2<f32>(f32(i % 512u) + 0.5, f32(i / 512u) + 0.5) + corner;
    let combo = pipeline_index | (mark << 1u);
    let bytes = vec4<u32>(
        i & 255u,
        (i >> 8u) & 255u,
        ((i >> 16u) & 1u) | (combo << 1u) | ((value & 31u) << 3u),
        128u | ((value >> 5u) << 2u),
    );
    var out: VertexOutput;
    out.position = vec4<f32>(pixel.x / 512.0 * 2.0 - 1.0, 1.0 - pixel.y / 512.0 * 2.0, 0.0, 1.0);
    out.color = vec4<f32>(bytes) / 255.0;
    return out;
}

@vertex
fn vs_pipeline0(
    @location(0) corner: vec2<f32>,
    @location(1) mark: u32,
    @builtin(instance_index) instance: u32,
) -> VertexOutput {
    return draw_gate_vertex(0u, corner, mark, draws[instance]);
}

@vertex
fn vs_pipeline1(
    @location(0) corner: vec2<f32>,
    @location(1) mark: u32,
    @builtin(instance_index) instance: u32,
) -> VertexOutput {
    return draw_gate_vertex(1u, corner, mark, draws[instance]);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return in.color;
}
