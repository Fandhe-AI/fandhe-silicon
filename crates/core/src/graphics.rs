//! 描画の公開の型と、描画の操作の trait [`GraphicsOps`] を置く module（TASK-837、DEV-63 のポインタ）。
//!
//! feature `graphics` の裏にあり、feature の無い構成では module ごと無い。
//! `PixelFormat`・`DepthFormat` から `TextureFormat` への変換（TASK-1312）も置く。
//! 描画パスの状態の値の型と、範囲つきの描画の範囲の型と検査・能力の要求を作る関数も置く。
//! 描画パスの状態を設定する操作も trait にある。
//! 記述子 [`RenderPipelineDescriptor`] から描画パイプラインを作る操作も trait にある。
//! mesh shader の描画の操作も trait にある。
//! 範囲つきの描画とインデックス付きの描画の操作も trait にある（TASK-838）。
//! デバッグ用のマーカーとグループの操作も trait にあり、名前の検査は [`check_debug_label`]。

use crate::binding::BindGroup;
use crate::capability_requirement::{Requirement, merge_requirements};
use crate::error::ContractError;
use crate::execution::{
    __BackendSharedEncoderCloser, BindingLayout, CommandEncoder, ConstantBinding, EncoderCloser,
    ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken,
};
use crate::memory::BufferHandle;
use crate::query_set::QuerySetHandle;
use crate::render_target::RenderTargetHandle;
use crate::texture_format::TextureFormat;

/// 色の描画先の画素の形式。外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::PixelFormat;
/// fn f(p: PixelFormat) -> u8 {
///     match p {
///         PixelFormat::Rgba8Unorm => 0,
///         PixelFormat::Bgra8Unorm => 1,
///         PixelFormat::Rgba32Float => 2,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PixelFormat {
    /// 8 bit 4 成分の正規化整数（R, G, B, A の順）。
    Rgba8Unorm,
    /// 8 bit 4 成分の正規化整数（B, G, R, A の順）。
    Bgra8Unorm,
    /// 32 bit 浮動小数点 4 成分。
    Rgba32Float,
}

/// 深度の描画先の形式。外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::DepthFormat;
/// fn f(d: DepthFormat) -> u8 {
///     match d {
///         DepthFormat::Depth32Float => 0,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DepthFormat {
    /// 32 bit 浮動小数点の深度。
    Depth32Float,
}

/// 同じ名前の `TextureFormat` の値を返す。失敗しない（TASK-1312）。
///
/// ```
/// use fandhe_silicon_core::graphics::PixelFormat;
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// assert_eq!(TextureFormat::from(PixelFormat::Bgra8Unorm), TextureFormat::Bgra8Unorm);
/// ```
impl From<PixelFormat> for TextureFormat {
    fn from(p: PixelFormat) -> Self {
        match p {
            PixelFormat::Rgba8Unorm => TextureFormat::Rgba8Unorm,
            PixelFormat::Bgra8Unorm => TextureFormat::Bgra8Unorm,
            PixelFormat::Rgba32Float => TextureFormat::Rgba32Float,
        }
    }
}

/// 同じ名前の `TextureFormat` の値を返す。失敗しない（TASK-1312）。
///
/// ```
/// use fandhe_silicon_core::graphics::DepthFormat;
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// let f: TextureFormat = DepthFormat::Depth32Float.into();
/// assert_eq!(f, TextureFormat::Depth32Float);
/// ```
impl From<DepthFormat> for TextureFormat {
    fn from(d: DepthFormat) -> Self {
        match d {
            DepthFormat::Depth32Float => TextureFormat::Depth32Float,
        }
    }
}

/// 深度とステンシルの比較関数。既定は `Always`。
/// 外の crate からは、ワイルドカードの腕の無い `match` は書けない。
///
/// ```compile_fail,E0004
/// use fandhe_silicon_core::graphics::CompareFunction;
/// fn f(c: CompareFunction) -> u8 {
///     match c {
///         CompareFunction::Never => 0,
///         CompareFunction::Less => 1,
///         CompareFunction::Equal => 2,
///         CompareFunction::LessEqual => 3,
///         CompareFunction::Greater => 4,
///         CompareFunction::NotEqual => 5,
///         CompareFunction::GreaterEqual => 6,
///         CompareFunction::Always => 7,
///     }
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum CompareFunction {
    /// 常に通さない。
    Never,
    /// 新しい値（ステンシルでは参照値）が、描画先の値より小さいとき通す。
    Less,
    /// 2 つの値が等しいとき通す。
    Equal,
    /// 新しい値（ステンシルでは参照値）が、描画先の値以下のとき通す。
    LessEqual,
    /// 新しい値（ステンシルでは参照値）が、描画先の値より大きいとき通す。
    Greater,
    /// 2 つの値が違うとき通す。
    NotEqual,
    /// 新しい値（ステンシルでは参照値）が、描画先の値以上のとき通す。
    GreaterEqual,
    /// 常に通す。
    #[default]
    Always,
}

