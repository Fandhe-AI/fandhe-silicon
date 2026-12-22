//! 描画パスの記述子の値を照らす型と関数の置き場（TASK-2251）。
//!
//! `graphics` モジュールから再公開される。背後実装が handle から引いた値を受ける純粋な処理で、
//! 背後実装の API は呼ばず、状態を持たない。

use crate::error::ContractError;
use crate::graphics::{
    AttachmentAspect, AttachmentContentUse, AttachmentSource, AttachmentSubresource, LoadOp,
    Operations, RenderPassDescriptor, StoreOp, ViewMask, check_view_mask,
};
use crate::query_set::QueryType;
use crate::texture::{TextureAspect, TextureDimension};
use crate::texture_format::TextureFormat;

/// 添付が同じ画像かを比べる鍵。値の割り当ては呼ぶ側が決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AttachmentResource {
    /// 描画先の色の画像。
    RenderTargetColor(u64),
    /// 描画先の深度の画像。
    RenderTargetDepth(u64),
    /// テクスチャ。
    Texture(u64),
}

/// 添付をどの欄として引くか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AttachmentRole {
    /// 色の添付。
    Color,
    /// 深度の添付。
    Depth,
    /// ステンシルの添付。
    Stencil,
    /// 色の添付の解決先。
    Resolve,
}

/// 添付 1 つについて、呼ぶ側が handle から引いた値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct AttachmentFacts {
    /// 画像の鍵。
    pub resource: AttachmentResource,
    /// 形式。
    pub format: TextureFormat,
    /// 次元。
    pub dimension: TextureDimension,
    /// 描画先の用途を申告しているか。
    pub render_attachment: bool,
    /// 選んだ mip の幅。
    pub width: u32,
    /// 選んだ mip の高さ。
    pub height: u32,
    /// 3 次元のときは選んだ mip の奥行き、ほかは 1。
    pub depth: u32,
    /// 選んだ最初の mip。
    pub base_mip_level: u32,
    /// 選んだ mip の数。
    pub mip_level_count: u32,
    /// 選んだ最初の層。
    pub base_array_layer: u32,
    /// 選んだ層の数。
    pub array_layer_count: u32,
    /// サンプル数。
    pub sample_count: u32,
    /// 形式を解決できるか。
    pub resolvable: bool,
}

impl AttachmentFacts {
    /// 欄の宣言の順に全部の値を受けて作る。
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn new(
        resource: AttachmentResource,
        format: TextureFormat,
        dimension: TextureDimension,
        render_attachment: bool,
        width: u32,
        height: u32,
        depth: u32,
        base_mip_level: u32,
        mip_level_count: u32,
        base_array_layer: u32,
        array_layer_count: u32,
        sample_count: u32,
        resolvable: bool,
    ) -> Self {
        Self {
            resource,
            format,
            dimension,
            render_attachment,
            width,
            height,
            depth,
            base_mip_level,
            mip_level_count,
            base_array_layer,
            array_layer_count,
            sample_count,
            resolvable,
        }
    }
}

/// 照らしに使う上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct RenderPassLimits {
    /// 色の添付の並びの長さの上限。
    pub max_color_attachments: u32,
    /// 色の添付の 1 サンプルあたりのバイト数の合計の上限。
    pub max_color_attachment_bytes_per_sample: u32,
}

impl RenderPassLimits {
    /// 2 つの上限を受けて作る。
    #[must_use]
    pub fn new(max_color_attachments: u32, max_color_attachment_bytes_per_sample: u32) -> Self {
        Self {
            max_color_attachments,
            max_color_attachment_bytes_per_sample,
        }
    }
}

/// `depth_attachment` と `stencil_attachment` の関係。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DepthStencilPlacement {
    /// 2 つがそろって置かれてはいない。
    NotPaired,
    /// `resource`・`base_mip_level`・層の範囲が一致し、`depth_ops` と `stencil_ops` の `Some`/`None` も一致する。
    Shared,
    /// `resource`・`base_mip_level`・層の範囲は一致し、操作の欄の片方だけが `Some`。
    SharedMixed,
    /// `resource`・`base_mip_level`・層の範囲のどれかが一致しない。
    Separate,
}

/// 照らしを通ったパスの値。[`check_render_pass_descriptor`] だけが作る。
#[derive(Debug, Clone)]
pub struct CheckedRenderPass {
    width: u32,
    height: u32,
    sample_count: u32,
    stores_and_resolves: bool,
    depth_stencil_placement: DepthStencilPlacement,
    content_uses: Vec<AttachmentContentUse>,
}

