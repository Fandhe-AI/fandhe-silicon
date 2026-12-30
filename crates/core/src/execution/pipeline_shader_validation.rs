//! パイプラインごとのシェーダーの検証の指定の型（TASK-1570 のポインタ）。
//!
//! `ComputeOps` の `create_pipeline_with_validation`・`create_pipeline_checked_with_validation` に渡す。

/// 作るパイプラインにシェーダーの検証を効かせるかの指定。
///
/// ```
/// use fandhe_silicon_core::execution::PipelineShaderValidation;
///
/// assert_eq!(
///     PipelineShaderValidation::default(),
///     PipelineShaderValidation::Default
/// );
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum PipelineShaderValidation {
    /// 指定しない。指定の無い作成と同じ結果になる。
    #[default]
    Default,
    /// このパイプラインに検証を効かせるよう指定する。扱えない所と、作ったパイプラインで有効にならなかった所では、
    /// パイプラインを返さずエラーを返す。
    Enabled,
}
