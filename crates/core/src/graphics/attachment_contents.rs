//! 添付の面ごとに中身があるかを覚える台帳の置き場（TASK-2251）。
//!
//! `graphics` モジュールから再公開される。GPU にも device にも触れず、
//! 投入の前に 0 で埋める面を答えるだけで、埋める処理は呼ぶ側が行う。

use std::cmp::Ordering;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use crate::error::ContractError;
use crate::graphics::AttachmentResource;
use crate::texture::{TextureDimension, TextureExtent};
use crate::texture_format::TextureFormat;

/// 面の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum AttachmentAspect {
    /// 色。
    Color,
    /// 深度。
    Depth,
    /// ステンシル。
    Stencil,
}

/// 面 1 つを指す鍵。順は `resource`・`aspect`・`mip_level`・`layer` で比べる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AttachmentSubresource {
    /// 画像の鍵。
    pub resource: AttachmentResource,
    /// 面の種類。
    pub aspect: AttachmentAspect,
    /// mip の番号。
    pub mip_level: u32,
    /// 層の番号。3 次元では奥行きの中の位置。
    pub layer: u32,
}

impl AttachmentSubresource {
    /// 欄の宣言の順に全部の値を受けて作る。
    #[must_use]
    pub fn new(
        resource: AttachmentResource,
        aspect: AttachmentAspect,
        mip_level: u32,
        layer: u32,
    ) -> Self {
        Self {
            resource,
            aspect,
            mip_level,
            layer,
        }
    }

    fn order_key(&self) -> ((u8, u64), AttachmentAspect, u32, u32) {
        let resource = match self.resource {
            AttachmentResource::RenderTargetColor(id) => (0, id),
            AttachmentResource::RenderTargetDepth(id) => (1, id),
            AttachmentResource::Texture(id) => (2, id),
        };
        (resource, self.aspect, self.mip_level, self.layer)
    }
}

impl Ord for AttachmentSubresource {
    fn cmp(&self, other: &Self) -> Ordering {
        self.order_key().cmp(&other.order_key())
    }
}

impl PartialOrd for AttachmentSubresource {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// 面 1 つへの操作 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AttachmentContentUse {
    /// 面の中身を読む。
    Read(AttachmentSubresource),
    /// 面の全体を書く。
    WriteAll(AttachmentSubresource),
    /// 面の一部を書く。
    WritePart(AttachmentSubresource),
    /// 面の中身を捨てる。
    Discard(AttachmentSubresource),
}

/// 台帳に登録する画像の形。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachmentShape {
    format: TextureFormat,
    dimension: TextureDimension,
    size: TextureExtent,
    mip_level_count: u32,
}

impl AttachmentShape {
    /// 形式・次元・大きさ・mip の数から作る。値は照らさないので、作成の検査を通った値を渡す。
    #[must_use]
    pub fn new(
        format: TextureFormat,
        dimension: TextureDimension,
        size: TextureExtent,
        mip_level_count: u32,
    ) -> Self {
        Self {
            format,
            dimension,
            size,
            mip_level_count,
        }
    }

    fn has_aspect(&self, aspect: AttachmentAspect) -> bool {
        match aspect {
            AttachmentAspect::Color => self.format.has_color_aspect(),
            AttachmentAspect::Depth => self.format.has_depth_aspect(),
            AttachmentAspect::Stencil => self.format.has_stencil_aspect(),
        }
    }

    /// `mip` の層の数。3 次元の奥行きは mip ごとに半分で下限は 1（奥行き 0 は 0）。
    fn layer_count(&self, mip: u32) -> u32 {
        let depth = self.size.depth_or_array_layers;
        match self.dimension {
            TextureDimension::D1 | TextureDimension::D2 => depth,
            TextureDimension::D3 => depth.min(1).max(depth.checked_shr(mip).unwrap_or(0)),
        }
    }
}

/// 埋める面 1 つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContentFill {
    /// 埋める面。
    pub subresource: AttachmentSubresource,
    /// 埋めが要る操作の、`plan` に渡した並びの中の位置。
    pub use_index: usize,
}

#[derive(Debug)]
struct Image {
    shape: AttachmentShape,
    /// 中身がある面だけを持つ。
    defined: HashSet<(AttachmentAspect, u32, u32)>,
}

/// 面ごとに中身があるかを覚える台帳。
///
/// ```
/// use fandhe_silicon_core::graphics::{
///     AttachmentAspect, AttachmentContentUse, AttachmentContents, AttachmentResource,
///     AttachmentShape, AttachmentSubresource,
/// };
/// use fandhe_silicon_core::texture::{TextureDimension, TextureExtent};
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let image = AttachmentResource::Texture(1);
/// let size = TextureExtent { width: 4, height: 4, depth_or_array_layers: 1 };
/// let mut contents = AttachmentContents::new();
/// contents.register(
///     image,
///     AttachmentShape::new(TextureFormat::Rgba8Unorm, TextureDimension::D2, size, 1),
/// )?;
/// let face = AttachmentSubresource::new(image, AttachmentAspect::Color, 0, 0);
/// let planned = contents.plan(&[AttachmentContentUse::Read(face)])?;
/// assert_eq!(planned.fills()[0].subresource, face);
/// planned.commit();
/// assert!(contents.is_defined(face)?);
/// # Ok::<(), fandhe_silicon_core::error::ContractError>(())
/// ```
#[derive(Debug, Default)]
pub struct AttachmentContents {
    images: HashMap<AttachmentResource, Image>,
}