impl CheckedRenderPass {
    /// パスの幅。
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// パスの高さ。
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// パスのサンプル数。
    #[must_use]
    pub fn sample_count(&self) -> u32 {
        self.sample_count
    }

    /// 解決先があり、終わりの操作が `Store` の色の添付があるとき `true`。
    #[must_use]
    pub fn stores_and_resolves(&self) -> bool {
        self.stores_and_resolves
    }

    /// `depth_attachment` と `stencil_attachment` の関係。
    #[must_use]
    pub fn depth_stencil_placement(&self) -> DepthStencilPlacement {
        self.depth_stencil_placement
    }

    /// 添付の面への操作の並び。[`AttachmentContents::plan`](super::AttachmentContents::plan) に渡す。
    ///
    /// - 順: 解決先を除く添付の開始、解決先の `WriteAll`、解決先を除く添付の `Discard`。それぞれ色（枠の順）・深度・ステンシルの順で、解決先は枠の順。
    /// - 開始: `Load` と操作の欄が `None` は `Read`、`Clear` と `DontCare` は `WriteAll`。
    /// - `DontCare` の前提: パスを実行する側は、開始で面の全体に値を書く。書かずに始める側は、この並びを台帳に渡してはならない
    ///   （描かれなかった画素が、中身のある面として数えられる）。
    /// - 層: `view_mask` が無いときは 1 枚。あるときは `WriteAll` が立っている view の層、`Read` と `Discard` が 0 から最上位の view まで。
    #[must_use]
    pub fn content_uses(&self) -> &[AttachmentContentUse] {
        &self.content_uses
    }
}

/// 置かれた添付 1 つ。`slot` は色の枠の番号で、深度とステンシルは 0。
struct Placed {
    role: AttachmentRole,
    slot: usize,
    depth_slice: Option<u32>,
    facts: AttachmentFacts,
}

impl Placed {
    /// 重なりを比べる層の始まりと数。3 次元の色は `depth_slice` の 1 枚。
    fn layers(&self) -> (u32, u32) {
        match (self.facts.dimension, self.depth_slice) {
            (TextureDimension::D3, Some(slice)) => (slice, 1),
            _ => (self.facts.base_array_layer, self.facts.array_layer_count),
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        if self.facts.resource != other.facts.resource
            || self.facts.base_mip_level != other.facts.base_mip_level
        {
            return false;
        }
        let (a, b) = (self.layers(), other.layers());
        let (first, second) = if a.0 <= b.0 { (a, b) } else { (b, a) };
        second.0 - first.0 < first.1
    }
}

fn reject(message: String) -> Result<(), ContractError> {
    Err(ContractError::InvalidArgument(message))
}

/// 記述子の値の規則を照らし、最初に当たった 1 件を `InvalidArgument` で返す。
///
/// - 前提: ロスト・別の device・表に無い handle を照らし、`view_mask` があれば次をこの順に通してから呼ぶ。
///   [`check_view_mask`]・[`view_mask_requirements`](super::view_mask_requirements)（`check_requirements`）・[`check_view_mask_limit`](super::check_view_mask_limit)
/// - `facts`: 置かれた添付ごとに 1 回ずつ、色（枠の順）・深度・ステンシル・解決先（枠の順）で呼ぶ。色の並びが長すぎるときは呼ばない。
/// - エラー: `facts` の `Err` はそのまま返し、以後は呼ばない。
/// - 戻り値: 能力が要る組は拒まず、[`CheckedRenderPass::stores_and_resolves`] と [`CheckedRenderPass::depth_stencil_placement`] で知らせる。
///
/// ```
/// use fandhe_silicon_core::graphics::{
///     AttachmentFacts, AttachmentResource, AttachmentSource, ColorAttachment,
///     RenderPassDescriptor, RenderPassLimits, check_render_pass_descriptor,
/// };
/// use fandhe_silicon_core::render_target::RenderTargetHandle;
/// use fandhe_silicon_core::texture::TextureDimension;
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let target = RenderTargetHandle::__backend_new(1, 1, 1);
/// let colors = [Some(ColorAttachment::new(AttachmentSource::RenderTarget(&target)))];
/// let desc = RenderPassDescriptor::new(&colors);
/// let pass = check_render_pass_descriptor(&desc, &RenderPassLimits::new(8, 32), |_, _| {
///     Ok(AttachmentFacts::new(
///         AttachmentResource::RenderTargetColor(1),
///         TextureFormat::Rgba8Unorm,
///         TextureDimension::D2,
///         true,
///         64,
///         32,
///         1,
///         0,
///         1,
///         0,
///         1,
///         1,
///         true,
///     ))
/// })?;
/// assert_eq!((pass.width(), pass.height(), pass.sample_count()), (64, 32, 1));
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
///
/// 添付の無い記述子は拒む。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{
///     RenderPassDescriptor, RenderPassLimits, check_render_pass_descriptor,
/// };
/// let desc = RenderPassDescriptor::new(&[]);
/// let result = check_render_pass_descriptor(&desc, &RenderPassLimits::new(8, 32), |_, _| {
///     Err(ContractError::DeviceMismatch)
/// });
/// assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
/// ```
pub fn check_render_pass_descriptor<'a>(
    desc: &RenderPassDescriptor<'a>,
    limits: &RenderPassLimits,
    mut facts: impl FnMut(
        AttachmentRole,
        &AttachmentSource<'a>,
    ) -> Result<AttachmentFacts, ContractError>,
) -> Result<CheckedRenderPass, ContractError> {
    let colors = desc.color_attachments;
    let fits = u32::try_from(colors.len()).is_ok_and(|n| n <= limits.max_color_attachments);
    if !fits {
        reject(format!(
            "too many color attachments: {} > {}",
            colors.len(),
            limits.max_color_attachments
        ))?;
    }

    let mut placed = Vec::new();
    let mut add = |role, slot, depth_slice, source: &AttachmentSource<'a>| {
        facts(role, source).map(|facts| {
            placed.push(Placed {
                role,
                slot,
                depth_slice,
                facts,
            });
        })
    };
    for (slot, color) in colors.iter().enumerate() {
        if let Some(color) = color {
            add(
                AttachmentRole::Color,
                slot,
                color.depth_slice,
                &color.source,
            )?;
        }
    }
    if let Some(depth) = &desc.depth_attachment {
        add(AttachmentRole::Depth, 0, None, &depth.source)?;
    }
    if let Some(stencil) = &desc.stencil_attachment {
        add(AttachmentRole::Stencil, 0, None, &stencil.source)?;
    }
    for (slot, color) in colors.iter().enumerate() {
        if let Some(target) = color.as_ref().and_then(|c| c.resolve_target.as_ref()) {
            add(AttachmentRole::Resolve, slot, None, target)?;
        }
    }

    check_views(&placed, desc.view_mask)?;
    let (width, height, sample_count) = check_sizes(&placed)?;
    check_overlaps(&placed)?;
    check_color_bytes(&placed, limits)?;
    check_resolve_targets(&placed)?;
    check_depth_clear(desc)?;
    check_query_sets(desc)?;

    let stores_and_resolves = colors
        .iter()
        .flatten()
        .any(|c| c.resolve_target.is_some() && c.ops.store == StoreOp::Store);
    Ok(CheckedRenderPass {
        width,
        height,
        sample_count,
        stores_and_resolves,
        depth_stencil_placement: placement(desc, &placed),
        content_uses: content_uses(desc, &placed)?,
    })
}

