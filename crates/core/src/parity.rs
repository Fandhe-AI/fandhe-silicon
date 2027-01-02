//! 背後実装の出力を CPU の参照と比べるための、検証専用の道具の入口（spec TASK-24 の 3/8・4/8・5/8。画素の入力・比べる関数・閾値は TASK-26 の 3/6・4/6。有限でない値の規則は TASK-25 の 2/4。Top-k の追加の入力は TASK-976 の 4/6。GEMM の門の入力と参照は TASK-1005 の 2/6。母数の表は TASK-1005 の 3/6。累積の順の対照は TASK-1005 の 4/6。門の run の枠は TASK-1005 の 5/6。代わりの実行の比べ方は TASK-928 の 2/8・3/8・4/8・5/8。17 ケースの入力は TASK-977 の 2/4、参照の出力と追加の入力は TASK-977 の 3/4）。
//!
//! feature `test-support` の裏にだけ公開される（置き場と feature 名の説明は `docs/parity-tool.md` の「所在」）。
//! 製品の経路（`contract`・`exec`・`upper` の非テストのコード）からは参照しない。
//! `f16-fma`・`subgroup-sum`・`atomic-add` の試験の入力の生成器と長さ n・出力の数 m の表は `fallback_inputs`（TASK-929 の 2/6・3/6）。
//! 参照（f16-fma の積和・subgroup-sum・atomic-add の CPU の参照）は `fallback_reference`（TASK-929 の 4/6）。
//! 数値の入力の表と CPU の参照（非正規化数を保つ・±0 に置き換える）は `numeric_inputs`（TASK-2150）。
//! 小さな行列積の試験の入力と形の表は `small_matmul_inputs`、CPU の参照は `small_matmul_reference`（TASK-2172）。
//! ブレンドの式の値の CPU の参照は `blend_reference`（feature `graphics` もあるときだけ。TASK-2236）。
//! 点・線・三角形の塗る画素の CPU の参照の描画は `raster_reference`（feature `graphics` もあるときだけ。TASK-2222）。
//! 頂点形式の値の CPU の参照は `vertex_reference`（feature `graphics` もあるときだけ。TASK-2212）。
//! マルチサンプルの書き込み・alpha to coverage の mask・解決の CPU の参照は `multisample_reference`（feature `graphics` もあるときだけ。TASK-2232）。
//! 深度とステンシルの比較、ステンシルの操作と書き込み、1 サンプル分の更新、深度バイアスの CPU の参照は `depth_stencil_reference`（feature `graphics` もあるときだけ。TASK-2244）。
//! 門の行の形に特殊値の 13 ケースを置いた入力と、流して比べる枠は `gemm_special_inputs`（TASK-1014）。
//! 行列積の性能の run の 1 セルの枠は `gemm_perf`（TASK-1065）。
//! 長さの平方根に比例する許容で f32 の行列積を f64 の参照と比べる道具は `sqrt_len_compare`（TASK-88）。
//! 描画の頂点と行列の入力は `draw_inputs`（TASK-164 の 2/6）。
//! 描画の比較の入力・正解の画像・記録の行は `draw_gate_inputs`（TASK-855）。
//! 比べ方の追加（後続の作業）は、このモジュール配下にファイルを足して `pub mod` で束ねる。

pub mod binary16;
#[cfg(feature = "graphics")]
pub mod blend_reference;
pub mod case_inputs;
pub mod collective_reference;
pub mod complex_reference;
pub mod cpu_reference;
#[cfg(feature = "graphics")]
pub mod depth_stencil_reference;
pub mod draw_gate_inputs;
pub mod draw_inputs;
pub mod fallback_compare;
pub mod fallback_inputs;
pub mod fallback_reference;
pub mod gemm_gate;
pub mod gemm_inputs;
pub mod gemm_perf;
pub mod gemm_population;
pub mod gemm_special_inputs;
#[cfg(feature = "graphics")]
pub mod multisample_reference;
pub mod numeric_compare;
pub mod numeric_inputs;
pub mod pixel;
#[cfg(feature = "graphics")]
pub mod raster_reference;
pub mod small_matmul_inputs;
pub mod small_matmul_reference;
pub mod special_values;
pub mod sqrt_len_compare;
pub mod tolerance;
pub mod topk;
pub mod topk_inputs;
#[cfg(feature = "graphics")]
pub mod vertex_reference;
