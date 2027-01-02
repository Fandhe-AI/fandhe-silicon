//! 描画と mesh のパイプラインを作るときに渡す記述子の型の置き場（TASK-2260）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。値は検査せずに保持する。

use crate::binding::PipelineLayout;
use crate::execution::{CudaCOptions, FunctionConstant, MslFloatFunctions, MslMathMode};
use crate::graphics::{
    ColorTargetState, DepthStencilState, MultisampleState, PrimitiveState, VertexBufferLayout,
    ViewMask,
};
use crate::pipeline_cache::PipelineCacheHandle;
use crate::pipeline_input_kind::PipelineInputKind;
use crate::shader_runtime_checks::WgslOptions;

/// シェーダーの成果物。[`crate::execution::PipelineInput`] の variant と 1 対 1 で、入口の名前は持たない。
///
/// 欄の意味は同じ名前の `PipelineInput` の variant と同じ。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum ShaderModuleSource<'a> {
    /// MSL のソース。
    Msl {
        /// MSL のソース文字列。
        source: &'a str,
    },
    /// SPIR-V のワード列。
    SpirV {
        /// SPIR-V のワード列。
        words: &'a [u32],
    },
    /// CUDA C のソース。
    CudaC {
        /// CUDA C のソース文字列。
        source: &'a str,
    },
    /// PTX のテキスト。
    Ptx {
        /// PTX のテキスト。
        source: &'a str,
    },
    /// DXIL のバイト列。
    Dxil {
        /// DXIL のバイト列。
        bytes: &'a [u8],
    },
    /// WGSL のソース。
    Wgsl {
        /// WGSL のソース文字列。
        source: &'a str,
    },
    /// function constant で特殊化する MSL のソース。
    MslSpecialized {
        /// MSL のソース文字列。
        source: &'a str,
        /// 特殊化に使う function constant の並び。
        function_constants: &'a [FunctionConstant],
    },
    /// コンパイルの選択を伴う MSL のソース。
    MslWithOptions {
        /// MSL のソース文字列。
        source: &'a str,
        /// 算術の数学モード。
        math_mode: MslMathMode,
    },
    /// 特殊化とコンパイルの選択を両方伴う MSL のソース。
    MslSpecializedWithOptions {
        /// MSL のソース文字列。
        source: &'a str,
        /// 特殊化に使う function constant の並び。
        function_constants: &'a [FunctionConstant],
        /// 算術の数学モード。
        math_mode: MslMathMode,
        /// 浮動小数点関数の精度の選択。
        float_functions: MslFloatFunctions,
    },
    /// コンパイルの選択を伴う CUDA C のソース。
    CudaCWithOptions {
        /// CUDA C のソース文字列。
        source: &'a str,
        /// コンパイルの選択。
        options: CudaCOptions<'a>,
    },
    /// 実行時の検査の指定を伴う WGSL のソース。
    WgslWithOptions {
        /// WGSL のソース文字列。
        source: &'a str,
        /// 実行時の検査の指定。
        options: WgslOptions,
    },
    /// コンパイル済みの Metal のライブラリ（`metallib`）のバイト列。どの描画の作成も受けない。
    Metallib {
        /// `metallib` のファイルの中身。
        bytes: &'a [u8],
    },
}

impl ShaderModuleSource<'_> {
    /// 成果物の種類。
    pub(crate) const fn kind(&self) -> PipelineInputKind {
        match self {
            Self::Msl { .. } => PipelineInputKind::Msl,
            Self::SpirV { .. } => PipelineInputKind::SpirV,
            Self::CudaC { .. } => PipelineInputKind::CudaC,
            Self::Ptx { .. } => PipelineInputKind::Ptx,
            Self::Dxil { .. } => PipelineInputKind::Dxil,
            Self::Wgsl { .. } => PipelineInputKind::Wgsl,
            Self::MslSpecialized { .. } => PipelineInputKind::MslSpecialized,
            Self::MslWithOptions { .. } => PipelineInputKind::MslWithOptions,
            Self::MslSpecializedWithOptions { .. } => PipelineInputKind::MslSpecializedWithOptions,
            Self::CudaCWithOptions { .. } => PipelineInputKind::CudaCWithOptions,
            Self::WgslWithOptions { .. } => PipelineInputKind::WgslWithOptions,
            Self::Metallib { .. } => PipelineInputKind::Metallib,
        }
    }
}

