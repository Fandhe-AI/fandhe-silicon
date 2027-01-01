//! 束縛の組の項目を、資源の種類ごとに、配置の宣言と呼ぶ側の記録の値に照らす純粋関数。
//!
//! 対応づけ: TASK-2001（ポインタのみ）。

use super::bind_group_check::{match_entries, refused, resolve};
use super::{
    BindGroupEntry, BindGroupLayout, BindingResource, BindingType, BufferBindingLimits,
    ResolvedBufferBinding, check_sampler_binding, check_storage_texture_binding,
    check_texture_binding,
};
use crate::error::ContractError;
use crate::memory::BufferHandle;
use crate::sampler::{ResolvedSampler, SamplerHandle};
use crate::texture::{ResolvedTextureView, TextureView};
use crate::texture_format_features::TextureFormatFeatures;

/// [`validate_bind_group_resources`] が資源の記録の値を読む口。呼ぶ側が実装する。
///
/// ハンドルは safe な口で誰でも作れる。実装は device の識別子を照らしてから記録を引き、記録の値を返すこと。
pub trait BindGroupFacts {
    /// バッファの実際の長さ（バイト）。
    fn buffer_byte_len(&self, buffer: &BufferHandle) -> Result<u64, ContractError>;

    /// view の記録の値。
    fn texture_view(&self, view: &TextureView<'_>) -> Result<BoundTextureView, ContractError>;

    /// サンプラーの記録の値。
    fn sampler(&self, sampler: &SamplerHandle) -> Result<ResolvedSampler, ContractError>;
}

/// [`BindGroupFacts::texture_view`] が返す view の記録の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct BoundTextureView {
    /// 検査を通った view の値。
    pub view: ResolvedTextureView,
    /// 元のテクスチャのサンプル数。
    pub sample_count: u32,
    /// view の形式の値。
    pub features: TextureFormatFeatures,
}

impl BoundTextureView {
    /// 値を写して作る。検査はしない。
    #[must_use]
    pub const fn new(
        view: ResolvedTextureView,
        sample_count: u32,
        features: TextureFormatFeatures,
    ) -> Self {
        Self {
            view,
            sample_count,
            features,
        }
    }
}

