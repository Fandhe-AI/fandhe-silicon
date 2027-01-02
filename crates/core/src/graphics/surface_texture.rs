//! 表示先から取得したテクスチャの型と、その device の照らし（TASK-654）。
//!
//! `graphics` モジュールから再公開される（公開のパスは `fandhe_silicon_core::graphics::…`）。
//! 値は背後実装が作る。背後実装の API は呼ばない。

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::ContractError;

/// 表示先から取得した 1 つのテクスチャを指す、所有の値。
///
/// [`RenderTargetHandle`](crate::render_target::RenderTargetHandle) とは別の型。欄（世代・表示先の枠の識別子・
/// 取得の番号・device の識別子・落ちたことの印）は非公開で、ネイティブの画像は持たない。`Debug` は欄を出さない。
/// `__backend_*` は背後実装だけが使う口。`__backend_new` は safe で、誰でも値を作れる。
///
/// 値を落とすと、値が持つ印が立つ。落とすときは印を書くだけで、待たず、下位の API を呼ばない。背後実装は
/// `__backend_dropped_flag` で印の写しを持ち、値が落ちたことを読む。
///
/// ```
/// use std::sync::atomic::Ordering;
/// use fandhe_silicon_core::graphics::SurfaceTexture;
/// let t = SurfaceTexture::__backend_new(5, 3, 7, 1);
/// let dropped = t.__backend_dropped_flag();
/// assert!(!dropped.load(Ordering::Acquire));
/// drop(t);
/// assert!(dropped.load(Ordering::Acquire));
/// ```
///
/// 複製できない。
///
/// ```compile_fail,E0599
/// use fandhe_silicon_core::graphics::SurfaceTexture;
/// let t = SurfaceTexture::__backend_new(5, 3, 7, 1);
/// let _ = t.clone();
/// ```
///
/// 描画先の handle を受ける所には渡せない。
///
/// ```compile_fail,E0308
/// use fandhe_silicon_core::graphics::SurfaceTexture;
/// use fandhe_silicon_core::render_target::RenderTargetHandle;
/// fn takes_target(_: &RenderTargetHandle) {}
/// takes_target(&SurfaceTexture::__backend_new(5, 3, 7, 1));
/// ```
///
/// 描画先の handle に変える口は無い。
///
/// ```compile_fail,E0277
/// use fandhe_silicon_core::graphics::SurfaceTexture;
/// use fandhe_silicon_core::render_target::RenderTargetHandle;
/// let t = SurfaceTexture::__backend_new(5, 3, 7, 1);
/// let _: RenderTargetHandle = t.into();
/// ```
///
/// 構造体式は拒まれる。
///
/// ```compile_fail,E0451
/// use fandhe_silicon_core::graphics::SurfaceTexture;
/// let _ = SurfaceTexture {
///     generation: 5,
///     surface_id: 3,
///     acquisition: 7,
///     device_id: 1,
///     dropped: Default::default(),
/// };
/// ```
pub struct SurfaceTexture {
    generation: u64,
    surface_id: u64,
    acquisition: u64,
    device_id: u64,
    dropped: Arc<AtomicBool>,
}

impl SurfaceTexture {
    /// 背後実装向けの組み立ての口。検査はしない。印は立っていない状態で新しく作る。
    #[doc(hidden)]
    pub fn __backend_new(
        generation: u64,
        surface_id: u64,
        acquisition: u64,
        device_id: u64,
    ) -> Self {
        Self {
            generation,
            surface_id,
            acquisition,
            device_id,
            dropped: Arc::new(AtomicBool::new(false)),
        }
    }

    /// 背後実装向けの読み出しの口（世代）。
    #[doc(hidden)]
    pub fn __backend_generation(&self) -> u64 {
        self.generation
    }

    /// 背後実装向けの読み出しの口（表示先の枠の識別子）。
    #[doc(hidden)]
    pub fn __backend_surface_id(&self) -> u64 {
        self.surface_id
    }

    /// 背後実装向けの読み出しの口（取得の番号）。
    #[doc(hidden)]
    pub fn __backend_acquisition(&self) -> u64 {
        self.acquisition
    }

