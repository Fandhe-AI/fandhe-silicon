//! Metal 直接の GEMM の腕の crate（TASK-1008 のポインタ）。
//!
//! 測定 → 製品の一方向だけに依存する。ここには、外部のカーネルのソースを固定の rev・パス・sha256 で
//! 照らす [`source`] module と、門の 1 セルの起動の表と詰め物・切り出しを持つ `launch` module を置く。
//! bin `fetch-kernel-source` が取得し、腕が [`source::load_source`] で読む。bin は rev・パス・sha256 を実行時に受ける形も持つ（TASK-1009 のポインタ）。
//!
//! cooperative matrix の GEMM の MSL と起動の形・offline compiler のコマンドの引数は `coopmat` module に置く（TASK-1009 のポインタ）。
//!
//! 描画の比較の、device に触れない部分（固定の MSL・腕の名前・描画の並び・GPU が読む範囲の照らし）は `draw_gate` module に置く（TASK-855 のポインタ）。
//! macOS 向けの `run_draw_gate_row` が 1 行を描き、bin `draw-gate-metal` が全部の行を流す。`unsafe fn` ではない。
//!
//! 実行時に環境変数で受けて照らすソースと、それで投入する 1 セルの起動の形は `external` module に置く（TASK-1009 のポインタ）。
//!
//! macOS 向けにだけ、橋の module `metal` が Metal を直接呼んで 1 セルを 1 回投入する `run_g5` と `run_g6` と `run_g7` を出す。
//! `run_g5` は実行時に照らしたソースを library にコンパイルして 1 セルを 1 回投入する（TASK-1009 のポインタ）。
//! `run_g7` は MSL を offline compiler で metallib にして読み、cooperative matrix の 1 セルを 1 回投入する（TASK-1009 のポインタ）。
//! `run_g5_perf`・`run_g7_perf` は用意を 1 回だけして決めた回数だけ投入し、投入ごとの時間と最後の出力を返す性能の run の入口（TASK-1065 のポインタ）。
//! `unsafe` を書くのは `src/metal.rs` だけで、個数は `tests/unsafe_count.rs` の表が固定する。
//! GEMM の比較の腕（`coopmat`・`external`・`launch`・`metallib` の module と `run_g5`・`run_g6`・`run_g7`・2 つの性能の入口）と描画の比較の腕は、核の試験専用の
//! feature `test-support` を要るので、この crate の feature `gemm-gate`（既定で有効）の裏に置く。単要素の加算と `source` は
//! feature 無しで使える（`measure-clock-resolution` は既定の feature を外して依存する）。
//! `run_single_element_add_gpu_times` は固定のソース（[`source::ELEMENTWISE_SOURCE_SHA256`]）の f32 の加算を要素数 1 で投入し、
//! 投入ごとの CPU の時間と GPU の時間に、device の名前と最後の出力の値を添えて [`single_add`] の型で返す（TASK-2950 のポインタ）。`unsafe fn` ではない。
//! 門の 1 セルを device で流す試験は `tests/gate.rs`（`run_g6`）・`tests/gate_g7.rs`（`run_g7`）・`tests/gate_g5.rs`（`run_g5`）にあり、いずれも `#[ignore]` 付き。
//! 要素数 1 の加算の試験は `tests/single_element_add_gpu_times.rs` にある。入力の拒否の 1 本は macOS で通常実行され、
//! 固定のソースの受理と device での投入の 2 本が `#[ignore]` 付き。

use std::fmt;

#[cfg(feature = "gemm-gate")]
pub mod coopmat;
#[cfg(feature = "gemm-gate")]
pub mod draw_gate;
#[cfg(feature = "gemm-gate")]
pub mod external;
#[cfg(feature = "gemm-gate")]
pub mod launch;
pub mod single_add;
pub mod source;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod metal;
#[cfg(all(target_os = "macos", feature = "gemm-gate"))]
mod metallib;

#[cfg(target_os = "macos")]
pub use metal::run_single_element_add_gpu_times;
#[cfg(all(target_os = "macos", feature = "gemm-gate"))]
pub use metal::{run_draw_gate_row, run_g5, run_g5_perf, run_g6, run_g7, run_g7_perf};

/// 投入した metallib の pipeline について読み出した事実。
#[cfg(feature = "gemm-gate")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MetallibFacts {
    /// pipeline が受け付ける threadgroup あたりのスレッド数の上限。
    pub max_total_threads_per_threadgroup: usize,
    /// 読み込んだ metallib のバイト列の sha256。
    pub metallib_sha256: [u8; 32],
}

