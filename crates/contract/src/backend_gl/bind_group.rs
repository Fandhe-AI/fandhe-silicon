//! 束縛の組の項目を配置の宣言と照らし、GL に渡す値を選ぶ子モジュール（TASK-2655 のポインタ）。
//!
//! 組は、渡した項目と配置を持つだけの値で、GL の物を持たない。GL は呼ばない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code creates a GL-internal bind group")
)]

use std::collections::BTreeMap;

use fandhe_silicon_core::binding::{
    BindGroupLayout, BindingDeclaration, BufferBinding, BufferBindingType,
};
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::sampler::SamplerHandle;
use fandhe_silicon_core::texture::{
    ResolvedTextureView, StorageTextureAccess, TextureAspect, TextureDescriptor, TextureDimension,
    TextureView, TextureViewDimension,
};
use fandhe_silicon_core::texture_format::TextureFormat;

use super::binding::declarations;
use super::format;
use super::texture::Target;
use super::version::ContextVersion;

/// 束縛する資源。共通の `BindingResource` はバッファだけなので、GL の内側で持つ。
#[derive(Debug, Clone)]
pub(super) enum Resource<'a> {
    Buffer(BufferBinding<'a>),
    Sampler(&'a SamplerHandle),
    /// 標本化するテクスチャと storage texture の view。
    Texture(&'a TextureView<'a>),
}

/// 束縛の組の項目 1 件。
#[derive(Debug, Clone)]
pub(super) struct Entry<'a> {
    pub(super) binding: u32,
    pub(super) resource: Resource<'a>,
}

/// 束縛の組。資源と配置を借用する。使うときに、もう 1 回照らすこと（資源は、組が残っていても破棄できる）。
#[derive(Debug)]
pub(super) struct BindGroup<'a> {
    /// 作った device の識別子。
    pub(super) device_id: u64,
    pub(super) layout: &'a BindGroupLayout,
    pub(super) entries: Vec<Entry<'a>>,
}

/// 番号で束縛するバッファの target。値は GL の番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum BufferTarget {
    /// `GL_UNIFORM_BUFFER`。
    Uniform = 0x8A11,
    /// `GL_SHADER_STORAGE_BUFFER`。
    Storage = 0x90D2,
}

impl BufferTarget {
    pub(super) fn of(ty: &BufferBindingType) -> Result<Self, ContractError> {
        match ty {
            BufferBindingType::Uniform => Ok(Self::Uniform),
            BufferBindingType::Storage { .. } => Ok(Self::Storage),
            _ => Err(UNSUPPORTED),
        }
    }
}

/// `glBindImageTexture` に渡す読み書きの別。値は GL の番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum ImageAccess {
    /// `GL_READ_ONLY`。
    ReadOnly = 0x88B8,
    /// `GL_WRITE_ONLY`。
    WriteOnly = 0x88B9,
    /// `GL_READ_WRITE`。
    ReadWrite = 0x88BA,
}

/// GL に渡す値にした資源 1 つ。GL の名前は持たず、device の表の識別子で指す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Bound {
    Buffer {
        id: u64,
        target: BufferTarget,
        offset: i32,
        size: i32,
    },
    Sampler {
        id: u64,
    },
    Texture {
        id: u64,
        target: Target,
        aspect: TextureAspect,
        /// 最初と最後の mip の段。
        levels: [i32; 2],
    },
    Image {
        id: u64,
        level: i32,
        /// 束縛する層。全部の層なら `None`。
        layer: Option<i32>,
        access: ImageAccess,
        /// GL の内部の形式。
        format: u32,
    },
}

/// 宣言と資源の対を、束縛の番号の昇順に返す。
///
/// - エラー: 配置の宣言のエラーは `declarations` と同じ。宣言に無い番号・重なった番号・項目の無い宣言・配列の宣言は `InvalidArgument`。
/// - 配置の値は誰でも作れるので、作ったときの照らしを当てにしない。
pub(super) fn pair<'g>(
    layout: &'g BindGroupLayout,
    entries: &'g [Entry<'g>],
) -> Result<Vec<(&'g BindingDeclaration, &'g Resource<'g>)>, ContractError> {
    let declared = declarations(layout.entries())?;
    let mut given = BTreeMap::new();
    for entry in entries {
        if !declared.contains_key(&entry.binding) {
            return Err(refused(entry.binding, "is not declared in the layout"));
        }
        if given.insert(entry.binding, &entry.resource).is_some() {
            return Err(refused(entry.binding, "is given more than once"));
        }
    }
    declared
        .into_iter()
        .map(|(binding, declaration)| {
            let resource = given
                .get(&binding)
                .ok_or_else(|| refused(binding, "has no entry"))?;
            if declaration.count.is_some() {
                let reason = "is declared as an array and cannot take a single resource";
                return Err(refused(binding, reason));
            }
            Ok((declaration, *resource))
        })
        .collect()
}