impl AttachmentContents {
    /// 空の台帳を作る。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 画像を、全部の面の中身が無い状態で登録する。
    ///
    /// # Errors
    ///
    /// 同じ鍵が登録されているとき `InvalidArgument`。台帳は変わらない。
    pub fn register(
        &mut self,
        resource: AttachmentResource,
        shape: AttachmentShape,
    ) -> Result<(), ContractError> {
        match self.images.entry(resource) {
            Entry::Vacant(slot) => {
                slot.insert(Image {
                    shape,
                    defined: HashSet::new(),
                });
                Ok(())
            }
            Entry::Occupied(_) => Err(ContractError::InvalidArgument(format!(
                "attachment resource is already registered: {resource:?}"
            ))),
        }
    }

    /// 画像の登録と面の状態を消す。登録の無い鍵では何もしない。
    pub fn release(&mut self, resource: AttachmentResource) {
        self.images.remove(&resource);
    }

    /// 面に中身があるかを返す。
    ///
    /// # Errors
    ///
    /// 次のとき `InvalidArgument`。
    ///
    /// - 登録の無い画像
    /// - 形式が持たない面
    /// - mip の数以上の `mip_level`
    /// - その mip の層の数以上の `layer`
    pub fn is_defined(&self, subresource: AttachmentSubresource) -> Result<bool, ContractError> {
        let image = self.image(subresource)?;
        Ok(image
            .defined
            .contains(&(subresource.aspect, subresource.mip_level, subresource.layer)))
    }

    /// 投入する順に並べた `uses` について、埋める面と後の状態を計算する。台帳は変えない。
    ///
    /// 中身が無い面への `Read` と `WritePart` が埋める面になる。後の状態は
    /// `Discard` なら中身が無く、ほかの操作なら中身がある。
    /// 呼ぶ側は、`use_index` の操作の直前の時点で埋めが効くようにする。
    ///
    /// # Errors
    ///
    /// [`Self::is_defined`] が拒む面を指す操作があるとき `InvalidArgument`。
    pub fn plan(
        &mut self,
        uses: &[AttachmentContentUse],
    ) -> Result<PlannedContents<'_>, ContractError> {
        let mut changes = HashMap::new();
        let mut fills = Vec::new();
        for (use_index, content_use) in uses.iter().enumerate() {
            let (subresource, needs_content, defined_after) = match *content_use {
                AttachmentContentUse::Read(s) | AttachmentContentUse::WritePart(s) => {
                    (s, true, true)
                }
                AttachmentContentUse::WriteAll(s) => (s, false, true),
                AttachmentContentUse::Discard(s) => (s, false, false),
            };
            let in_ledger = self.is_defined(subresource)?;
            let defined = changes.get(&subresource).copied().unwrap_or(in_ledger);
            if needs_content && !defined {
                fills.push(ContentFill {
                    subresource,
                    use_index,
                });
            }
            changes.insert(subresource, defined_after);
        }
        Ok(PlannedContents {
            contents: self,
            changes,
            fills,
        })
    }

    fn image(&self, s: AttachmentSubresource) -> Result<&Image, ContractError> {
        self.images
            .get(&s.resource)
            .filter(|image| {
                image.shape.has_aspect(s.aspect)
                    && s.mip_level < image.shape.mip_level_count
                    && s.layer < image.shape.layer_count(s.mip_level)
            })
            .ok_or_else(|| {
                ContractError::InvalidArgument(format!("unknown attachment subresource: {s:?}"))
            })
    }
}

/// [`AttachmentContents::plan`] の結果。生きている間は台帳を可変で借りる。
#[derive(Debug)]
#[must_use]
pub struct PlannedContents<'c> {
    contents: &'c mut AttachmentContents,
    changes: HashMap<AttachmentSubresource, bool>,
    fills: Vec<ContentFill>,
}

impl PlannedContents<'_> {
    /// 0 で埋める面。`plan` に渡した並びの順。
    #[must_use]
    pub fn fills(&self) -> &[ContentFill] {
        &self.fills
    }

    /// 計算した後の状態を台帳に入れる。投入できたときだけ呼ぶ。呼ばずに捨てると台帳は変わらない。
    pub fn commit(self) {
        for (s, defined) in self.changes {
            if let Some(image) = self.contents.images.get_mut(&s.resource) {
                let key = (s.aspect, s.mip_level, s.layer);
                if defined {
                    image.defined.insert(key);
                } else {
                    image.defined.remove(&key);
                }
            }
        }
    }
}
