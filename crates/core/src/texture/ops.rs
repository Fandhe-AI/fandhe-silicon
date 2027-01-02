//! テクスチャと view と外部テクスチャの作成・破棄とサンプラーの作成の操作の集まりの trait `TextureOps`。
//!
//! `texture` モジュールから再公開される。`Device::textures` が返す口の型で、
//! 記述子 `TextureDescriptor` を受けて handle `TextureHandle` を返す（TASK-150 のポインタ）。テクスチャの view を作る操作と、テクスチャと view を破棄する操作も持つ（TASK-372 のポインタ）。サンプラーの記述子を受けてサンプラーの handle を返す操作も持つ（TASK-150 のポインタ）。外部テクスチャを作る・破棄する操作も持つ（TASK-373 のポインタ）。

use super::{
    ExternalTexture, ExternalTextureDescriptor, TextureDescriptor, TextureHandle, TextureView,
    TextureViewDescriptor,
};
use crate::error::ContractError;
use crate::sampler::{SamplerDescriptor, SamplerHandle};

/// device から届くテクスチャと view と外部テクスチャの作成・破棄とサンプラーの作成の操作の集まり。
///
/// `create_texture`・`destroy_texture`・`create_view`・`destroy_view`・`create_sampler`・`create_external_texture`・`destroy_external_texture` に既定の本体は無く、どれかを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::texture::TextureOps;
/// struct T;
/// impl TextureOps for T {}
/// ```
///
/// `create_texture` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureHandle, TextureOps, TextureView,
///     TextureViewDescriptor,
/// };
/// use fandhe_silicon_core::texture::{ExternalTexture, ExternalTextureDescriptor};
/// struct T;
/// impl TextureOps for T {
///     fn destroy_texture(&self, _texture: TextureHandle) {}
///     fn destroy_view(&self, _view: TextureView<'_>) {}
///     fn create_sampler(
///         &self,
///         _desc: &SamplerDescriptor<'_>,
///     ) -> Result<SamplerHandle, ContractError> {
///         Ok(SamplerHandle::__backend_new(1, 1, 1))
///     }
///     fn create_view<'t>(
///         &self,
///         texture: &'t TextureHandle,
///         _desc: &TextureViewDescriptor,
///     ) -> Result<TextureView<'t>, ContractError> {
///         Ok(TextureView::__backend_new(texture, 1, 1, 1))
///     }
///     fn create_external_texture<'v>(
///         &self,
///         _desc: &ExternalTextureDescriptor<'_>,
///         planes: &[&'v TextureView<'v>],
///     ) -> Result<ExternalTexture<'v>, ContractError> {
///         Ok(ExternalTexture::__backend_new(planes, 1, 1, 1))
///     }
///     fn destroy_external_texture(&self, _texture: ExternalTexture<'_>) {}
/// }
/// ```
///
/// `destroy_texture` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureHandle, TextureOps, TextureView,
///     TextureViewDescriptor,
/// };
/// use fandhe_silicon_core::texture::{ExternalTexture, ExternalTextureDescriptor};
/// struct T;
/// impl TextureOps for T {
///     fn create_texture(
///         &self,
///         desc: &TextureDescriptor<'_>,
///     ) -> Result<TextureHandle, ContractError> {
///         Ok(TextureHandle::__backend_new(1, 1, 1, desc))
///     }
///     fn destroy_view(&self, _view: TextureView<'_>) {}
///     fn create_sampler(
///         &self,
///         _desc: &SamplerDescriptor<'_>,
///     ) -> Result<SamplerHandle, ContractError> {
///         Ok(SamplerHandle::__backend_new(1, 1, 1))
///     }
///     fn create_view<'t>(
///         &self,
///         texture: &'t TextureHandle,
///         _desc: &TextureViewDescriptor,
///     ) -> Result<TextureView<'t>, ContractError> {
///         Ok(TextureView::__backend_new(texture, 1, 1, 1))
///     }
///     fn create_external_texture<'v>(
///         &self,
///         _desc: &ExternalTextureDescriptor<'_>,
///         planes: &[&'v TextureView<'v>],
///     ) -> Result<ExternalTexture<'v>, ContractError> {
///         Ok(ExternalTexture::__backend_new(planes, 1, 1, 1))
///     }
///     fn destroy_external_texture(&self, _texture: ExternalTexture<'_>) {}
/// }
/// ```
///
/// `destroy_view` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureHandle, TextureOps, TextureView,
///     TextureViewDescriptor,
/// };
/// use fandhe_silicon_core::texture::{ExternalTexture, ExternalTextureDescriptor};
/// struct T;
/// impl TextureOps for T {
///     fn create_texture(
///         &self,
///         desc: &TextureDescriptor<'_>,
///     ) -> Result<TextureHandle, ContractError> {
///         Ok(TextureHandle::__backend_new(1, 1, 1, desc))
///     }
///     fn destroy_texture(&self, _texture: TextureHandle) {}
///     fn create_sampler(
///         &self,
///         _desc: &SamplerDescriptor<'_>,
///     ) -> Result<SamplerHandle, ContractError> {
///         Ok(SamplerHandle::__backend_new(1, 1, 1))
///     }
///     fn create_view<'t>(
///         &self,
///         texture: &'t TextureHandle,
///         _desc: &TextureViewDescriptor,
///     ) -> Result<TextureView<'t>, ContractError> {
///         Ok(TextureView::__backend_new(texture, 1, 1, 1))
///     }
///     fn create_external_texture<'v>(
///         &self,
///         _desc: &ExternalTextureDescriptor<'_>,
///         planes: &[&'v TextureView<'v>],
///     ) -> Result<ExternalTexture<'v>, ContractError> {
///         Ok(ExternalTexture::__backend_new(planes, 1, 1, 1))
///     }
///     fn destroy_external_texture(&self, _texture: ExternalTexture<'_>) {}
/// }
/// ```
///
/// `create_sampler` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureHandle, TextureOps, TextureView,
///     TextureViewDescriptor,
/// };
/// use fandhe_silicon_core::texture::{ExternalTexture, ExternalTextureDescriptor};
/// struct T;
/// impl TextureOps for T {
///     fn create_texture(
///         &self,
///         desc: &TextureDescriptor<'_>,
///     ) -> Result<TextureHandle, ContractError> {
///         Ok(TextureHandle::__backend_new(1, 1, 1, desc))
///     }
///     fn destroy_texture(&self, _texture: TextureHandle) {}
///     fn destroy_view(&self, _view: TextureView<'_>) {}
///     fn create_view<'t>(
///         &self,
///         texture: &'t TextureHandle,
///         _desc: &TextureViewDescriptor,
///     ) -> Result<TextureView<'t>, ContractError> {
///         Ok(TextureView::__backend_new(texture, 1, 1, 1))
///     }
///     fn create_external_texture<'v>(
///         &self,
///         _desc: &ExternalTextureDescriptor<'_>,
///         planes: &[&'v TextureView<'v>],
///     ) -> Result<ExternalTexture<'v>, ContractError> {
///         Ok(ExternalTexture::__backend_new(planes, 1, 1, 1))
///     }
///     fn destroy_external_texture(&self, _texture: ExternalTexture<'_>) {}
/// }
/// ```
///
/// `create_view` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
/// use fandhe_silicon_core::texture::{TextureDescriptor, TextureHandle, TextureOps, TextureView};
/// use fandhe_silicon_core::texture::{ExternalTexture, ExternalTextureDescriptor};
/// struct T;
/// impl TextureOps for T {
///     fn create_texture(
///         &self,
///         desc: &TextureDescriptor<'_>,
///     ) -> Result<TextureHandle, ContractError> {
///         Ok(TextureHandle::__backend_new(1, 1, 1, desc))
///     }
///     fn destroy_texture(&self, _texture: TextureHandle) {}
///     fn destroy_view(&self, _view: TextureView<'_>) {}
///     fn create_sampler(
///         &self,
///         _desc: &SamplerDescriptor<'_>,
///     ) -> Result<SamplerHandle, ContractError> {
///         Ok(SamplerHandle::__backend_new(1, 1, 1))
///     }
///     fn create_external_texture<'v>(
///         &self,
///         _desc: &ExternalTextureDescriptor<'_>,
///         planes: &[&'v TextureView<'v>],
///     ) -> Result<ExternalTexture<'v>, ContractError> {
///         Ok(ExternalTexture::__backend_new(planes, 1, 1, 1))
///     }
///     fn destroy_external_texture(&self, _texture: ExternalTexture<'_>) {}
/// }
/// ```
///
/// `create_external_texture` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureHandle,
///     TextureOps, TextureView, TextureViewDescriptor,
/// };
/// use fandhe_silicon_core::texture::{ExternalTexture, ExternalTextureDescriptor};
/// struct T;
/// impl TextureOps for T {
///     fn create_texture(
///         &self,
///         desc: &TextureDescriptor<'_>,
///     ) -> Result<TextureHandle, ContractError> {
///         Ok(TextureHandle::__backend_new(1, 1, 1, desc))
///     }
///     fn destroy_texture(&self, _texture: TextureHandle) {}
///     fn destroy_view(&self, _view: TextureView<'_>) {}
///     fn create_sampler(
///         &self,
///         _desc: &SamplerDescriptor<'_>,
///     ) -> Result<SamplerHandle, ContractError> {
///         Ok(SamplerHandle::__backend_new(1, 1, 1))
///     }
///     fn create_view<'t>(
///         &self,
///         texture: &'t TextureHandle,
///         _desc: &TextureViewDescriptor,
///     ) -> Result<TextureView<'t>, ContractError> {
///         Ok(TextureView::__backend_new(texture, 1, 1, 1))
///     }
///     fn destroy_external_texture(&self, _texture: ExternalTexture<'_>) {}
/// }
/// ```
///
/// `destroy_external_texture` だけを持たない実装は拒まれる。
///
/// ```compile_fail,E0046
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureHandle,
///     TextureOps, TextureView, TextureViewDescriptor,
/// };
/// use fandhe_silicon_core::texture::{ExternalTexture, ExternalTextureDescriptor};
/// struct T;
/// impl TextureOps for T {
///     fn create_texture(
///         &self,
///         desc: &TextureDescriptor<'_>,
///     ) -> Result<TextureHandle, ContractError> {
///         Ok(TextureHandle::__backend_new(1, 1, 1, desc))
///     }
///     fn destroy_texture(&self, _texture: TextureHandle) {}
///     fn destroy_view(&self, _view: TextureView<'_>) {}
///     fn create_sampler(
///         &self,
///         _desc: &SamplerDescriptor<'_>,
///     ) -> Result<SamplerHandle, ContractError> {
///         Ok(SamplerHandle::__backend_new(1, 1, 1))
///     }
///     fn create_view<'t>(
///         &self,
///         texture: &'t TextureHandle,
///         _desc: &TextureViewDescriptor,
///     ) -> Result<TextureView<'t>, ContractError> {
///         Ok(TextureView::__backend_new(texture, 1, 1, 1))
///     }
///     fn create_external_texture<'v>(
///         &self,
///         _desc: &ExternalTextureDescriptor<'_>,
///         planes: &[&'v TextureView<'v>],
///     ) -> Result<ExternalTexture<'v>, ContractError> {
///         Ok(ExternalTexture::__backend_new(planes, 1, 1, 1))
///     }
/// }
/// ```
///
/// 持てば通る。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::sampler::{SamplerDescriptor, SamplerHandle};
/// use fandhe_silicon_core::texture_format::TextureFormat;
/// use fandhe_silicon_core::texture::{
///     TextureDescriptor, TextureDimension, TextureExtent, TextureHandle,
///     TextureOps, TextureUsage, TextureView, TextureViewDescriptor,
/// };
/// use fandhe_silicon_core::texture::{ExternalTexture, ExternalTextureDescriptor};
/// struct T;
/// impl TextureOps for T {
///     fn create_texture(
///         &self,
///         desc: &TextureDescriptor<'_>,
///     ) -> Result<TextureHandle, ContractError> {
///         Ok(TextureHandle::__backend_new(1, 1, 1, desc))
///     }
///     fn destroy_texture(&self, _texture: TextureHandle) {}
///     fn destroy_view(&self, _view: TextureView<'_>) {}
///     fn create_sampler(
///         &self,
///         _desc: &SamplerDescriptor<'_>,
///     ) -> Result<SamplerHandle, ContractError> {
///         Ok(SamplerHandle::__backend_new(1, 1, 1))
///     }
///     fn create_view<'t>(
///         &self,
///         texture: &'t TextureHandle,
///         _desc: &TextureViewDescriptor,
///     ) -> Result<TextureView<'t>, ContractError> {
///         Ok(TextureView::__backend_new(texture, 1, 1, 1))
///     }
///     fn create_external_texture<'v>(
///         &self,
///         _desc: &ExternalTextureDescriptor<'_>,
///         planes: &[&'v TextureView<'v>],
///     ) -> Result<ExternalTexture<'v>, ContractError> {
///         Ok(ExternalTexture::__backend_new(planes, 1, 1, 1))
///     }
///     fn destroy_external_texture(&self, _texture: ExternalTexture<'_>) {}
/// }
/// let desc = TextureDescriptor::new(
///     TextureDimension::D2,
///     TextureExtent { width: 4, height: 4, depth_or_array_layers: 1 },
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::TEXTURE_BINDING,
/// );
/// assert!(T.create_texture(&desc).is_ok());
/// assert!(T.create_sampler(&SamplerDescriptor::default()).is_ok());
/// ```
pub trait TextureOps {
    /// 記述子を受けてテクスチャを作る。検査と生成の中身は実装が決める。
    ///
    /// 対応する項目のポインタ: DEV-153。
    fn create_texture(&self, desc: &TextureDescriptor<'_>) -> Result<TextureHandle, ContractError>;

    /// テクスチャを破棄する。handle を値で受けて消費し、`Result` は返さない。
    ///
    /// `dyn TextureOps` 越しに呼べる。
    ///
    /// ```
    /// use fandhe_silicon_core::texture::{TextureHandle, TextureOps};
    /// fn f(o: &dyn TextureOps, h: TextureHandle) {
    ///     o.destroy_texture(h);
    /// }
    /// ```
    ///
    /// 破棄の後に同じ handle を使うとコンパイルできない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::texture::{TextureHandle, TextureOps};
    /// fn f(o: &dyn TextureOps, h: TextureHandle) {
    ///     o.destroy_texture(h);
    ///     let _ = h.width();
    /// }
    /// ```
    ///
    /// 同じ handle を 2 回破棄するとコンパイルできない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::texture::{TextureHandle, TextureOps};
    /// fn f(o: &dyn TextureOps, h: TextureHandle) {
    ///     o.destroy_texture(h);
    ///     o.destroy_texture(h);
    /// }
    /// ```
    ///
    /// view が残る間に元の handle を破棄するとコンパイルできない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::texture::{TextureHandle, TextureOps, TextureView};
    /// fn f(o: &dyn TextureOps, h: TextureHandle) {
    ///     let v = TextureView::__backend_new(&h, 1, 2, 3);
    ///     o.destroy_texture(h);
    ///     let _ = v.texture();
    /// }
    /// ```
    ///
    /// 対応する項目のポインタ: TEX-19。
    fn destroy_texture(&self, texture: TextureHandle);

    /// `texture` の view を作る（TASK-372 のポインタ）。
    ///
    /// 返る view は元の handle を借用する。記述子の検査と生成の中身は実装が決める。
    /// 提供しない実装は `Unsupported` を返す。
    ///
    /// `dyn TextureOps` 越しに、作成・view の破棄・元の破棄を続けて呼べる。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::texture::{TextureHandle, TextureOps, TextureViewDescriptor};
    /// fn f(o: &dyn TextureOps, h: TextureHandle) -> Result<(), ContractError> {
    ///     let v = o.create_view(&h, &TextureViewDescriptor::new())?;
    ///     o.destroy_view(v);
    ///     o.destroy_texture(h);
    ///     Ok(())
    /// }
    /// ```
    fn create_view<'t>(
        &self,
        texture: &'t TextureHandle,
        desc: &TextureViewDescriptor,
    ) -> Result<TextureView<'t>, ContractError>;