/// 束縛の組の項目を照らし、バッファの項目の解決した範囲を、項目の順に返す。
///
/// 受けるのは、単体の資源と宣言の次の組だけ。バッファとバッファ、サンプラーとサンプラー、
/// view とテクスチャか storage テクスチャ。判定には `facts` の返す値を使う。
///
/// `limits` が `None` なら、`offset` の整列と大きさの上限を照らさない。照らすかどうかは呼ぶ側の責任。
/// device の識別子・バッファの用途・可視性・storage テクスチャのアクセス・宣言どうしの整合・
/// テクスチャとサンプラーの組み合わせは照らさない。
///
/// ```
/// use fandhe_silicon_core::binding::*;
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::memory::BufferHandle;
/// use fandhe_silicon_core::sampler::{
///     ResolvedSampler, SamplerDescriptor, SamplerHandle, check_sampler_descriptor,
/// };
/// use fandhe_silicon_core::texture::TextureView;
/// # use fandhe_silicon_core::capability::{Capabilities, CapabilityLevel, FeatureId, LimitsTable};
/// # static LIMITS: LimitsTable = LimitsTable {
/// #     max_buffer_bytes: 0,
/// #     max_dispatch_dims: [0, 0, 0],
/// #     max_texture_size: 0,
/// # };
/// # struct Dev;
/// # impl Capabilities for Dev {
/// #     fn query(&self, _: FeatureId) -> CapabilityLevel {
/// #         CapabilityLevel::S2
/// #     }
/// #     fn limits(&self) -> &LimitsTable {
/// #         &LIMITS
/// #     }
/// # }
/// struct Records(ResolvedSampler);
/// impl BindGroupFacts for Records {
///     fn buffer_byte_len(&self, _: &BufferHandle) -> Result<u64, ContractError> {
///         Err(ContractError::DeviceMismatch)
///     }
///     fn texture_view(&self, _: &TextureView<'_>) -> Result<BoundTextureView, ContractError> {
///         Err(ContractError::DeviceMismatch)
///     }
///     fn sampler(&self, _: &SamplerHandle) -> Result<ResolvedSampler, ContractError> {
///         Ok(self.0)
///     }
/// }
/// let desc = SamplerDescriptor::default();
/// let records = Records(check_sampler_descriptor(&desc, &Dev, |_| CapabilityLevel::S1).unwrap());
/// let declarations = [BindingDeclaration::new(
///     0,
///     ShaderStageSet::COMPUTE,
///     BindingType::sampler(SamplerBindingType::Filtering),
/// )];
/// let layout = BindGroupLayout::__backend_new(7, &BindGroupLayoutDescriptor::new(&declarations));
/// let sampler = SamplerHandle::__backend_new(0, 1, 7);
/// let entries = [BindGroupEntry::new(0, BindingResource::Sampler(&sampler))];
/// let ranges = validate_bind_group_resources(&layout, &entries, &records, None).unwrap();
/// assert!(ranges.is_empty());
/// ```
///
/// # Errors
///
/// `facts` の返した `Err` は、値を変えずに返す。ほかは次のどれかに外れると
/// `ContractError::InvalidArgument`。外れが 2 つ以上あるときに、どれを返すかは約束しない。
///
/// - 配置の宣言と項目の束縛の番号が、どちらも重ならず、1 対 1 に対応する。
/// - 宣言が配列でなく、資源の種類が宣言の種類に合う。
/// - バッファの範囲が [`validate_bind_group_buffers`](super::validate_bind_group_buffers) の条件を満たす
///   （整列と上限は `limits` が `Some` のときだけ）。
/// - サンプラーと view の値が、[`check_sampler_binding`]・[`check_texture_binding`]・
///   [`check_storage_texture_binding`] を通る。
pub fn validate_bind_group_resources<F: BindGroupFacts + ?Sized>(
    layout: &BindGroupLayout,
    entries: &[BindGroupEntry<'_>],
    facts: &F,
    limits: Option<&BufferBindingLimits>,
) -> Result<Vec<ResolvedBufferBinding>, ContractError> {
    let declarations = match_entries(layout, entries)?;
    let mut ranges = Vec::new();
    for entry in entries {
        let binding = entry.binding;
        let declaration = declarations[&binding];
        if declaration.count.is_some() {
            return Err(refused(
                binding,
                "is declared as an array and cannot take a single resource",
            ));
        }
        match (&entry.resource, &declaration.ty) {
            (
                BindingResource::Buffer(buffer),
                BindingType::Buffer {
                    ty,
                    min_binding_size,
                    ..
                },
            ) => {
                let byte_len = facts.buffer_byte_len(buffer.buffer)?;
                let min = *min_binding_size;
                ranges.push(resolve(binding, buffer, ty, min, byte_len, limits)?);
            }
            (BindingResource::Sampler(sampler), BindingType::Sampler { ty, .. }) => {
                let record = facts.sampler(sampler)?;
                at_binding(binding, check_sampler_binding(*ty, &record))?;
            }
            (
                BindingResource::TextureView(view),
                BindingType::Texture {
                    sample_type,
                    view_dimension,
                    multisampled,
                    ..
                },
            ) => {
                let record = facts.texture_view(view)?;
                let checked = check_texture_binding(
                    *sample_type,
                    *view_dimension,
                    *multisampled,
                    &record.view,
                    record.sample_count,
                    &record.features,
                );
                at_binding(binding, checked)?;
            }
            (
                BindingResource::TextureView(view),
                BindingType::StorageTexture {
                    format,
                    view_dimension,
                    ..
                },
            ) => {
                let record = facts.texture_view(view)?;
                let checked = check_storage_texture_binding(*format, *view_dimension, &record.view);
                at_binding(binding, checked)?;
            }
            _ => {
                return Err(refused(
                    binding,
                    "has a resource that does not match the declaration",
                ));
            }
        }
    }
    Ok(ranges)
}

/// 種類ごとの検査の `InvalidArgument` の頭に、束縛の番号を置く。
fn at_binding(binding: u32, checked: Result<(), ContractError>) -> Result<(), ContractError> {
    checked.map_err(|error| match error {
        ContractError::InvalidArgument(message) => {
            ContractError::InvalidArgument(format!("binding {binding}: {message}"))
        }
        other => other,
    })
}