/// 実行時に照らしたソースの pipeline について読み出した事実。
#[cfg(feature = "gemm-gate")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceFacts {
    /// pipeline が受け付ける threadgroup あたりのスレッド数の上限。
    pub max_total_threads_per_threadgroup: usize,
    /// 照合を通ったソースについて計算した sha256。
    pub source_sha256: [u8; 32],
}

/// 投入した pipeline について読み出した事実。
#[cfg(feature = "gemm-gate")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipelineFacts {
    /// pipeline が受け付ける threadgroup あたりのスレッド数の上限。
    pub max_total_threads_per_threadgroup: usize,
    /// 設定した threadgroup のメモリ長（index 0）。
    pub threadgroup_memory_length: usize,
}

/// 腕の失敗。文言は固定の英語で、パス・ハッシュ・ソース・入力の値を含まない。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArmError {
    /// このセルは腕の対象外。
    UnsupportedCell,
    /// 入力の dtype がセルと食い違う。
    DtypeMismatch,
    /// 入力・出力の長さまたは次元が食い違う。
    LengthMismatch,
    /// 既定の device が無い。
    NoDevice,
    /// コンパイルのオプションの設定の関数が無い。
    MissingCompileOption,
    /// ライブラリのコンパイルに失敗した。
    CompileFailed,
    /// 入口の関数を作れなかった。
    FunctionFailed,
    /// pipeline を作れなかった。
    PipelineFailed,
    /// スレッド数が pipeline の上限を超える。
    ThreadsExceeded,
    /// バッファまたは文字列の確保に失敗した。
    AllocationFailed,
    /// 投入が完了しなかった。
    SubmitFailed,
    /// device が、腕の要る機能を持たない。
    DeviceUnsupported,
    /// 寸法の計算があふれた。
    Overflow,
    /// カーネルのソースが固定のハッシュと一致しない。
    SourceMismatch,
    /// offline compiler が失敗した。
    ToolFailed,
    /// 作業のディレクトリまたはファイルの操作に失敗した。
    WorkDirFailed,
    /// metallib の読み込みに失敗した。
    LibraryLoadFailed,
    /// この腕には検証レイヤーが有効な環境が要る。
    ValidationLayerRequired,
    /// カーネルの設定が未設定または不正。
    KernelSettingsInvalid,
    /// 投入の結果の値が、投入の回数から決まる期待と一致しない。
    OutputMismatch,
    /// GPU の時刻が有限でない・始まりが 0 以下・終わりが始まりより前・整数の ns に収まらない。
    /// `GPUStartTime` か `GPUEndTime` のセレクタが実装されていない環境でも返す。
    InvalidGpuTime,
}

impl fmt::Display for ArmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            ArmError::UnsupportedCell => "cell is not supported by this arm",
            ArmError::DtypeMismatch => "input dtype does not match the cell",
            ArmError::LengthMismatch => "length or dimension mismatch",
            ArmError::NoDevice => "no default Metal device",
            ArmError::MissingCompileOption => "compile option setter is unavailable",
            ArmError::CompileFailed => "library compilation failed",
            ArmError::FunctionFailed => "kernel function creation failed",
            ArmError::PipelineFailed => "pipeline creation failed",
            ArmError::ThreadsExceeded => "thread count exceeds the pipeline limit",
            ArmError::AllocationFailed => "allocation failed",
            ArmError::SubmitFailed => "command buffer did not complete",
            ArmError::DeviceUnsupported => "the device lacks a feature this arm needs",
            ArmError::SourceMismatch => "kernel source differs from the pinned digest",
            ArmError::Overflow => "size computation overflowed",
            ArmError::ToolFailed => "offline shader compiler failed",
            ArmError::WorkDirFailed => "work directory operation failed",
            ArmError::LibraryLoadFailed => "metallib loading failed",
            ArmError::ValidationLayerRequired => "validation layer is required for this arm",
            ArmError::KernelSettingsInvalid => "kernel settings are missing or invalid",
            ArmError::OutputMismatch => "output differs from the value implied by the launch count",
            ArmError::InvalidGpuTime => "GPU timestamps are not usable",
        };
        f.write_str(text)
    }
}

impl std::error::Error for ArmError {}
