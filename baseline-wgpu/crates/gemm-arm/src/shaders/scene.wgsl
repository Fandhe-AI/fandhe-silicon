// 描画の参照（TASK-164）の WGSL。src/scene.rs が読み込む。
// 頂点は位置と法線の 2 属性、行列は `射影 × 視点`。色は法線から頂点の段で作って補間する。

@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec3<f32>,
}

@vertex
fn vs_main(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>) -> VertexOutput {
    var out: VertexOutput;
    out.position = view_proj * vec4<f32>(position, 1.0);
    out.color = normal * 0.5 + vec3<f32>(0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}