    /// 背後実装向けの読み出しの口（所属する device の識別子）。
    #[doc(hidden)]
    pub fn __backend_device_id(&self) -> u64 {
        self.device_id
    }

    /// 背後実装向けの読み出しの口（落ちたことの印の写し）。値が落ちると `true` になる。読む側は `Acquire` で読む。
    #[doc(hidden)]
    pub fn __backend_dropped_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.dropped)
    }
}

impl fmt::Debug for SurfaceTexture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SurfaceTexture").finish_non_exhaustive()
    }
}

impl Drop for SurfaceTexture {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Release);
    }
}

/// 取得したテクスチャが自 device のものかを照らす純粋関数。
///
/// 入力は照らす値・自 device の識別子・呼んだ時点の世代・ロストの有無。次の順で判定する。
///
/// 1. `lost` が真なら `Err(ContractError::DeviceLost { generation })`（渡した `generation` をそのまま載せる）
/// 2. 値の device の識別子が `device_id` と違えば `Err(ContractError::DeviceMismatch)`
/// 3. それ以外は `Ok(())`
///
/// 値の世代・表示先の枠の識別子・取得の番号は見ない。表に在るかは、表を持つ背後実装が照らす。
///
/// ```
/// use fandhe_silicon_core::error::ContractError;
/// use fandhe_silicon_core::graphics::{SurfaceTexture, check_surface_texture_device};
///
/// let t = SurfaceTexture::__backend_new(5, 3, 7, 1);
/// assert_eq!(check_surface_texture_device(&t, 1, 9, false), Ok(()));
/// assert_eq!(
///     check_surface_texture_device(&t, 2, 9, false),
///     Err(ContractError::DeviceMismatch)
/// );
/// // ロストが識別子の違いより先
/// assert_eq!(
///     check_surface_texture_device(&t, 2, 9, true),
///     Err(ContractError::DeviceLost { generation: 9 })
/// );
/// ```
pub fn check_surface_texture_device(
    texture: &SurfaceTexture,
    device_id: u64,
    generation: u64,
    lost: bool,
) -> Result<(), ContractError> {
    if lost {
        return Err(ContractError::DeviceLost { generation });
    }
    if texture.device_id != device_id {
        return Err(ContractError::DeviceMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture() -> SurfaceTexture {
        SurfaceTexture::__backend_new(5, 3, 7, 1)
    }

    #[test]
    fn surface_texture_returns_the_given_values() {
        let t = texture();
        assert_eq!(t.__backend_generation(), 5);
        assert_eq!(t.__backend_surface_id(), 3);
        assert_eq!(t.__backend_acquisition(), 7);
        assert_eq!(t.__backend_device_id(), 1);
    }

    #[test]
    fn surface_texture_sets_the_flag_only_when_dropped() {
        let t = texture();
        let flag = t.__backend_dropped_flag();
        let other = texture().__backend_dropped_flag();
        let moved = t;
        assert!(!flag.load(Ordering::Acquire));
        assert!(!Arc::ptr_eq(&flag, &other));
        drop(moved);
        assert!(flag.load(Ordering::Acquire));
    }

    #[test]
    fn surface_texture_debug_hides_the_fields() {
        assert_eq!(format!("{:?}", texture()), "SurfaceTexture { .. }");
    }

    #[test]
    fn surface_texture_is_send_and_sync() {
        fn check<T: Send + Sync>() {}
        check::<SurfaceTexture>();
    }

    /// ロスト、別の device の順に照らす。世代・枠の識別子・取得の番号は結果を変えない。
    #[test]
    fn surface_texture_device_check_order_and_values() {
        for t in [
            SurfaceTexture::__backend_new(0, 0, 0, 1),
            SurfaceTexture::__backend_new(u64::MAX, u64::MAX, u64::MAX, 1),
        ] {
            for (device_id, lost, expected) in [
                (1, false, Ok(())),
                (2, false, Err(ContractError::DeviceMismatch)),
                (1, true, Err(ContractError::DeviceLost { generation: 9 })),
                (2, true, Err(ContractError::DeviceLost { generation: 9 })),
            ] {
                assert_eq!(
                    check_surface_texture_device(&t, device_id, 9, lost),
                    expected,
                    "{device_id} {lost}"
                );
            }
        }
    }
}