/// 頂点の段の指定。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct VertexState<'a> {
    /// シェーダーの成果物。
    pub module: ShaderModuleSource<'a>,
    /// 入口の名前。
    pub entry_point: Option<&'a str>,
    /// 頂点バッファの配置の並び。`None` は空きの枠。
    pub buffers: &'a [Option<VertexBufferLayout<'a>>],
}

impl<'a> VertexState<'a> {
    /// `entry_point` は `None`、`buffers` は空で作る。
    #[must_use]
    pub fn new(module: ShaderModuleSource<'a>) -> Self {
        Self {
            module,
            entry_point: None,
            buffers: &[],
        }
    }
}

/// フラグメントの段の指定。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct FragmentState<'a> {
    /// シェーダーの成果物。
    pub module: ShaderModuleSource<'a>,
    /// 入口の名前。
    pub entry_point: Option<&'a str>,
    /// 色の出力の並び。`None` は空きの枠。
    pub targets: &'a [Option<ColorTargetState>],
}

impl<'a> FragmentState<'a> {
    /// `entry_point` は `None`、`targets` は空で作る。
    #[must_use]
    pub fn new(module: ShaderModuleSource<'a>) -> Self {
        Self {
            module,
            entry_point: None,
            targets: &[],
        }
    }
}

/// task の段の指定。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct TaskState<'a> {
    /// シェーダーの成果物。
    pub module: ShaderModuleSource<'a>,
    /// 入口の名前。
    pub entry_point: Option<&'a str>,
}

impl<'a> TaskState<'a> {
    /// `entry_point` は `None` で作る。
    #[must_use]
    pub fn new(module: ShaderModuleSource<'a>) -> Self {
        Self {
            module,
            entry_point: None,
        }
    }
}

/// mesh の段の指定。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct MeshState<'a> {
    /// シェーダーの成果物。
    pub module: ShaderModuleSource<'a>,
    /// 入口の名前。
    pub entry_point: Option<&'a str>,
}

impl<'a> MeshState<'a> {
    /// `entry_point` は `None` で作る。
    #[must_use]
    pub fn new(module: ShaderModuleSource<'a>) -> Self {
        Self {
            module,
            entry_point: None,
        }
    }
}

/// 色の出力の並び。フラグメントの段が無ければ空。
fn fragment_targets<'a>(fragment: Option<&FragmentState<'a>>) -> &'a [Option<ColorTargetState>] {
    fragment.map_or(&[], |f| f.targets)
}

/// 描画のパイプラインの記述子。
///
/// 外の crate は [`RenderPipelineDescriptor::new`] で作り、欄へ代入する。
///
/// ```
/// use fandhe_silicon_core::graphics::{
///     RenderPipelineDescriptor, ShaderModuleSource, VertexState,
/// };
/// let vertex = VertexState::new(ShaderModuleSource::Wgsl { source: "" });
/// let desc = RenderPipelineDescriptor::new(vertex);
/// assert!(desc.fragment.is_none() && desc.color_targets().is_empty());
/// ```
///
/// 構造体式は外の crate では書けない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::graphics::{
///     MultisampleState, PrimitiveState, RenderPipelineDescriptor, ShaderModuleSource, VertexState,
/// };
/// let _ = RenderPipelineDescriptor {
///     label: None,
///     vertex: VertexState::new(ShaderModuleSource::Wgsl { source: "" }),
///     fragment: None,
///     layout: None,
///     primitive: PrimitiveState::default(),
///     depth_stencil: None,
///     multisample: MultisampleState::default(),
///     multiview_mask: None,
///     cache: None,
/// };
/// ```
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RenderPipelineDescriptor<'a> {
    /// 名前。
    pub label: Option<&'a str>,
    /// 頂点の段。
    pub vertex: VertexState<'a>,
    /// フラグメントの段。
    pub fragment: Option<FragmentState<'a>>,
    /// パイプラインの配置。
    pub layout: Option<&'a PipelineLayout>,
    /// 図形の組み方。
    pub primitive: PrimitiveState,
    /// 深度・ステンシルの状態。
    pub depth_stencil: Option<DepthStencilState>,
    /// 複数サンプルの状態。
    pub multisample: MultisampleState,
    /// 描く view のマスク。
    pub multiview_mask: Option<ViewMask>,
    /// パイプラインのキャッシュ。
    pub cache: Option<&'a PipelineCacheHandle>,
}