    /// view を破棄する。view を値で受けて消費し、`Result` は返さない。
    ///
    /// view の破棄の後に元の handle を破棄できる。
    ///
    /// ```
    /// use fandhe_silicon_core::texture::{TextureHandle, TextureOps, TextureView};
    /// fn f(o: &dyn TextureOps, h: TextureHandle) {
    ///     let v = TextureView::__backend_new(&h, 1, 2, 3);
    ///     o.destroy_view(v);
    ///     o.destroy_texture(h);
    /// }
    /// ```
    ///
    /// 破棄の後に同じ view を使うとコンパイルできない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::texture::{TextureHandle, TextureOps, TextureView};
    /// fn f(o: &dyn TextureOps, h: TextureHandle) {
    ///     let v = TextureView::__backend_new(&h, 1, 2, 3);
    ///     o.destroy_view(v);
    ///     let _ = v.texture();
    /// }
    /// ```
    ///
    /// 対応する項目のポインタ: TEX-19。
    fn destroy_view<'t>(&self, view: TextureView<'t>);

    /// サンプラーの記述子を受けてサンプラーを作る。検査と生成の中身は実装が決める。
    ///
    /// 対応する項目のポインタ: DEV-154。
    fn create_sampler(&self, desc: &SamplerDescriptor<'_>) -> Result<SamplerHandle, ContractError>;

    /// 平面の view を束ねて外部テクスチャを作る（TASK-373 のポインタ）。
    ///
    /// 返る値は平面の view を借用する。照らしと生成の中身は実装が決める。
    /// 提供しない実装は `Unsupported` を返す。
    ///
    /// `dyn TextureOps` 越しに、作成と破棄の後で view とテクスチャを破棄できる。
    ///
    /// ```
    /// use fandhe_silicon_core::error::ContractError;
    /// use fandhe_silicon_core::texture::{
    ///     ExternalTextureDescriptor, ExternalTextureFormat, TextureHandle, TextureOps,
    ///     TextureViewDescriptor,
    /// };
    /// fn f(o: &dyn TextureOps, h: TextureHandle) -> Result<(), ContractError> {
    ///     let v = o.create_view(&h, &TextureViewDescriptor::new())?;
    ///     let desc = ExternalTextureDescriptor::new(ExternalTextureFormat::Rgba);
    ///     let e = o.create_external_texture(&desc, &[&v])?;
    ///     o.destroy_external_texture(e);
    ///     o.destroy_view(v);
    ///     o.destroy_texture(h);
    ///     Ok(())
    /// }
    /// ```
    ///
    /// 外部テクスチャが残る間に平面の view を破棄するとコンパイルできない。
    ///
    /// ```compile_fail,E0505
    /// use fandhe_silicon_core::texture::{ExternalTexture, TextureOps, TextureView};
    /// fn f(o: &dyn TextureOps, v: TextureView<'_>) {
    ///     let e = ExternalTexture::__backend_new(&[&v], 1, 2, 3);
    ///     o.destroy_view(v);
    ///     o.destroy_external_texture(e);
    /// }
    /// ```
    fn create_external_texture<'v>(
        &self,
        desc: &ExternalTextureDescriptor<'_>,
        planes: &[&'v TextureView<'v>],
    ) -> Result<ExternalTexture<'v>, ContractError>;

    /// 外部テクスチャを破棄する。値で受けて消費し、`Result` は返さない。
    ///
    /// 平面の view と元のテクスチャは破棄しない。
    ///
    /// 破棄の後に同じ値を使うとコンパイルできない。
    ///
    /// ```compile_fail,E0382
    /// use fandhe_silicon_core::texture::{ExternalTexture, TextureOps};
    /// fn f(o: &dyn TextureOps, e: ExternalTexture<'_>) {
    ///     o.destroy_external_texture(e);
    ///     let _ = &e;
    /// }
    /// ```
    fn destroy_external_texture(&self, texture: ExternalTexture<'_>);
}