/// 添付 1 つずつの形式・用途・mip・層・奥行きを照らす。
fn check_views(placed: &[Placed], view_mask: Option<ViewMask>) -> Result<(), ContractError> {
    for p in placed {
        let format = p.facts.format;
        let has_aspect = match p.role {
            AttachmentRole::Color | AttachmentRole::Resolve => format.has_color_aspect(),
            AttachmentRole::Depth => format.has_depth_aspect(),
            AttachmentRole::Stencil => format.has_stencil_aspect(),
        };
        if !has_aspect {
            reject(format!(
                "attachment format does not have the required aspect: {format:?}"
            ))?;
        }
    }
    if placed.iter().any(|p| !p.facts.render_attachment) {
        reject("attachment does not declare the render attachment usage".to_owned())?;
    }
    for p in placed {
        if p.facts.mip_level_count != 1 {
            reject(format!(
                "attachment view must have exactly one mip level: {}",
                p.facts.mip_level_count
            ))?;
        }
    }
    if let Some(mask) = view_mask {
        check_view_mask(mask)?;
    }
    // 上の照らしを通ったマスクは 0 でないので、`highest_view` は `Some`。
    let highest = view_mask.and_then(ViewMask::highest_view);
    for p in placed {
        let f = &p.facts;
        let matches = match highest {
            None => f.array_layer_count == 1,
            Some(highest) => {
                f.dimension == TextureDimension::D2
                    && f.array_layer_count > highest
                    && f.base_array_layer
                        .checked_add(f.array_layer_count)
                        .is_some()
            }
        };
        if !matches {
            reject(format!(
                "attachment layer count does not match the render pass: {}",
                f.array_layer_count
            ))?;
        }
    }
    for p in placed {
        let is_3d = p.facts.dimension == TextureDimension::D3;
        let matches = match (p.role, p.depth_slice) {
            (AttachmentRole::Color, Some(slice)) => is_3d && slice < p.facts.depth,
            _ => !is_3d,
        };
        if !matches {
            reject(format!(
                "depth_slice does not match the attachment: {:?}",
                p.depth_slice
            ))?;
        }
    }
    Ok(())
}

