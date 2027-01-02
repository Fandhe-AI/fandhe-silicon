//! 外部テクスチャを指す型（TASK-373）。
//!
//! `texture` モジュールの一部で、公開のパスは `fandhe_silicon_core::texture::ExternalTexture`。

use core::marker::PhantomData;

use super::TextureView;

/// 外部テクスチャを指す不透明な handle。平面の view を借用する（TASK-373）。
///
/// `Clone`・`Copy`・`Drop` を実装しないので、落としただけでは下位の物を手放さない。
/// 手放すのは [`TextureOps::destroy_external_texture`](super::TextureOps::destroy_external_texture)。
/// `__backend_*` は背後実装だけが使う口で、`__backend_new` は safe で誰でも値を作れる。
///
/// ```
/// use fandhe_silicon_core::texture::{
///     ExternalTexture, TextureDescriptor, TextureDimension, TextureExtent, TextureHandle,
///     TextureUsage, TextureView,
/// };
/// use fandhe_silicon_core::texture_format::TextureFormat;
///
/// let desc = TextureDescriptor::new(
///     TextureDimension::D2,
///     TextureExtent { width: 4, height: 4, depth_or_array_layers: 1 },
///     TextureFormat::Rgba8Unorm,
///     TextureUsage::TEXTURE_BINDING,
/// );
/// let h = TextureHandle::__backend_new(5, 3, 1, &desc);
/// let v = TextureView::__backend_new(&h, 5, 2, 1);
/// let e = ExternalTexture::__backend_new(&[&v], 5, 7, 1);
/// assert_eq!(e.__backend_generation(), 5);
/// assert_eq!(e.__backend_id(), 7);
/// assert_eq!(e.__backend_device_id(), 1);
/// ```
///
/// `clone` は呼べない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::texture::ExternalTexture;
/// let e = ExternalTexture::__backend_new(&[], 5, 7, 1);
/// let _ = e.clone();
/// ```
///
/// 外の crate からは構造体式で作れない。
///
/// ```compile_fail,E0451
/// use core::marker::PhantomData;
/// use fandhe_silicon_core::texture::ExternalTexture;
/// let _ = ExternalTexture {
///     generation: 0,
///     id: 0,
///     device_id: 0,
///     planes: PhantomData,
/// };
/// ```
#[derive(Debug)]
pub struct ExternalTexture<'v> {
    generation: u64,
    id: u64,
    device_id: u64,
    planes: PhantomData<&'v TextureView<'v>>,
}

impl<'v> ExternalTexture<'v> {
    /// 背後実装向けの組み立ての口。`planes` は借用の寿命を結び付けるためだけに受ける。検査はしない。
    #[doc(hidden)]
    pub fn __backend_new(
        planes: &[&'v TextureView<'v>],
        generation: u64,
        id: u64,
        device_id: u64,
    ) -> Self {
        let _ = planes;
        Self {
            generation,
            id,
            device_id,
            planes: PhantomData,
        }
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
}