impl<'a> RenderPipelineDescriptor<'a> {
    /// `Option` の欄は `None`、`primitive`・`multisample` は既定で作る。
    #[must_use]
    pub fn new(vertex: VertexState<'a>) -> Self {
        Self {
            label: None,
            vertex,
            fragment: None,
            layout: None,
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        }
    }

    /// 色の出力の並び。`fragment` が `None` なら空。
    #[must_use]
    pub fn color_targets(&self) -> &'a [Option<ColorTargetState>] {
        fragment_targets(self.fragment.as_ref())
    }
}

/// mesh shader を使う描画のパイプラインの記述子。
///
/// 外の crate は [`MeshPipelineDescriptor::new`] で作り、欄へ代入する。
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct MeshPipelineDescriptor<'a> {
    /// 名前。
    pub label: Option<&'a str>,
    /// task の段。
    pub task: Option<TaskState<'a>>,
    /// mesh の段。
    pub mesh: MeshState<'a>,
    /// フラグメントの段。
    pub fragment: Option<FragmentState<'a>>,
    /// パイプラインの配置。
    pub layout: Option<&'a PipelineLayout>,
    /// 図形の組み方。
    pub primitive: PrimitiveState,
    /// 深度・ステンシルの状態。
    pub depth_stencil: Option<DepthStencilState>,
    /// 複数サンプルの状態。
    pub multisample: MultisampleState,
    /// 描く view のマスク。
    pub multiview_mask: Option<ViewMask>,
    /// パイプラインのキャッシュ。
    pub cache: Option<&'a PipelineCacheHandle>,
}

impl<'a> MeshPipelineDescriptor<'a> {
    /// `Option` の欄は `None`、`primitive`・`multisample` は既定で作る。
    #[must_use]
    pub fn new(mesh: MeshState<'a>) -> Self {
        Self {
            label: None,
            task: None,
            mesh,
            fragment: None,
            layout: None,
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        }
    }