/// 解決先を除く添付の大きさとサンプル数がそろうかを照らし、その値を返す。添付が無いときも拒む。
fn check_sizes(placed: &[Placed]) -> Result<(u32, u32, u32), ContractError> {
    let mut targets = placed.iter().filter(|p| p.role != AttachmentRole::Resolve);
    let Some(first) = targets.next() else {
        return Err(ContractError::InvalidArgument(
            "render pass has no attachment".to_owned(),
        ));
    };
    let size = |p: &Placed| (p.facts.width, p.facts.height, p.facts.sample_count);
    let (width, height, samples) = size(first);
    let zero = width == 0 || height == 0 || samples == 0;
    if zero || targets.any(|p| size(p) != (width, height, samples)) {
        reject("attachments must have the same size and sample count".to_owned())?;
    }
    Ok((width, height, samples))
}

/// 同じ画像の同じ場所を 2 つの添付が指していないかを照らす。深度とステンシルの組は除く。
fn check_overlaps(placed: &[Placed]) -> Result<(), ContractError> {
    use AttachmentRole::{Depth, Stencil};
    for (i, a) in placed.iter().enumerate() {
        for b in placed.iter().skip(i + 1) {
            let depth_stencil = matches!((a.role, b.role), (Depth, Stencil));
            if !depth_stencil && a.overlaps(b) {
                reject("attachments overlap".to_owned())?;
            }
        }
    }
    Ok(())
}

fn check_color_bytes(placed: &[Placed], limits: &RenderPassLimits) -> Result<(), ContractError> {
    let limit = limits.max_color_attachment_bytes_per_sample;
    let total = placed
        .iter()
        .filter(|p| p.role == AttachmentRole::Color)
        .try_fold(0u32, |sum, p| {
            sum.checked_add(p.facts.format.block_copy_size(TextureAspect::All)?)
        });
    if total.is_none_or(|total| total > limit) {
        reject(format!(
            "color attachment bytes per sample exceed the limit: {limit}"
        ))?;
    }
    Ok(())
}

fn check_resolve_targets(placed: &[Placed]) -> Result<(), ContractError> {
    for target in placed.iter().filter(|p| p.role == AttachmentRole::Resolve) {
        let t = &target.facts;
        let matches = placed
            .iter()
            .find(|p| p.role == AttachmentRole::Color && p.slot == target.slot)
            .is_some_and(|color| {
                let c = &color.facts;
                c.sample_count != 1
                    && t.sample_count == 1
                    && t.format == c.format
                    && (t.width, t.height) == (c.width, c.height)
                    && t.resource != c.resource
                    && c.resolvable
            });
        if !matches {
            reject(format!(
                "resolve target does not match the color attachment: color slot {}",
                target.slot
            ))?;
        }
    }
    Ok(())
}

fn check_depth_clear(desc: &RenderPassDescriptor<'_>) -> Result<(), ContractError> {
    let ops = desc.depth_attachment.and_then(|d| d.depth_ops);
    if let Some(LoadOp::Clear(value)) = ops.map(|o| o.load)
        && !(0.0..=1.0).contains(&value)
    {
        reject(format!("depth clear value must be within 0..=1: {value}"))?;
    }
    Ok(())
}

fn check_query_sets(desc: &RenderPassDescriptor<'_>) -> Result<(), ContractError> {
    if let Some(set) = desc.occlusion_query_set
        && set.ty() != QueryType::Occlusion
    {
        reject("occlusion query set must have the occlusion type".to_owned())?;
    }
    if let Some(writes) = desc.timestamp_writes {
        let (begin, end) = (writes.beginning_index, writes.end_index);
        let count = writes.query_set.count();
        let valid = writes.query_set.ty() == QueryType::Timestamp
            && (begin.is_some() || end.is_some())
            && begin != end
            && [begin, end].into_iter().flatten().all(|i| i < count);
        if !valid {
            reject(format!(
                "timestamp writes are not valid: indices {begin:?} and {end:?}, count {count}"
            ))?;
        }
    }
    Ok(())
}

