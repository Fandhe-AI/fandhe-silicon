//! 一時的な描画先を描画パスに置くときの検査の置き場（TASK-1942）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 背後実装の API は呼ばず、状態を持たない。

use crate::error::ContractError;
use crate::graphics::{AttachmentSource, LoadOp, Operations, RenderPassDescriptor, StoreOp};
use crate::texture::TextureUsage;

/// 描画パスの記述子のうち、一時的な描画先の開始・終わりの操作と解決先を照らす。
///
/// - 前提: `usage` は対象の作成の時に記録した用途を返す（handle の `usage()` を正にしない）。
///   一時的でない描画先の handle には `RENDER_ATTACHMENT` だけを返す。
/// - 呼ぶ側: 描画パスを記録する時点に、記述子のほかの照らしとは別に呼び、`Err` なら記録せず状態を変えない。
/// - 照らすのは用途に `TextureUsage::TRANSIENT_ATTACHMENT` を含む対象だけ。
/// - 順: 色（枠の順）、深度、ステンシル、解決先（枠の順）。対象ごとに `usage` を 1 回呼び、最初の 1 件で返す。
///
/// ```
/// use fandhe_silicon_core::graphics::{
///     check_transient_attachments, AttachmentSource, ColorAttachment, RenderPassDescriptor,
///     StoreOp,
/// };
/// use fandhe_silicon_core::render_target::RenderTargetHandle;
/// use fandhe_silicon_core::texture::TextureUsage;
///
/// let target = RenderTargetHandle::__backend_new(1, 2, 3);
/// let mut color = ColorAttachment::new(AttachmentSource::RenderTarget(&target));
/// color.ops.store = StoreOp::Discard;
/// let colors = [Some(color)];
/// let desc = RenderPassDescriptor::new(&colors);
/// let usage = TextureUsage::RENDER_ATTACHMENT | TextureUsage::TRANSIENT_ATTACHMENT;
/// assert!(check_transient_attachments(&desc, |_| Ok(usage)).is_ok());
/// ```
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{
///     check_transient_attachments, AttachmentSource, ColorAttachment, RenderPassDescriptor,
/// };
/// use fandhe_silicon_core::render_target::RenderTargetHandle;
/// use fandhe_silicon_core::texture::TextureUsage;
///
/// let target = RenderTargetHandle::__backend_new(1, 2, 3);
/// // 既定の終わりの操作は `Store`。
/// let colors = [Some(ColorAttachment::new(AttachmentSource::RenderTarget(&target)))];
/// let desc = RenderPassDescriptor::new(&colors);
/// let usage = TextureUsage::RENDER_ATTACHMENT | TextureUsage::TRANSIENT_ATTACHMENT;
/// assert!(matches!(
///     check_transient_attachments(&desc, |_| Ok(usage)),
///     Err(ContractError::InvalidArgument(_))
/// ));
/// ```
///
/// # Errors
///
/// 一時的な対象が次に当たると `InvalidArgument`。文言の後ろに `: ` と対象の種類（色と解決先は枠の番号つき）が続く。
///
/// - load が `Clear`・`DontCare` でない: `transient attachment must be cleared or marked as don't care on load`
/// - store が `Discard` でない: `transient attachment must be discarded on store`
/// - 深度・ステンシルの操作が `None`: `transient attachment must have load and store operations`
/// - 解決先にした: `transient attachment must not be a resolve target`
///
/// `usage` の `Err` はそのまま返す。
pub fn check_transient_attachments<'a>(
    desc: &RenderPassDescriptor<'a>,
    mut usage: impl FnMut(&AttachmentSource<'a>) -> Result<TextureUsage, ContractError>,
) -> Result<(), ContractError> {
    let mut is_transient = |source: &AttachmentSource<'a>| {
        usage(source).map(|u| u.contains(TextureUsage::TRANSIENT_ATTACHMENT))
    };

    for (slot, color) in desc.color_attachments.iter().enumerate() {
        let Some(color) = color else { continue };
        if is_transient(&color.source)? {
            check_operations(&color.ops, format_args!("color attachment {slot}"))?;
        }
    }
    if let Some(depth) = &desc.depth_attachment
        && is_transient(&depth.source)?
    {
        check_optional_operations(depth.depth_ops.as_ref(), format_args!("depth attachment"))?;
    }
    if let Some(stencil) = &desc.stencil_attachment
        && is_transient(&stencil.source)?
    {
        check_optional_operations(
            stencil.stencil_ops.as_ref(),
            format_args!("stencil attachment"),
        )?;
    }
    for (slot, color) in desc.color_attachments.iter().enumerate() {
        let Some(resolve) = color.as_ref().and_then(|c| c.resolve_target.as_ref()) else {
            continue;
        };
        if is_transient(resolve)? {
            return Err(rejected(
                "transient attachment must not be a resolve target",
                format_args!("resolve target {slot}"),
            ));
        }
    }
    Ok(())
}

/// 一時的な深度・ステンシルは操作を持つことを要る。
fn check_optional_operations<V>(
    ops: Option<&Operations<V>>,
    target: std::fmt::Arguments<'_>,
) -> Result<(), ContractError> {
    match ops {
        Some(ops) => check_operations(ops, target),
        None => Err(rejected(
            "transient attachment must have load and store operations",
            target,
        )),
    }
}

/// 一時的な対象の開始・終わりの操作を、開始から順に照らす。
fn check_operations<V>(
    ops: &Operations<V>,
    target: std::fmt::Arguments<'_>,
) -> Result<(), ContractError> {
    match ops.load {
        LoadOp::Clear(_) | LoadOp::DontCare => {}
        LoadOp::Load => {
            return Err(rejected(
                "transient attachment must be cleared or marked as don't care on load",
                target,
            ));
        }
    }
    match ops.store {
        StoreOp::Discard => Ok(()),
        StoreOp::Store => Err(rejected(
            "transient attachment must be discarded on store",
            target,
        )),
    }
}

fn rejected(head: &str, target: std::fmt::Arguments<'_>) -> ContractError {
    ContractError::InvalidArgument(format!("{head}: {target}"))
}
