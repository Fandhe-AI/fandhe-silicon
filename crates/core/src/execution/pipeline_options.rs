//! compute のパイプラインの中身を決める、作成の指定の型。
//!
//! 値を持つだけで、作成の口も背後実装も呼ばない。対応づけ: TASK-2040（ポインタのみ）。

/// compute のパイプラインの作成の指定。
///
/// 使う入れ物を渡す `pipeline_cache::PipelineCreationOptions` とは別の型で、作るパイプラインの中身を決める値を持つ。
///
/// ```
/// use fandhe_silicon_core::execution::ComputePipelineOptions;
/// let filled = ComputePipelineOptions::new(true);
/// assert!(filled.zero_initialize_workgroup_memory());
/// assert_ne!(filled, ComputePipelineOptions::new(false));
/// ```
///
/// 既定の値は無い。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::execution::ComputePipelineOptions;
/// let _ = ComputePipelineOptions::default();
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::execution::ComputePipelineOptions;
/// let _ = ComputePipelineOptions { zero_initialize_workgroup_memory: true };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct ComputePipelineOptions {
    zero_initialize_workgroup_memory: bool,
}

impl ComputePipelineOptions {
    /// 共有メモリを使う前に 0 で埋めるかを、明示して作る。
    #[must_use]
    pub const fn new(zero_initialize_workgroup_memory: bool) -> Self {
        Self {
            zero_initialize_workgroup_memory,
        }
    }

    /// 共有メモリを使う前に 0 で埋める指定なら `true`。
    #[must_use]
    pub const fn zero_initialize_workgroup_memory(&self) -> bool {
        self.zero_initialize_workgroup_memory
    }
}