fn placement(desc: &RenderPassDescriptor<'_>, placed: &[Placed]) -> DepthStencilPlacement {
    let find = |role| placed.iter().find(|p| p.role == role).map(|p| &p.facts);
    let (Some(depth), Some(stencil), Some(d), Some(s)) = (
        desc.depth_attachment,
        desc.stencil_attachment,
        find(AttachmentRole::Depth),
        find(AttachmentRole::Stencil),
    ) else {
        return DepthStencilPlacement::NotPaired;
    };
    let image = |f: &AttachmentFacts| {
        (
            f.resource,
            f.base_mip_level,
            f.base_array_layer,
            f.array_layer_count,
        )
    };
    if image(d) != image(s) {
        DepthStencilPlacement::Separate
    } else if depth.depth_ops.is_some() == stencil.stencil_ops.is_some() {
        DepthStencilPlacement::Shared
    } else {
        DepthStencilPlacement::SharedMixed
    }
}

/// 開始で面の全体を書くかと、終わりで捨てるかの組。`None` は読み、捨てない。
fn writes_all_and_discards<V>(ops: Option<&Operations<V>>) -> (bool, bool) {
    ops.map_or((false, false), |ops| {
        let writes_all = match ops.load {
            LoadOp::Clear(_) | LoadOp::DontCare => true,
            LoadOp::Load => false,
        };
        (writes_all, ops.store == StoreOp::Discard)
    })
}

/// 添付 1 つの操作が指す層。`set_views_only` はマスクの立っている view の層に絞る。
fn use_layers(
    p: &Placed,
    view_mask: Option<ViewMask>,
    set_views_only: bool,
) -> Result<Vec<u32>, ContractError> {
    let Some(mask) = view_mask else {
        return Ok(vec![p.layers().0]);
    };
    mask.highest_view()
        .into_iter()
        .flat_map(|highest| 0..=highest)
        .filter(|&view| !set_views_only || mask.bits() & (1 << view) != 0)
        .map(|view| {
            p.facts.base_array_layer.checked_add(view).ok_or_else(|| {
                ContractError::InvalidArgument(format!(
                    "attachment layer count does not match the render pass: {}",
                    p.facts.array_layer_count
                ))
            })
        })
        .collect()
}

/// 添付 1 つの操作 `make` を、指す層の数だけ `uses` に足す。面の種類は欄の役割で決まる。
fn push_uses(
    uses: &mut Vec<AttachmentContentUse>,
    p: &Placed,
    view_mask: Option<ViewMask>,
    set_views_only: bool,
    make: fn(AttachmentSubresource) -> AttachmentContentUse,
) -> Result<(), ContractError> {
    let aspect = match p.role {
        AttachmentRole::Color | AttachmentRole::Resolve => AttachmentAspect::Color,
        AttachmentRole::Depth => AttachmentAspect::Depth,
        AttachmentRole::Stencil => AttachmentAspect::Stencil,
    };
    for layer in use_layers(p, view_mask, set_views_only)? {
        uses.push(make(AttachmentSubresource::new(
            p.facts.resource,
            aspect,
            p.facts.base_mip_level,
            layer,
        )));
    }
    Ok(())
}

/// 照らしを通ったパスの、面への操作の並びを作る。
fn content_uses(
    desc: &RenderPassDescriptor<'_>,
    placed: &[Placed],
) -> Result<Vec<AttachmentContentUse>, ContractError> {
    let ops_of = |p: &Placed| match p.role {
        AttachmentRole::Color => writes_all_and_discards(
            desc.color_attachments
                .get(p.slot)
                .and_then(Option::as_ref)
                .map(|c| &c.ops),
        ),
        AttachmentRole::Depth => writes_all_and_discards(
            desc.depth_attachment
                .as_ref()
                .and_then(|d| d.depth_ops.as_ref()),
        ),
        AttachmentRole::Stencil => writes_all_and_discards(
            desc.stencil_attachment
                .as_ref()
                .and_then(|s| s.stencil_ops.as_ref()),
        ),
        AttachmentRole::Resolve => (true, false),
    };
    let mut uses = Vec::new();
    let mask = desc.view_mask;
    let targets = || placed.iter().filter(|p| p.role != AttachmentRole::Resolve);
    for p in targets() {
        if ops_of(p).0 {
            push_uses(&mut uses, p, mask, true, AttachmentContentUse::WriteAll)?;
        } else {
            push_uses(&mut uses, p, mask, false, AttachmentContentUse::Read)?;
        }
    }
    for p in placed.iter().filter(|p| p.role == AttachmentRole::Resolve) {
        push_uses(&mut uses, p, mask, true, AttachmentContentUse::WriteAll)?;
    }
    for p in targets() {
        if ops_of(p).1 {
            push_uses(&mut uses, p, mask, false, AttachmentContentUse::Discard)?;
        }
    }
    Ok(uses)
}