    /// 色の出力の並び。`fragment` が `None` なら空。
    #[must_use]
    pub fn color_targets(&self) -> &'a [Option<ColorTargetState>] {
        fragment_targets(self.fragment.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::PipelineInput;
    use crate::texture_format::TextureFormat;

    const WGSL: ShaderModuleSource<'static> = ShaderModuleSource::Wgsl { source: "" };

    // `_` の腕を持たないので、どちらかに variant を足すと落ちる。
    fn to_input(module: ShaderModuleSource<'_>) -> PipelineInput<'_> {
        use PipelineInput as P;
        use ShaderModuleSource as S;
        let entry_point = "main";
        match module {
            S::Msl { source } => P::Msl {
                source,
                entry_point,
            },
            S::SpirV { words } => P::SpirV { words, entry_point },
            S::CudaC { source } => P::CudaC {
                source,
                entry_point,
            },
            S::Ptx { source } => P::Ptx {
                source,
                entry_point,
            },
            S::Dxil { bytes } => P::Dxil { bytes, entry_point },
            S::Wgsl { source } => P::Wgsl {
                source,
                entry_point,
            },
            S::MslSpecialized {
                source,
                function_constants,
            } => P::MslSpecialized {
                source,
                entry_point,
                function_constants,
            },
            S::MslWithOptions { source, math_mode } => P::MslWithOptions {
                source,
                entry_point,
                math_mode,
            },
            S::MslSpecializedWithOptions {
                source,
                function_constants,
                math_mode,
                float_functions,
            } => P::MslSpecializedWithOptions {
                source,
                entry_point,
                function_constants,
                math_mode,
                float_functions,
            },
            S::CudaCWithOptions { source, options } => P::CudaCWithOptions {
                source,
                entry_point,
                options,
            },
            S::WgslWithOptions { source, options } => P::WgslWithOptions {
                source,
                entry_point,
                options,
            },
            S::Metallib { bytes } => P::Metallib { bytes, entry_point },
        }
    }

    #[test]
    fn module_sources_match_pipeline_input_kinds() {
        use ShaderModuleSource as S;
        let source = "";
        let math_mode = MslMathMode::Safe;
        let float_functions = MslFloatFunctions::Fast;
        let samples = [
            S::Msl { source },
            S::SpirV { words: &[] },
            S::CudaC { source },
            S::Ptx { source },
            S::Dxil { bytes: &[] },
            S::Wgsl { source },
            S::MslSpecialized {
                source,
                function_constants: &[],
            },
            S::MslWithOptions { source, math_mode },
            S::MslSpecializedWithOptions {
                source,
                function_constants: &[],
                math_mode,
                float_functions,
            },
            S::CudaCWithOptions {
                source,
                options: CudaCOptions::new(),
            },
            S::WgslWithOptions {
                source,
                options: WgslOptions::default(),
            },
            S::Metallib { bytes: &[] },
        ];
        let kinds: Vec<_> = samples
            .into_iter()
            .map(|m| {
                let kind = m.kind();
                assert_eq!(to_input(m).kind(), kind);
                kind
            })
            .collect();
        assert_eq!(kinds, PipelineInputKind::ALL);
    }

    #[test]
    fn stage_states_have_empty_defaults() {
        let v = VertexState::new(WGSL);
        assert!(v.entry_point.is_none() && v.buffers.is_empty());
        let f = FragmentState::new(WGSL);
        assert!(f.entry_point.is_none() && f.targets.is_empty());
        assert!(TaskState::new(WGSL).entry_point.is_none());
        assert!(MeshState::new(WGSL).entry_point.is_none());
    }

    #[test]
    fn render_descriptor_new_fills_defaults() {
        let d = RenderPipelineDescriptor::new(VertexState::new(WGSL));
        assert!(d.label.is_none() && d.fragment.is_none() && d.layout.is_none());
        assert!(d.depth_stencil.is_none() && d.multiview_mask.is_none() && d.cache.is_none());
        assert_eq!(d.primitive, PrimitiveState::default());
        assert_eq!(d.multisample, MultisampleState::default());
    }

    #[test]
    fn mesh_descriptor_new_fills_defaults() {
        let d = MeshPipelineDescriptor::new(MeshState::new(WGSL));
        assert!(d.label.is_none() && d.task.is_none() && d.fragment.is_none());
        assert!(d.layout.is_none() && d.depth_stencil.is_none());
        assert!(d.multiview_mask.is_none() && d.cache.is_none());
        assert_eq!(d.primitive, PrimitiveState::default());
        assert_eq!(d.multisample, MultisampleState::default());
    }

    #[test]
    fn color_targets_follow_fragment_state() {
        let targets = [None, Some(ColorTargetState::new(TextureFormat::Rgba8Unorm))];
        let mut fragment = FragmentState::new(WGSL);
        fragment.targets = &targets;

        let mut render = RenderPipelineDescriptor::new(VertexState::new(WGSL));
        assert!(render.color_targets().is_empty());
        render.fragment = Some(fragment.clone());
        assert_eq!(render.color_targets(), &targets);

        let mut mesh = MeshPipelineDescriptor::new(MeshState::new(WGSL));
        assert!(mesh.color_targets().is_empty());
        mesh.fragment = Some(fragment);
        assert_eq!(mesh.color_targets(), &targets);
    }
}