/// view がテクスチャの全部の層を指すか。`source` は、テクスチャを作ったときの値。
fn covers_all_layers(source: &TextureDescriptor<'_>, view: &ResolvedTextureView) -> bool {
    let layers = match source.dimension {
        TextureDimension::D2 => source.size.depth_or_array_layers,
        _ => 1,
    };
    view.base_array_layer() == 0 && view.array_layer_count() == layers
}

/// 標本化するテクスチャの値を選ぶ。`id`・`source`・`target` は、テクスチャの識別子、作ったときの値、確保したときの target。
///
/// GL は層の一部だけを見せられず、確保したときの target と形式でしか束縛できない。全部の層を指さない view、
/// 次元が `target` に合わない view、形式を読み替える view は、違う中身を黙って見せずに `Unsupported`。
pub(super) fn sampled(
    id: u64,
    source: &TextureDescriptor<'_>,
    target: Target,
    view: &ResolvedTextureView,
) -> Result<Bound, ContractError> {
    let matches = match view.dimension() {
        // 1 次元のテクスチャは、高さ 1 の 2 次元で確保してある。
        TextureViewDimension::D1 => target == Target::D2,
        TextureViewDimension::D2 => matches!(target, Target::D2 | Target::D2Multisample),
        TextureViewDimension::D2Array => target == Target::D2Array,
        TextureViewDimension::Cube => target == Target::CubeMap,
        TextureViewDimension::CubeArray => target == Target::CubeMapArray,
        TextureViewDimension::D3 => target == Target::D3,
        _ => false,
    };
    // 面を選ぶ view の形式は面で決まるので、読み替えに当たらない。
    let reinterprets = view.aspect() == TextureAspect::All && view.format() != source.format;
    if !matches || reinterprets || !covers_all_layers(source, view) {
        return Err(UNSUPPORTED);
    }
    let first = view.base_mip_level();
    let last = first.saturating_add(view.mip_level_count().saturating_sub(1));
    Ok(Bound::Texture {
        id,
        target,
        aspect: view.aspect(),
        levels: [gl_index(first)?, gl_index(last)?],
    })
}

/// storage texture の値を選ぶ。`id`・`source`・`target` は `sampled` と同じ。`format` と `access` は、束縛の宣言のもの。
///
/// 層は、view の次元が 1 次元か 2 次元なら view の最初の 1 つ、ほかは全部。次は `Unsupported`。
///
/// - `context` で画像に束縛できない形式（テクスチャの形式と宣言の形式の両方を照らす）。
/// - 全部の層を指さない配列か cube の view（全部の層を束縛すると、view の外の層を読み書きする）。
/// - 全部の層を束縛する view のうち、次元が `target` に合わないもの（画像の次元は `target` で決まる）。
pub(super) fn image(
    id: u64,
    source: &TextureDescriptor<'_>,
    target: Target,
    view: &ResolvedTextureView,
    format: TextureFormat,
    access: StorageTextureAccess,
    context: ContextVersion,
) -> Result<Bound, ContractError> {
    let every_layer = |required: Target| {
        let shown = target == required && covers_all_layers(source, view);
        shown.then_some(None).ok_or(UNSUPPORTED)
    };
    let layer = match view.dimension() {
        TextureViewDimension::D1 | TextureViewDimension::D2 => {
            Some(gl_index(view.base_array_layer())?)
        }
        TextureViewDimension::D2Array => every_layer(Target::D2Array)?,
        TextureViewDimension::Cube => every_layer(Target::CubeMap)?,
        TextureViewDimension::CubeArray => every_layer(Target::CubeMapArray)?,
        // 層を 1 つに絞ると、最初の断面だけになる。
        TextureViewDimension::D3 => every_layer(Target::D3)?,
        _ => return Err(UNSUPPORTED),
    };
    if format::image_format(source.format, context).is_none() {
        return Err(UNSUPPORTED);
    }
    Ok(Bound::Image {
        id,
        level: gl_index(view.base_mip_level())?,
        layer,
        access: match access {
            StorageTextureAccess::ReadOnly => ImageAccess::ReadOnly,
            StorageTextureAccess::WriteOnly => ImageAccess::WriteOnly,
            StorageTextureAccess::ReadWrite | StorageTextureAccess::Atomic => {
                ImageAccess::ReadWrite
            }
            _ => return Err(UNSUPPORTED),
        },
        format: format::image_format(format, context).ok_or(UNSUPPORTED)?,
    })
}

/// 作れない束縛の組のエラー。
const UNSUPPORTED: ContractError = ContractError::Unsupported {
    op: "create_bind_group",
    backend: BackendKind::Gl,
};

/// 束縛の番号を載せた `InvalidArgument`。
pub(super) fn refused(binding: u32, reason: &str) -> ContractError {
    ContractError::InvalidArgument(format!("binding {binding} {reason}"))
}

/// 段と層の番号を GL の型にする。入らなければ `InvalidArgument`。
fn gl_index(value: u32) -> Result<i32, ContractError> {
    i32::try_from(value).map_err(|_| {
        ContractError::InvalidArgument(format!(
            "texture level or layer ({value}) exceeds the GL limit ({})",
            i32::MAX
        ))
    })
}
