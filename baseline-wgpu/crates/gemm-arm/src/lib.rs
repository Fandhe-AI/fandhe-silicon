//! 比較基準の別 workspace の、cooperative matrix の WGSL で行列積を流す腕の置き場（spec TASK-1010 のポインタ）。
//!
//! 製品の crate からは使われない。門の run の枠は `fandhe_silicon_core::parity::gemm_gate` を使う。
//! この crate が持つのは WGSL の 2 本（f32 の入力と binary16 の入力）と、詰め物・切り出し・
//! 起動の引数を作る純粋関数（[`layout`]）。
//! device の経路（[`device`]）は wgpu で g3 のセルを 1 つ流し、bin `baseline-wgpu-gemm-gate` が
//! 門の run の枠から 1 プロセスにつき 1 セルを呼ぶ。
//! 実行時に環境変数で受けて照らす WGSL（[`external`]）と、その起動の形（[`layout`] の `tiled_*`）も持つ（TASK-1010 のポインタ）。
//! その WGSL を流す device の経路は 2 つで、`run_g1`（[`device`]。safe）と `run_g2`（橋の module の `unsafe fn`）。
//! 門の 1 セルをこの 2 つの経路で流す device の試験は `tests/gate_external.rs` にあり、`#[ignore]` 付き。
//! 同じ WGSL を決めた回数だけ投入する入口は `run_g1_perf`（[`device`]）と `run_g2_perf`（橋の module の `unsafe fn`）で、device の試験は `tests/perf_external.rs`（TASK-1065 のポインタ）。
//! pipeline の作成などの処理の間に出る Debug の記録から、入口名を持つシェーダーのテキストを 1 つ受け取る口（[`capture`]）も持つ。
//! 受け取ったテキストの 1 行目の言語版と、入口の束縛の番号を読む関数（[`msl`]）も持つ。
//! 受け取ったテキストを Metal で直接流す経路は `run_g3prime`（橋の module の `unsafe fn`）で、device の前の検査は [`prime`] の `check_g3prime_request`。
//! 門の 1 セルを `run_g3prime` で流す device の試験は `tests/gate_prime.rs` にあり、`#[ignore]` 付き。
//! 行列積とは別に、描画の参照の画像を作る経路（[`scene`]。bin `scene-reference`。TASK-164 のポインタ）も置く。
//! 描画の比較の行を wgpu で描く腕（[`draw_gate`]。bin `draw-gate-wgpu`。TASK-855 のポインタ）も置く。
//! 実行時に受けた MSL から pipeline の作成まで進める腕の、device の前の検査・結果の型・MSL の読み込みは [`passthrough`]（TASK-1012 のポインタ）。

/// 下位の API の unsafe な口を呼ぶ橋。この crate で `unsafe` を持つのはこの module だけ。
#[allow(unsafe_code)]
mod bridge;
pub mod capture;
pub mod device;
pub mod draw_gate;
pub mod external;
pub mod layout;
pub mod msl;
pub mod passthrough;
pub mod prime;
pub mod scene;
mod source_read;

pub use bridge::{run_g2, run_g2_perf, run_g3prime, run_g4_pipeline, run_g8_pipeline};

/// f32 の A・B を読み、f32 で累積する行列積の WGSL。
pub const COOPMAT_F32_WGSL: &str = include_str!("shaders/coopmat_f32.wgsl");

/// binary16 の A・B を読み、f32 で累積する行列積の WGSL。
pub const COOPMAT_F16ACC_WGSL: &str = include_str!("shaders/coopmat_f16acc.wgsl");

/// 2 本の WGSL に共通の入口の名前。
pub const ENTRY_POINT: &str = "coopmat_gemm";

/// 2 本の WGSL に共通の workgroup の大きさ。
pub const WORKGROUP_SIZE: [u32; 3] = [32, 1, 1];

/// 1 workgroup が持つ C のタイルの一辺（行・列とも）。
pub const TILE: u32 = 8;