impl CompareFunction {
    /// ステンシルの比較で参照値を使うか。`Never`・`Always` のとき `false`。
    #[must_use]
    pub const fn needs_ref_value(self) -> bool {
        match self {
            Self::Never | Self::Always => false,
            Self::Less
            | Self::Equal
            | Self::LessEqual
            | Self::Greater
            | Self::NotEqual
            | Self::GreaterEqual => true,
        }
    }
}

/// 深度の描画先の設定。欄は公開で、外の crate が構造体式で作れる。
///
/// ```
/// use fandhe_silicon_core::graphics::{CompareFunction, DepthConfig, DepthFormat};
/// let c = DepthConfig {
///     format: DepthFormat::Depth32Float,
///     clear_value: 1.0,
///     compare: CompareFunction::Less,
///     write_enabled: true,
/// };
/// assert_eq!(c, c);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthConfig {
    /// 深度の形式。
    pub format: DepthFormat,
    /// 消去に使う深度の値。
    pub clear_value: f32,
    /// 深度の比較関数。
    pub compare: CompareFunction,
    /// 深度の書き込みを許すか。
    pub write_enabled: bool,
}

/// 描画の記録先。欄は非公開で、`Clone`・`Copy` を実装しない。[`GraphicsOps::submit_render`] に値で渡す。
///
/// `__backend_*` は背後実装だけが使う口で、`__backend_new` は safe で誰でも値を作れる。
/// 読み出しの口は組み立てで渡した値を返す。
/// `__backend_new_shared` で作った記録先は、破棄されると `Drop` で背後実装の hook の `close` を 1 回呼ぶ。
/// `submit_render` に渡した記録先も、渡した先で破棄されるときに同じく呼ぶ（背後実装が hook を外した場合を除く）。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::RenderEncoder;
/// let e = RenderEncoder::__backend_new(5, 3, 1);
/// assert_eq!(e.__backend_generation(), 5);
/// assert_eq!(e.__backend_id(), 3);
/// assert_eq!(e.__backend_device_id(), 1);
/// assert_eq!(e.__backend_rejected(), None);
/// let r = RenderEncoder::__backend_new_rejected(5, 3, 1, ContractError::DeviceMismatch);
/// assert_eq!(r.__backend_rejected(), Some(&ContractError::DeviceMismatch));
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::graphics::RenderEncoder;
/// let _ = RenderEncoder { generation: 5, id: 3, device_id: 1, rejected: None, open_groups: 0, used_queries: Default::default(), closer: loop {} };
/// ```
///
/// `clone` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::graphics::RenderEncoder;
/// let e = RenderEncoder::__backend_new(5, 3, 1);
/// let _ = e.clone();
/// ```
pub struct RenderEncoder {
    generation: u64,
    id: u64,
    device_id: u64,
    rejected: Option<ContractError>,
    open_groups: u64,
    used_queries: std::collections::BTreeSet<(u64, u32)>,
    closer: EncoderCloser,
}

impl RenderEncoder {
    /// 背後実装向けの組み立ての口。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new(generation: u64, id: u64, device_id: u64) -> Self {
        Self {
            generation,
            id,
            device_id,
            rejected: None,
            open_groups: 0,
            used_queries: std::collections::BTreeSet::new(),
            closer: EncoderCloser::None,
        }
    }

    /// 背後実装向けの組み立ての口。device が持つ共有の hook を `Arc` の複製で渡す。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new_shared(
        generation: u64,
        id: u64,
        device_id: u64,
        closer: std::sync::Arc<dyn __BackendSharedEncoderCloser>,
    ) -> Self {
        let mut encoder = Self::__backend_new(generation, id, device_id);
        encoder.closer = EncoderCloser::Shared(closer);
        encoder
    }

    /// 背後実装向けの組み立ての口（エラーの値つき）。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new_rejected(
        generation: u64,
        id: u64,
        device_id: u64,
        error: ContractError,
    ) -> Self {
        Self {
            generation,
            id,
            device_id,
            rejected: Some(error),
            open_groups: 0,
            used_queries: std::collections::BTreeSet::new(),
            closer: EncoderCloser::None,
        }
    }

    /// 背後実装向けの口。`Drop` で呼ぶ hook を外す。呼ぶ側が記録先を先に片付けていること。
    #[doc(hidden)]
    pub fn __backend_disarm_closer(&mut self) {
        self.closer = EncoderCloser::None;
    }

    /// 背後実装向けの読み出しの口（世代）。
    #[doc(hidden)]
    pub fn __backend_generation(&self) -> u64 {
        self.generation
    }

    /// 背後実装向けの読み出しの口（識別子）。
    #[doc(hidden)]
    pub fn __backend_id(&self) -> u64 {
        self.id
    }

    /// 背後実装向けの読み出しの口（所属する device の識別子）。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }

    /// 背後実装向けの読み出しの口（組み立てで渡したエラーの値）。
    #[doc(hidden)]
    pub fn __backend_rejected(&self) -> Option<&ContractError> {
        self.rejected.as_ref()
    }

    /// 背後実装向けの読み出しの口（開いているデバッグ用のグループの数）。
    #[doc(hidden)]
    pub fn __backend_open_groups(&self) -> u64 {
        self.open_groups
    }

    /// 背後実装向けの口（グループを 1 つ開く）。数があふれるときは拒み、数を変えない。
    #[doc(hidden)]
    pub fn __backend_push_group(&mut self) -> Result<(), ContractError> {
        self.open_groups = self.open_groups.checked_add(1).ok_or_else(|| {
            ContractError::InvalidArgument("debug group count overflows".to_string())
        })?;
        Ok(())
    }

    /// 背後実装向けの口（グループを 1 つ閉じる）。開いたグループが無いときは拒み、数を変えない。
    #[doc(hidden)]
    pub fn __backend_pop_group(&mut self) -> Result<(), ContractError> {
        self.open_groups = self.open_groups.checked_sub(1).ok_or_else(|| {
            ContractError::InvalidArgument("no open debug group to pop".to_string())
        })?;
        Ok(())
    }

    /// 背後実装向けの口（使った問合せの（組の識別子, 添字）を 1 つ登録する）。
    /// 同じ対が既にあるときは拒み、数えは変えない。
    #[doc(hidden)]
    pub fn __backend_use_query(&mut self, set_id: u64, index: u32) -> Result<(), ContractError> {
        if !self.used_queries.insert((set_id, index)) {
            return Err(ContractError::InvalidArgument(
                "query index is already used in this encoder".to_string(),
            ));
        }
        Ok(())
    }

    /// 背後実装向けの読み出しの口（使った組の識別子。重ならない形の昇順）。
    #[doc(hidden)]
    pub fn __backend_used_query_set_ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.used_queries.iter().map(|&(id, _)| id).collect();
        ids.dedup();
        ids
    }
}

