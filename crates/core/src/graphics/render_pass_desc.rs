//! 描画パスを始めるときに渡す記述子の値の型の置き場（TASK-2251）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。値は検査せずに保持する。

use crate::graphics::ViewMask;
use crate::query_set::QuerySetHandle;
use crate::render_target::RenderTargetHandle;
use crate::texture::TextureView;

/// パスの開始で添付に対して行う操作。既定は `V` の既定値の `Clear`。
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum LoadOp<V> {
    /// 指定の値で塗る。
    Clear(V),
    /// 前の中身を読み込む。
    Load,
    /// 前の中身を引き継がない。パスを実行する側は、開始で面の全体に値を書く。その値は決めないので、
    /// 中身に頼ってよいのは、全部の画素を書いた後だけ。
    DontCare,
}

impl<V: Default> Default for LoadOp<V> {
    fn default() -> Self {
        Self::Clear(V::default())
    }
}

/// パスの終わりで添付に対して行う操作。既定は `Store`。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[non_exhaustive]
pub enum StoreOp {
    /// 中身を残す。
    #[default]
    Store,
    /// 中身を捨てる。
    Discard,
}

/// 開始と終わりの操作の組。既定は両方の既定。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Operations<V> {
    /// 開始の操作。
    pub load: LoadOp<V>,
    /// 終わりの操作。
    pub store: StoreOp,
}

/// 色の値。既定は全部の成分が 0。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    /// 赤。
    pub r: f64,
    /// 緑。
    pub g: f64,
    /// 青。
    pub b: f64,
    /// アルファ。
    pub a: f64,
}

/// 添付にする対象。借りるだけで持たない。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum AttachmentSource<'a> {
    /// 描画先。
    RenderTarget(&'a RenderTargetHandle),
    /// テクスチャの view。
    TextureView(&'a TextureView<'a>),
}

/// 色の添付 1 つ。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct ColorAttachment<'a> {
    /// 添付にする対象。
    pub source: AttachmentSource<'a>,
    /// 対象の奥行きの中の位置。
    pub depth_slice: Option<u32>,
    /// 解決先。
    pub resolve_target: Option<AttachmentSource<'a>>,
    /// 開始と終わりの操作。
    pub ops: Operations<Color>,
}

impl<'a> ColorAttachment<'a> {
    /// `depth_slice` と `resolve_target` は `None`、`ops` は既定で作る。
    #[must_use]
    pub fn new(source: AttachmentSource<'a>) -> Self {
        Self {
            source,
            depth_slice: None,
            resolve_target: None,
            ops: Operations::default(),
        }
    }
}

/// 深度の添付。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct DepthAttachment<'a> {
    /// 添付にする対象。
    pub source: AttachmentSource<'a>,
    /// 深度の開始と終わりの操作。
    pub depth_ops: Option<Operations<f32>>,
}

impl<'a> DepthAttachment<'a> {
    /// `depth_ops` は `Some` の既定で作る。
    #[must_use]
    pub fn new(source: AttachmentSource<'a>) -> Self {
        Self {
            source,
            depth_ops: Some(Operations::default()),
        }
    }
}

/// ステンシルの添付。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct StencilAttachment<'a> {
    /// 添付にする対象。
    pub source: AttachmentSource<'a>,
    /// ステンシルの開始と終わりの操作。
    pub stencil_ops: Option<Operations<u32>>,
}

impl<'a> StencilAttachment<'a> {
    /// `stencil_ops` は `Some` の既定で作る。
    #[must_use]
    pub fn new(source: AttachmentSource<'a>) -> Self {
        Self {
            source,
            stencil_ops: Some(Operations::default()),
        }
    }
}

/// パスの開始と終わりにタイムスタンプを書く先の指定。
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct RenderPassTimestampWrites<'a> {
    /// 書き先の問合せの組。
    pub query_set: &'a QuerySetHandle,
    /// 開始で書く位置の添字。
    pub beginning_index: Option<u32>,
    /// 終わりで書く位置の添字。
    pub end_index: Option<u32>,
}

impl<'a> RenderPassTimestampWrites<'a> {
    /// 添字は両方 `None` で作る。
    #[must_use]
    pub fn new(query_set: &'a QuerySetHandle) -> Self {
        Self {
            query_set,
            beginning_index: None,
            end_index: None,
        }
    }
}

/// 描画パスを始めるときに渡す記述子。
///
/// 外の crate は [`RenderPassDescriptor::new`] で作り、欄へ代入する。
///
/// ```
/// use fandhe_silicon_core::graphics::RenderPassDescriptor;
/// let desc = RenderPassDescriptor::new(&[]);
/// assert!(desc.depth_attachment.is_none());
/// ```
///
/// 構造体式は外の crate では書けない。
///
/// ```compile_fail,E0639
/// use fandhe_silicon_core::graphics::RenderPassDescriptor;
/// let _ = RenderPassDescriptor {
///     color_attachments: &[],
///     depth_attachment: None,
///     stencil_attachment: None,
///     occlusion_query_set: None,
///     timestamp_writes: None,
///     view_mask: None,
/// };
/// ```
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct RenderPassDescriptor<'a> {
    /// 色の添付の並び。`None` は空きの枠。
    pub color_attachments: &'a [Option<ColorAttachment<'a>>],
    /// 深度の添付。
    pub depth_attachment: Option<DepthAttachment<'a>>,
    /// ステンシルの添付。
    pub stencil_attachment: Option<StencilAttachment<'a>>,
    /// 遮蔽の問合せの結果を書く組。
    pub occlusion_query_set: Option<&'a QuerySetHandle>,
    /// タイムスタンプを書く先の指定。
    pub timestamp_writes: Option<RenderPassTimestampWrites<'a>>,
    /// 描く view のマスク。
    pub view_mask: Option<ViewMask>,
}

impl<'a> RenderPassDescriptor<'a> {
    /// 色の添付の並びを受け、残りの欄は `None` で作る。
    #[must_use]
    pub fn new(color_attachments: &'a [Option<ColorAttachment<'a>>]) -> Self {
        Self {
            color_attachments,
            depth_attachment: None,
            stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            view_mask: None,
        }
    }
}