impl std::fmt::Debug for RenderEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderEncoder")
            .field("generation", &self.generation)
            .field("id", &self.id)
            .field("device_id", &self.device_id)
            .field("rejected", &self.rejected)
            .field("open_groups", &self.open_groups)
            .field("used_queries", &self.used_queries)
            .finish_non_exhaustive()
    }
}

impl Drop for RenderEncoder {
    fn drop(&mut self) {
        self.closer.close(self.id);
    }
}

/// 描画の操作の trait。背後実装が実装し、`Device::graphics()` から届く（TASK-837 のポインタ）。
///
/// `&dyn GraphicsOps` として書ける。
///
/// ```
/// use fandhe_silicon_core::graphics::{GraphicsOps, RenderEncoder};
/// fn f(g: &dyn GraphicsOps, e: RenderEncoder) {
///     let _ = g.submit_render(e, &[]);
/// }
/// ```
///
/// 描画パスの状態を設定する 8 操作（`set_pipeline`・`set_vertex_buffer`・`set_index_buffer`・`set_immediates`・`set_viewport`・`set_scissor_rect`・`set_blend_constant`・`set_stencil_reference`）に既定の本体は無い。
/// mesh shader の描画の 4 操作（`draw_mesh_tasks`・`draw_mesh_tasks_indirect`・`multi_draw_mesh_tasks_indirect`・`multi_draw_mesh_tasks_indirect_count`）にも既定の本体は無い。
/// 描画パスの問合せの 2 操作（`write_timestamp`・`begin_pipeline_statistics_query`）にも既定の本体は無い。
/// 束縛の組を設定する操作（`set_bind_group`）にも既定の本体は無い。
/// 描画パイプラインから配置を取り出す操作（`render_pipeline_binding_layout`）にも既定の本体は無い。
/// 範囲を渡して描く 2 操作（`draw_range`・`draw_indexed`）にも既定の本体は無い。
/// 記述子を受けて描画パイプラインを作る操作（`create_render_pipeline_with_descriptor`）にも既定の本体は無い。
/// 次の例は、1 操作だけを持たない実装がそれぞれ拒まれることを示す。
///
/// `set_pipeline` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `set_vertex_buffer` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `set_index_buffer` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `set_immediates` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `set_viewport` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `set_scissor_rect` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `set_blend_constant` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `set_stencil_reference` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `draw_mesh_tasks` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// 同じ実装に `draw_mesh_tasks` を足すと通る（上の例との差は、この 1 操作だけ）。
///
/// ```
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `draw_mesh_tasks_indirect` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// 同じ実装に `draw_mesh_tasks_indirect` を足すと通る（上の例との差は、この 1 操作だけ）。
///
/// ```
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `multi_draw_mesh_tasks_indirect` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// 同じ実装に `multi_draw_mesh_tasks_indirect` を足すと通る（上の例との差は、この 1 操作だけ）。
///
/// ```
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `multi_draw_mesh_tasks_indirect_count` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// 同じ実装に `multi_draw_mesh_tasks_indirect_count` を足すと通る（上の例との差は、この 1 操作だけ）。
///
/// ```
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `insert_debug_marker` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `push_debug_group` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `pop_debug_group` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `write_timestamp` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `begin_pipeline_statistics_query` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `set_bind_group` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `render_pipeline_binding_layout` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `draw_range` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `draw_indexed` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_descriptor(&self, _desc: &RenderPipelineDescriptor<'_>) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
///
/// `create_render_pipeline_with_descriptor` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// # use fandhe_silicon_core::binding::BindGroup;
/// # use fandhe_silicon_core::error::ContractError;
/// # use fandhe_silicon_core::execution::{BindingLayout, CommandEncoder, ConstantBinding, ImportedSemaphoreHandle, PipelineHandle, PipelineInput, SubmitToken};
/// # use fandhe_silicon_core::graphics::{DepthConfig, DepthFormat, DrawRange, GraphicsOps, IndexFormat, IndexedDrawRange, PixelFormat, RenderEncoder, RenderPipelineDescriptor, ScissorRect, Viewport};
/// # use fandhe_silicon_core::memory::BufferHandle;
/// # use fandhe_silicon_core::render_target::RenderTargetHandle;
/// # use fandhe_silicon_core::query_set::QuerySetHandle;
/// struct G;
/// impl GraphicsOps for G {
///     fn create_render_pipeline(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_render_pipeline_with_depth(&self, _vs: PipelineInput<'_>, _fs: PipelineInput<'_>, _layout: &BindingLayout, _depth_format: DepthFormat) -> Result<PipelineHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn draw_indexed(&self, _encoder: &mut RenderEncoder, _range: IndexedDrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn render_pipeline_binding_layout(&self, _pipeline: &PipelineHandle) -> Result<BindingLayout, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target(&self, _width: u32, _height: u32, _format: PixelFormat) -> Result<RenderTargetHandle, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn create_offscreen_target_with_depth(&self, _width: u32, _height: u32, _color_format: PixelFormat, _depth: DepthConfig) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError> { Err(ContractError::DeviceMismatch) }
///     fn destroy_offscreen_target(&self, _target: RenderTargetHandle) {}
///     fn create_render_encoder(&self, _target: &RenderTargetHandle) -> RenderEncoder { loop {} }
///     fn create_render_encoder_with_depth(&self, _target: &RenderTargetHandle, _depth_target: &RenderTargetHandle, _clear_color: [f32; 4]) -> RenderEncoder { loop {} }
///     fn draw(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn draw_ex(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle, _vertex_buffer: &BufferHandle, _vertex_count: u32, _vertex_constants: &[ConstantBinding<'_>]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_range(&self, _encoder: &mut RenderEncoder, _range: DrawRange) -> Result<(), ContractError> { Ok(()) }
///     fn set_pipeline(&self, _encoder: &mut RenderEncoder, _pipeline: &PipelineHandle) -> Result<(), ContractError> { Ok(()) }
///     fn set_vertex_buffer(&self, _encoder: &mut RenderEncoder, _slot: u32, _buffer: &BufferHandle, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_index_buffer(&self, _encoder: &mut RenderEncoder, _buffer: &BufferHandle, _format: IndexFormat, _offset: u64, _size: Option<u64>) -> Result<(), ContractError> { Ok(()) }
///     fn set_immediates(&self, _encoder: &mut RenderEncoder, _offset: u32, _data: &[u8]) -> Result<(), ContractError> { Ok(()) }
///     fn set_bind_group(&self, _encoder: &mut RenderEncoder, _index: u32, _group: &BindGroup<'_>, _dynamic_offsets: &[u32]) -> Result<(), ContractError> { Ok(()) }
///     fn set_viewport(&self, _encoder: &mut RenderEncoder, _viewport: Viewport) -> Result<(), ContractError> { Ok(()) }
///     fn set_scissor_rect(&self, _encoder: &mut RenderEncoder, _rect: ScissorRect) -> Result<(), ContractError> { Ok(()) }
///     fn set_blend_constant(&self, _encoder: &mut RenderEncoder, _color: [f32; 4]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks(&self, _encoder: &mut RenderEncoder, _group_count: [u32; 3]) -> Result<(), ContractError> { Ok(()) }
///     fn draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn multi_draw_mesh_tasks_indirect_count(&self, _encoder: &mut RenderEncoder, _indirect: &BufferHandle, _indirect_offset: u64, _count_buffer: &BufferHandle, _count_offset: u64, _max_count: u32) -> Result<(), ContractError> { Ok(()) }
///     fn set_stencil_reference(&self, _encoder: &mut RenderEncoder, _reference: u32) -> Result<(), ContractError> { Ok(()) }
///     fn insert_debug_marker(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn push_debug_group(&self, _encoder: &mut RenderEncoder, _label: &str) -> Result<(), ContractError> { Ok(()) }
///     fn write_timestamp(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn pop_debug_group(&self, _encoder: &mut RenderEncoder) -> Result<(), ContractError> { Ok(()) }
///     fn begin_pipeline_statistics_query(&self, _encoder: &mut RenderEncoder, _query_set: &QuerySetHandle, _index: u32) -> Result<(), ContractError> { Ok(()) }
///     fn submit_render(&self, _encoder: RenderEncoder, _wait: &[ImportedSemaphoreHandle]) -> Result<SubmitToken, ContractError> { Err(ContractError::DeviceMismatch) }
///     fn copy_target_to_buffer(&self, _encoder: &mut CommandEncoder, _target: &RenderTargetHandle, _dst: &BufferHandle, _dst_offset: u64) -> Result<(), ContractError> { Ok(()) }
/// }
/// ```
pub trait GraphicsOps {
    /// 描画パイプラインを作る。
    fn create_render_pipeline(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError>;

    /// 深度の形式を指定して描画パイプラインを作る。
    fn create_render_pipeline_with_depth(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
    ) -> Result<PipelineHandle, ContractError>;

    /// 能力の要求の宣言を受けて、描画パイプラインを作る（TASK-2961 のポインタ）。
    ///
    /// 既定の本体は、先に `merge_requirements(&[], requirements)` で宣言を照らし、`S0`・`Unsupported` の宣言は
    /// その `InvalidArgument` を返す。宣言が空なら `create_render_pipeline(vs, fs, layout)` を 1 回呼び、結果を値のまま返す。
    /// 空でない宣言では、`create_render_pipeline` を呼ばずに
    /// `UnsupportedExtensionDefault { op: "create_render_pipeline_with_requirements" }` を返す。
    fn create_render_pipeline_with_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        merge_requirements(&[], requirements)?;
        if requirements.is_empty() {
            return self.create_render_pipeline(vs, fs, layout);
        }
        Err(ContractError::UnsupportedExtensionDefault {
            op: "create_render_pipeline_with_requirements",
        })
    }

    /// 深度の形式を指定し、能力の要求の宣言を受けて、描画パイプラインを作る（TASK-2961 のポインタ）。
    ///
    /// 既定の本体は `create_render_pipeline_with_requirements` と同じ順で照らし、宣言が空なら
    /// `create_render_pipeline_with_depth(vs, fs, layout, depth_format)` を 1 回呼ぶ。空でない宣言は
    /// `UnsupportedExtensionDefault { op: "create_render_pipeline_with_depth_and_requirements" }` を返す。
    fn create_render_pipeline_with_depth_and_requirements(
        &self,
        vs: PipelineInput<'_>,
        fs: PipelineInput<'_>,
        layout: &BindingLayout,
        depth_format: DepthFormat,
        requirements: &[Requirement],
    ) -> Result<PipelineHandle, ContractError> {
        merge_requirements(&[], requirements)?;
        if requirements.is_empty() {
            return self.create_render_pipeline_with_depth(vs, fs, layout, depth_format);
        }
        Err(ContractError::UnsupportedExtensionDefault {
            op: "create_render_pipeline_with_depth_and_requirements",
        })
    }

    /// 記述子から描画パイプラインを作る。
    ///
    /// - エラー: この作成を持たない背後実装は `Unsupported`。
    fn create_render_pipeline_with_descriptor(
        &self,
        desc: &RenderPipelineDescriptor<'_>,
    ) -> Result<PipelineHandle, ContractError>;

    /// 描画パイプラインの `BindingLayout` を値で返す（REND-36）。
    ///
    /// - 戻り値: 作る操作の引数 `layout` と `==` で等しい。状態を変えず、同じ印には何度呼んでも等しい値を返す。返した値を書き換えても、パイプラインと次の答えは変わらない。
    /// - エラー: 別の device の印は `DeviceMismatch`。この device の描画パイプラインでない印（compute のパイプラインを含む）は `InvalidArgument`。
    ///   取り出しを持たない背後実装は `Unsupported`。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::execution::{BindingLayout, PipelineHandle};
    /// use fandhe_silicon_core::graphics::GraphicsOps;
    /// fn f(g: &dyn GraphicsOps, p: &PipelineHandle) -> Result<BindingLayout, ContractError> {
    ///     g.render_pipeline_binding_layout(p)
    /// }
    /// ```
    fn render_pipeline_binding_layout(
        &self,
        pipeline: &PipelineHandle,
    ) -> Result<BindingLayout, ContractError>;

    /// オフスクリーンの描画先を作る。
    fn create_offscreen_target(
        &self,
        width: u32,
        height: u32,
        format: PixelFormat,
    ) -> Result<RenderTargetHandle, ContractError>;

    /// 色と深度の描画先の組を作る。
    fn create_offscreen_target_with_depth(
        &self,
        width: u32,
        height: u32,
        color_format: PixelFormat,
        depth: DepthConfig,
    ) -> Result<(RenderTargetHandle, RenderTargetHandle), ContractError>;

    /// 描画先を破棄する（TEX-13 のポインタ）。handle を値で受けて消費し、`Result` は返さない。
    /// `create_offscreen_target_with_depth` が返す色と深度の handle は、それぞれをこの操作で破棄する。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::GraphicsOps;
    /// use fandhe_silicon_core::render_target::RenderTargetHandle;
    /// fn f(g: &dyn GraphicsOps, t: RenderTargetHandle) {
    ///     g.destroy_offscreen_target(t);
    /// }
    /// ```
    ///
    /// 破棄の後に同じ handle を使う呼び出しはコンパイルで拒まれる。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::graphics::GraphicsOps;
    /// use fandhe_silicon_core::render_target::RenderTargetHandle;
    /// fn f(g: &dyn GraphicsOps, t: RenderTargetHandle) {
    ///     g.destroy_offscreen_target(t);
    ///     let _ = g.create_render_encoder(&t);
    /// }
    /// ```
    fn destroy_offscreen_target(&self, target: RenderTargetHandle);

    /// 描画先に描く記録先を作る。
    fn create_render_encoder(&self, target: &RenderTargetHandle) -> RenderEncoder;

    /// 深度の描画先と消去の色を添えて記録先を作る。
    fn create_render_encoder_with_depth(
        &self,
        target: &RenderTargetHandle,
        depth_target: &RenderTargetHandle,
        clear_color: [f32; 4],
    ) -> RenderEncoder;

    /// 描く。
    fn draw(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
    ) -> Result<(), ContractError>;

    /// 頂点の定数を添えて描く。
    fn draw_ex(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
        vertex_buffer: &BufferHandle,
        vertex_count: u32,
        vertex_constants: &[ConstantBinding<'_>],
    ) -> Result<(), ContractError>;

    /// パイプラインを記録先に設定する（REND-52）。
    fn set_pipeline(
        &self,
        encoder: &mut RenderEncoder,
        pipeline: &PipelineHandle,
    ) -> Result<(), ContractError>;

    /// 頂点バッファを番号の位置に設定する（REND-55）。
    fn set_vertex_buffer(
        &self,
        encoder: &mut RenderEncoder,
        slot: u32,
        buffer: &BufferHandle,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError>;

    /// インデックスバッファを設定する（REND-54）。
    fn set_index_buffer(
        &self,
        encoder: &mut RenderEncoder,
        buffer: &BufferHandle,
        format: IndexFormat,
        offset: u64,
        size: Option<u64>,
    ) -> Result<(), ContractError>;

    /// 即値のバイト列を設定する（REND-76）。
    fn set_immediates(
        &self,
        encoder: &mut RenderEncoder,
        offset: u32,
        data: &[u8],
    ) -> Result<(), ContractError>;

    /// 束縛の組と、その組に渡す動的なオフセットを、番号の位置に設定する（REND-51）。
    ///
    /// - `dynamic_offsets`: 配置の中で動的なオフセットを持つ宣言の、束縛の番号の昇順に並べる。無ければ空の並びを渡す。
    /// - 実装する側: 組は誰でも作れる値なので、下位の API へ渡す前に、組と資源の device を自分の記録に、
    ///   項目と `dynamic_offsets` を [`validate_bind_group_buffers`](crate::binding::validate_bind_group_buffers) と
    ///   [`validate_dynamic_offsets`](crate::binding::validate_dynamic_offsets) で照らす。
    ///
    /// ```
    /// use fandhe_silicon_core::binding::BindGroup;
    /// use fandhe_silicon_core::graphics::{GraphicsOps, RenderEncoder};
    /// fn f(g: &dyn GraphicsOps, e: &mut RenderEncoder, plain: &BindGroup<'_>, moved: &BindGroup<'_>) {
    ///     let _ = g.set_bind_group(e, 0, plain, &[]);
    ///     let _ = g.set_bind_group(e, 1, moved, &[256]);
    /// }
    /// ```
    fn set_bind_group(
        &self,
        encoder: &mut RenderEncoder,
        index: u32,
        group: &BindGroup<'_>,
        dynamic_offsets: &[u32],
    ) -> Result<(), ContractError>;

    /// ビューポートを設定する（REND-57）。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::{GraphicsOps, RenderEncoder, Viewport};
    /// fn f(g: &dyn GraphicsOps, e: &mut RenderEncoder) {
    ///     let v = Viewport { x: 0.0, y: 0.0, width: 1.0, height: 1.0, min_depth: 0.0, max_depth: 1.0 };
    ///     let _ = g.set_viewport(e, v);
    ///     let _ = g.set_stencil_reference(e, 0);
    /// }
    /// ```
    fn set_viewport(
        &self,
        encoder: &mut RenderEncoder,
        viewport: Viewport,
    ) -> Result<(), ContractError>;

    /// シザー矩形を設定する（REND-56）。
    fn set_scissor_rect(
        &self,
        encoder: &mut RenderEncoder,
        rect: ScissorRect,
    ) -> Result<(), ContractError>;

    /// ブレンド定数を設定する（REND-53）。
    fn set_blend_constant(
        &self,
        encoder: &mut RenderEncoder,
        color: [f32; 4],
    ) -> Result<(), ContractError>;

    /// ステンシル参照値を設定する（REND-58）。
    fn set_stencil_reference(
        &self,
        encoder: &mut RenderEncoder,
        reference: u32,
    ) -> Result<(), ContractError>;

    /// 設定済みの状態を使い、`range` の頂点とインスタンスを描く（TASK-838）。
    ///
    /// 対応しない背後実装は `Unsupported` を返す。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::{DrawRange, GraphicsOps, IndexedDrawRange, RenderEncoder};
    /// fn f(g: &dyn GraphicsOps, e: &mut RenderEncoder, r: DrawRange, i: IndexedDrawRange) {
    ///     let _ = g.draw_range(e, r);
    ///     let _ = g.draw_indexed(e, i);
    /// }
    /// ```
    fn draw_range(
        &self,
        encoder: &mut RenderEncoder,
        range: DrawRange,
    ) -> Result<(), ContractError>;

    /// 設定済みの状態とインデックスバッファを使い、`range` を描く（TASK-838）。
    ///
    /// 対応しない背後実装は `Unsupported` を返す。
    fn draw_indexed(
        &self,
        encoder: &mut RenderEncoder,
        range: IndexedDrawRange,
    ) -> Result<(), ContractError>;

    /// mesh shader で描く記録を足す（REND-64）。
    ///
    /// ```
    /// use fandhe_silicon_core::graphics::{GraphicsOps, RenderEncoder};
    /// use fandhe_silicon_core::memory::BufferHandle;
    /// fn f(g: &dyn GraphicsOps, e: &mut RenderEncoder, b: &BufferHandle) {
    ///     let _ = g.draw_mesh_tasks(e, [1, 1, 1]);
    ///     let _ = g.draw_mesh_tasks_indirect(e, b, 0);
    /// }
    /// ```
    fn draw_mesh_tasks(
        &self,
        encoder: &mut RenderEncoder,
        group_count: [u32; 3],
    ) -> Result<(), ContractError>;

    /// バッファから読んだグループ数で mesh shader の描画を記録する（REND-67）。
    fn draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
    ) -> Result<(), ContractError>;

    /// バッファから読んだグループ数で mesh shader の描画を指定の回数だけ記録する（REND-71）。
    fn multi_draw_mesh_tasks_indirect(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
        count: u32,
    ) -> Result<(), ContractError>;

    /// 回数をバッファから読んで mesh shader の描画を記録する（REND-75）。
    fn multi_draw_mesh_tasks_indirect_count(
        &self,
        encoder: &mut RenderEncoder,
        indirect: &BufferHandle,
        indirect_offset: u64,
        count_buffer: &BufferHandle,
        count_offset: u64,
        max_count: u32,
    ) -> Result<(), ContractError>;

    /// 描画パスにデバッグ用のマーカーを 1 つ記録する。名前は NUL を含められない。
    fn insert_debug_marker(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError>;

    /// 描画パスにデバッグ用のグループを開く。開いた数は記録先ごとに数え、名前は NUL を含められない。
    fn push_debug_group(
        &self,
        encoder: &mut RenderEncoder,
        label: &str,
    ) -> Result<(), ContractError>;

    /// その記録先で開いているデバッグ用のグループを 1 つ閉じる。開いたグループが無ければ拒む。
    fn pop_debug_group(&self, encoder: &mut RenderEncoder) -> Result<(), ContractError>;

    /// 描画パスの記録先へ、問合せの組の添字にタイムスタンプを書く記録を足す。既定の本体は無い。
    fn write_timestamp(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError>;

    /// 描画パスの記録先で、問合せの組の添字へパイプライン統計の計測を始める。既定の本体は無い。
    fn begin_pipeline_statistics_query(
        &self,
        encoder: &mut RenderEncoder,
        query_set: &QuerySetHandle,
        index: u32,
    ) -> Result<(), ContractError>;

    /// 記録先を値で受けて投入する。受けた記録先は再び使えない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::graphics::{GraphicsOps, RenderEncoder};
    /// fn f(g: &dyn GraphicsOps, e: RenderEncoder) {
    ///     let _ = g.submit_render(e, &[]);
    ///     let _ = g.submit_render(e, &[]);
    /// }
    /// ```
    fn submit_render(
        &self,
        encoder: RenderEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError>;

    /// 描画先をバッファへ写す記録を足す。
    fn copy_target_to_buffer(
        &self,
        encoder: &mut CommandEncoder,
        target: &RenderTargetHandle,
        dst: &BufferHandle,
        dst_offset: u64,
    ) -> Result<(), ContractError>;
}

mod target_check;
pub use target_check::{
    depth_format_bytes, offscreen_target_bytes, pixel_format_bytes, validate_copy_target_to_buffer,
    validate_offscreen_target_size,
};

mod surface;
pub use surface::{CurrentSurfaceTexture, SurfaceStatus, validate_surface_size};

mod surface_texture;
pub use surface_texture::{SurfaceTexture, check_surface_texture_device};

mod present_mode;
pub use present_mode::{PresentMode, present_mode_list, resolve_present_mode};

mod composite_alpha;
pub use composite_alpha::{
    CompositeAlphaMode, composite_alpha_mode_list, resolve_composite_alpha_mode,
};

mod color_space;
pub use color_space::{
    SurfaceColorSpace, SurfaceColorSpaces, auto_color_space, resolve_color_space,
};

mod display_info;
pub use display_info::{
    DisplayChromaticity, DisplayCoarseRange, DisplayGamut, DisplayHdrInfo, DisplayHeadroom,
    DisplayLuminance, PresentationTimestamp,
};

mod surface_config;
pub use surface_config::{
    SurfaceCapabilities, SurfaceConfiguration, SurfaceFormatCapabilities, clamp_frame_latency,
    default_surface_configuration, frame_latency_image_count, validate_surface_format,
    validate_surface_usage, validate_surface_view_formats,
};

mod pass_state;
pub use pass_state::{IndexFormat, ScissorRect, Viewport, index_format_bytes};

mod debug_marker;
pub use debug_marker::check_debug_label;

mod render_query;
pub use render_query::{check_query_index, check_query_use, occlusion_offset};

mod draw_range;
pub use draw_range::{
    DrawRange, IndexedDrawRange, base_vertex_requirements, needs_base_vertex, validate_draw_range,
    validate_indexed_draw_range,
};
mod primitive_state;
pub use primitive_state::{
    Face, FrontFace, PolygonMode, PrimitiveState, PrimitiveTopology, check_primitive_state,
    check_strip_index_format, primitive_requirements,
};
mod depth_stencil_state;
pub use depth_stencil_state::{
    DepthBiasState, DepthStencilState, StencilFaceState, StencilOperation, StencilState,
    check_depth_stencil_state, depth_stencil_requirements,
};
mod multiview;
pub use multiview::{
    ViewMask, check_view_mask, check_view_mask_limit, check_view_mask_match, view_mask_requirements,
};
mod transient_attachment;
pub use transient_attachment::check_transient_attachments;
mod multisample;
pub use multisample::{MultisampleState, check_multisample_count_match, check_multisample_state};
mod vertex_format;
pub use vertex_format::{VertexFormat, VertexShaderInput, VertexShaderScalar};
mod vertex_layout;
pub use vertex_layout::{
    VERTEX_STRIDE_ALIGNMENT, VertexAttribute, VertexBufferLayout, VertexInputLimits, VertexStep,
    VertexStepMode, validate_vertex_buffers,
};
mod blend;
pub use blend::{
    BlendComponent, BlendFactor, BlendOperation, BlendState, ColorTargetState, ColorWrites,
    check_color_targets,
};
mod render_pass_desc;
pub use render_pass_desc::{
    AttachmentSource, Color, ColorAttachment, DepthAttachment, LoadOp, Operations,
    RenderPassDescriptor, RenderPassTimestampWrites, StencilAttachment, StoreOp,
};
mod render_pass_check;
pub use render_pass_check::{
    AttachmentFacts, AttachmentResource, AttachmentRole, CheckedRenderPass, DepthStencilPlacement,
    RenderPassLimits, check_render_pass_descriptor,
};
mod attachment_contents;
pub use attachment_contents::{
    AttachmentAspect, AttachmentContentUse, AttachmentContents, AttachmentShape,
    AttachmentSubresource, ContentFill, PlannedContents,
};
mod render_pipeline_desc;
pub use render_pipeline_desc::{
    FragmentState, MeshPipelineDescriptor, MeshState, RenderPipelineDescriptor, ShaderModuleSource,
    TaskState, VertexState,
};
mod render_pipeline_check;
pub use render_pipeline_check::{
    ShaderEntry, ShaderEntryStage, check_color_formats_match, check_color_target_formats,
    check_pipeline_outputs, select_shader_entry,
};

/// `PixelFormat`・`DepthFormat` の値の数と、`TextureFormat` への変換で名前が保たれることを core の中で固定する試験。
/// 番号を返す `match` は `_` の腕を持たないので、値を足すとコンパイルが落ちて番号を足させる。
/// 一覧への足し忘れは、各番号がちょうど 1 回ずつ現れるかを数える試験が落とす。
#[cfg(test)]
mod tests {
    use super::*;

    const PIXEL_VARIANTS: usize = 3;
    const DEPTH_VARIANTS: usize = 1;

    fn pixel_ordinal(p: PixelFormat) -> usize {
        match p {
            PixelFormat::Rgba8Unorm => 0,
            PixelFormat::Bgra8Unorm => 1,
            PixelFormat::Rgba32Float => 2,
        }
    }

    fn depth_ordinal(d: DepthFormat) -> usize {
        match d {
            DepthFormat::Depth32Float => 0,
        }
    }

    const PIXELS: [PixelFormat; 3] = [
        PixelFormat::Rgba8Unorm,
        PixelFormat::Bgra8Unorm,
        PixelFormat::Rgba32Float,
    ];
    const DEPTHS: [DepthFormat; 1] = [DepthFormat::Depth32Float];

    #[test]
    fn pixel_format_has_three_values() {
        assert_eq!(PIXELS.len(), PIXEL_VARIANTS);
        let mut seen = [0usize; PIXEL_VARIANTS];
        for p in PIXELS {
            seen[pixel_ordinal(p)] += 1;
        }
        assert_eq!(seen, [1; PIXEL_VARIANTS]);
    }

    #[test]
    fn depth_format_has_one_value() {
        assert_eq!(DEPTHS.len(), DEPTH_VARIANTS);
        let mut seen = [0usize; DEPTH_VARIANTS];
        for d in DEPTHS {
            seen[depth_ordinal(d)] += 1;
        }
        assert_eq!(seen, [1; DEPTH_VARIANTS]);
    }

    #[test]
    fn conversions_keep_names() {
        for p in PIXELS {
            let t = TextureFormat::from(p);
            assert_eq!(format!("{p:?}"), format!("{t:?}"));
        }
        for d in DEPTHS {
            let t = TextureFormat::from(d);
            assert_eq!(format!("{d:?}"), format!("{t:?}"));
        }
    }
}
