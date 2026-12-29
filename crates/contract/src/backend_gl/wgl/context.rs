//! 非表示のウィンドウの device context に pixel format を設定し、最初の context を作って current にする流れ
//! （TASK-2601 のポインタ）。
//!
//! 最初の context は、拡張が在れば core の profile の context に作り直し、current から外して返す（TASK-2602 のポインタ）。
//! WGL と Win32 の関数は持たない。呼び出しは `ContextCalls` を通し、ハンドルは番地の整数として受け渡す。
//! ロックは持たない（context を複数のスレッドで共有する形は、ここには無い）。

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::marker::PhantomData;
use std::num::NonZeroUsize;
use std::ops::Deref;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance_flags::InstanceFlags;

use super::super::gl::{Capability, Current, HoldsCurrent};

thread_local! {
    /// このスレッドに `make_current` の値（`Binding`）が在るか。最初の context が current なことは数えない。
    static BOUND_HERE: Cell<bool> = const { Cell::new(false) };
}

/// `WGL_CONTEXT_MAJOR_VERSION_ARB`。
const CONTEXT_MAJOR_VERSION_ARB: i32 = 0x2091;
/// `WGL_CONTEXT_MINOR_VERSION_ARB`。
const CONTEXT_MINOR_VERSION_ARB: i32 = 0x2092;
/// `WGL_CONTEXT_FLAGS_ARB`。
const CONTEXT_FLAGS_ARB: i32 = 0x2094;
/// `WGL_CONTEXT_DEBUG_BIT_ARB`。
const CONTEXT_DEBUG_BIT_ARB: i32 = 0x0001;
/// `WGL_CONTEXT_ROBUST_ACCESS_BIT_ARB`。
const CONTEXT_ROBUST_ACCESS_BIT_ARB: i32 = 0x0004;
/// `WGL_CONTEXT_PROFILE_MASK_ARB`。
const CONTEXT_PROFILE_MASK_ARB: i32 = 0x9126;
/// `WGL_CONTEXT_CORE_PROFILE_BIT_ARB`。
const CONTEXT_CORE_PROFILE_BIT_ARB: i32 = 0x0001;
/// core の profile を指定できることを示す拡張の名前。
const PROFILE_EXTENSION: &str = "WGL_ARB_create_context_profile";
/// robust access を求められることを示す拡張の名前。
const ROBUSTNESS_EXTENSION: &str = "WGL_ARB_create_context_robustness";

/// sRGB の framebuffer を持つことを示す、WGL の拡張の名前。
const WGL_SRGB_EXTENSIONS: [&str; 2] = ["WGL_EXT_framebuffer_sRGB", "WGL_ARB_framebuffer_sRGB"];
/// 同じことを示す、GL の拡張の名前。
const GL_SRGB_EXTENSION: &str = "GL_ARB_framebuffer_sRGB";

const PFD_DOUBLEBUFFER: u32 = 0x0000_0001;
const PFD_DRAW_TO_WINDOW: u32 = 0x0000_0004;
const PFD_SUPPORT_OPENGL: u32 = 0x0000_0020;
const PFD_TYPE_RGBA: u8 = 0;
/// `ChoosePixelFormat` に渡す、色バッファ全体のビット数の希望の値（1 チャンネルの幅ではない）。
/// 選ばれる形式の色のビット数は、この値と同じとは限らない。
const COLOR_BITS: u8 = 8;

/// Win32 の `PIXELFORMATDESCRIPTOR`。欄の順と型は Win32 の宣言のとおり。
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PixelFormatDescriptor {
    pub(super) size: u16,
    pub(super) version: u16,
    pub(super) flags: u32,
    pub(super) pixel_type: u8,
    pub(super) color_bits: u8,
    pub(super) red_bits: u8,
    pub(super) red_shift: u8,
    pub(super) green_bits: u8,
    pub(super) green_shift: u8,
    pub(super) blue_bits: u8,
    pub(super) blue_shift: u8,
    pub(super) alpha_bits: u8,
    pub(super) alpha_shift: u8,
    pub(super) accum_bits: u8,
    pub(super) accum_red_bits: u8,
    pub(super) accum_green_bits: u8,
    pub(super) accum_blue_bits: u8,
    pub(super) accum_alpha_bits: u8,
    pub(super) depth_bits: u8,
    pub(super) stencil_bits: u8,
    pub(super) aux_buffers: u8,
    pub(super) layer_type: u8,
    pub(super) reserved: u8,
    pub(super) layer_mask: u32,
    pub(super) visible_mask: u32,
    pub(super) damage_mask: u32,
}

// OS が `size` の値のぶんだけ読み書きするので、大きさと位置がずれるとビルドを止める。
const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<PixelFormatDescriptor>() == 40);
    assert!(offset_of!(PixelFormatDescriptor, flags) == 4);
    assert!(offset_of!(PixelFormatDescriptor, pixel_type) == 8);
    assert!(offset_of!(PixelFormatDescriptor, alpha_bits) == 16);
    assert!(offset_of!(PixelFormatDescriptor, depth_bits) == 23);
    assert!(offset_of!(PixelFormatDescriptor, layer_mask) == 28);
    assert!(offset_of!(PixelFormatDescriptor, damage_mask) == 36);
};

/// `PixelFormatDescriptor` の大きさ。`size` の欄と、読み取りの呼び出しに渡す。
pub(super) const DESCRIPTOR_SIZE: u16 = 40;

/// 選ぶときに渡す記述。ウィンドウに描け、OpenGL を持ち、2 枚の buffer を持つ、8 ビットの色の RGBA。
fn requested_format() -> PixelFormatDescriptor {
    PixelFormatDescriptor {
        size: DESCRIPTOR_SIZE,
        version: 1,
        flags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
        pixel_type: PFD_TYPE_RGBA,
        color_bits: COLOR_BITS,
        ..PixelFormatDescriptor::default()
    }
}

/// context の流れが使う呼び出し。実装は、OS の値を番地の整数にして返し、失敗は下位の原因の文字列で返す。
pub(super) trait ContextCalls {
    fn choose_pixel_format(
        &self,
        dc: NonZeroUsize,
        request: &PixelFormatDescriptor,
    ) -> Result<NonZeroUsize, String>;

    /// いま設定されている番号。0 は、未設定か取得の失敗。
    fn pixel_format(&self, dc: NonZeroUsize) -> Result<NonZeroUsize, String>;

    fn set_pixel_format(
        &self,
        dc: NonZeroUsize,
        index: NonZeroUsize,
        request: &PixelFormatDescriptor,
    ) -> Result<(), String>;

    fn describe_pixel_format(
        &self,
        dc: NonZeroUsize,
        index: NonZeroUsize,
    ) -> Result<PixelFormatDescriptor, String>;

    fn create_context(&self, dc: NonZeroUsize) -> Result<NonZeroUsize, String>;

    fn make_current(&self, dc: NonZeroUsize, context: NonZeroUsize) -> Result<(), String>;

    fn delete_context(&self, context: NonZeroUsize) -> Result<(), String>;
}

fn unavailable(step: &str, cause: String) -> ContractError {
    ContractError::DeviceUnavailable(format!("{step}: {cause}"))
}

/// このスレッドに `Binding` が在れば、`step` の失敗を返す。
///
/// 作成は current の context を置き換えて外すので、`Binding` が在る間に
/// 進むと、その印を通す GL の呼び出しが、表を読み込んだ context の無い状態で行われる。
fn refuse_while_bound(step: &str) -> Result<(), ContractError> {
    match BOUND_HERE.get() {
        true => Err(unavailable(
            step,
            "another GL context is already current on this thread".into(),
        )),
        false => Ok(()),
    }
}

/// `dc` の pixel format を選び、現在のものと違うときだけ設定し、設定されたものを確かめる。
fn set_up_pixel_format(calls: &impl ContextCalls, dc: NonZeroUsize) -> Result<(), ContractError> {
    let request = requested_format();
    let chosen = calls
        .choose_pixel_format(dc, &request)
        .map_err(|cause| unavailable("unable to choose pixel format", cause))?;
    // 未設定のときの読み取りは失敗を返すので、失敗は「違う」として扱い、設定に進む。
    if calls.pixel_format(dc) != Ok(chosen) {
        calls
            .set_pixel_format(dc, chosen, &request)
            .map_err(|cause| unavailable("unable to set pixel format", cause))?;
    }
    let current = calls
        .pixel_format(dc)
        .map_err(|cause| unavailable("unable to get pixel format index", cause))?;
    let format = calls
        .describe_pixel_format(dc, current)
        .map_err(|cause| unavailable("unable to read pixel format", cause))?;
    if format.flags & PFD_SUPPORT_OPENGL == 0 || format.pixel_type != PFD_TYPE_RGBA {
        return Err(unavailable(
            "unsuitable pixel format",
            format!(
                "flags {:#x}, pixel type {}",
                format.flags, format.pixel_type
            ),
        ));
    }
    Ok(())
}

/// 作った context 1 つ。落とすと消す。
///
/// 消すだけで、先に外さない。後から current にした別の context まで外れる。消す対象がこのスレッドで current なら
/// `wglDeleteContext` が外してから消す（Microsoft の `wglDeleteContext` の頁）。
pub(super) struct OwnedContext<C: ContextCalls> {
    calls: C,
    context: NonZeroUsize,
}

impl<C: ContextCalls> Drop for OwnedContext<C> {
    fn drop(&mut self) {
        // 返せる先が無いので、失敗は捨てる。
        let _ = self.calls.delete_context(self.context);
    }
}

/// 最初の context。作ったスレッドで持ち、落とすと消す。
///
/// current はスレッドに属するので、この値はほかのスレッドへ渡せない。
pub(super) struct InitialContext<C: ContextCalls> {
    owned: OwnedContext<C>,
    _thread: PhantomData<*const ()>,
}

/// `dc` に pixel format を設定し、context を作って、このスレッドで current にする。
///
/// 呼ぶ側は、戻り値より長く `dc` を生かす。このスレッドで current だった context は置き換わり、戻さない。
pub(super) fn create_initial_context<C: ContextCalls>(
    calls: C,
    dc: NonZeroUsize,
) -> Result<InitialContext<C>, ContractError> {
    refuse_while_bound("unable to create initial OpenGL context")?;
    set_up_pixel_format(&calls, dc)?;
    let context = calls
        .create_context(dc)
        .map_err(|cause| unavailable("unable to create initial OpenGL context", cause))?;
    let owned = OwnedContext { calls, context };
    // 失敗したら `owned` が落ちて、context を消す。
    owned
        .calls
        .make_current(dc, context)
        .map_err(|cause| unavailable("unable to set initial OpenGL context as current", cause))?;
    Ok(InitialContext {
        owned,
        _thread: PhantomData,
    })
}

/// context が current の間に使う呼び出し。
pub(super) trait ExtensionCalls: ContextCalls {
    /// `dc` の WGL の拡張の名前を空白で区切った並び。読めなければ空。
    fn extensions(&self, dc: NonZeroUsize) -> String;

    /// `wglCreateContextAttribsARB` の番地を引けるか。
    fn creates_with_attributes(&self) -> bool;

    /// 属性の並び（名前と値の組の後に 0）で context を作る。ほかの context とは共有しない。
    fn create_context_with_attributes(
        &self,
        dc: NonZeroUsize,
        attributes: &[i32],
    ) -> Result<NonZeroUsize, String>;

    /// このスレッドの current の context を外す。
    fn release_current(&self) -> Result<(), String>;
}

/// 版 3.3 と core の profile を指定する属性の並び。`InstanceFlags::DEBUG` のときは debug の context を、`robust` の
/// ときは robust access を求める。
///
/// 版を指定しないと既定は 1.0 で、3.2 より前の版を求めた作成では profile の指定が無視される
/// （`WGL_ARB_create_context` の拡張の本文）。
fn core_attributes(flags: InstanceFlags, robust: bool) -> Vec<i32> {
    let mut attributes = vec![
        CONTEXT_MAJOR_VERSION_ARB,
        3,
        CONTEXT_MINOR_VERSION_ARB,
        3,
        CONTEXT_PROFILE_MASK_ARB,
        CONTEXT_CORE_PROFILE_BIT_ARB,
    ];
    // 同じ名前を 2 回並べると後の値だけが使われるので、旗は 1 つの値にまとめる。
    let mut bits = 0;
    if flags.contains(InstanceFlags::DEBUG) {
        bits |= CONTEXT_DEBUG_BIT_ARB;
    }
    if robust {
        bits |= CONTEXT_ROBUST_ACCESS_BIT_ARB;
    }
    if bits != 0 {
        attributes.extend([CONTEXT_FLAGS_ARB, bits]);
    }
    attributes.push(0);
    attributes
}

/// 使う context を決め、current の間に `load` を呼び、current から外して返す。
///
/// 拡張と関数の番地の両方が在れば core の profile の context を作り直し、最初の context を消す。
/// どれかが無ければ最初の context を使う。robust access は拡張が在れば求め、その作成が失敗すれば無しで 1 回だけ作り直す。
/// 作り直しで外すのは robust access の旗だけで、版・profile・debug の旗は最初の作成と同じ。debug の旗が原因の失敗は
/// 作り直しても残り、作成の失敗になる。使えたかは返さず、範囲外アクセスの守りとしては数えない。返す context は、どのスレッドでも current でない。
/// 呼ぶ側は、`initial` を作ったのと同じ `dc` を渡し、戻り値より長く生かす。`load` には、WGL の拡張の並びを渡す。
pub(super) fn settle_context<C: ExtensionCalls + Clone, T>(
    initial: InitialContext<C>,
    dc: NonZeroUsize,
    flags: InstanceFlags,
    load: impl FnOnce(&str) -> Result<T, ContractError>,
) -> Result<(OwnedContext<C>, T), ContractError> {
    let InitialContext { owned: first, .. } = initial;
    refuse_while_bound("unable to create OpenGL context")?;
    let calls = first.calls.clone();
    let listed = calls.extensions(dc);
    let lists = |wanted| listed.split_ascii_whitespace().any(|name| name == wanted);
    let profiles = lists(PROFILE_EXTENSION);
    let robust = lists(ROBUSTNESS_EXTENSION);
    let owned = if profiles && calls.creates_with_attributes() {
        let create =
            |robust| calls.create_context_with_attributes(dc, &core_attributes(flags, robust));
        // 失敗の番号は拡張の版で定まらないので、どの失敗でも、robust access 無しでは作り直す。
        let context = create(robust)
            .or_else(|cause| if robust { create(false) } else { Err(cause) })
            .map_err(|cause| unavailable("unable to create OpenGL context", cause))?;
        let second = OwnedContext { calls, context };
        second
            .calls
            .make_current(dc, context)
            .map_err(|cause| unavailable("unable to set OpenGL context as current", cause))?;
        drop(first);
        second
    } else {
        first
    };
    // `load` と外しの失敗では、`owned` が落ちて、current のままの context も外して消す。
    let loaded = load(&listed)?;
    owned
        .calls
        .release_current()
        .map_err(|cause| unavailable("unable to unset the current WGL context", cause))?;
    Ok((owned, loaded))
}

/// sRGB の framebuffer を持てば `FRAMEBUFFER_SRGB` を有効にして、持つかを返す。
///
/// `wgl_extensions` は `settle_context` が `load` に渡す並び。WGL の拡張に無ければ、GL の拡張の並びを読む。
/// デスクトップの GL は、有効にしないと書き込みの sRGB 変換をしない。
pub(super) fn enable_framebuffer_srgb(gl: &Current<'_>, wgl_extensions: &str) -> bool {
    let capable = wgl_extensions
        .split_ascii_whitespace()
        .any(|name| WGL_SRGB_EXTENSIONS.contains(&name))
        || gl
            .extensions()
            .is_some_and(|listed| listed.iter().any(|name| name == GL_SRGB_EXTENSION));
    if capable {
        gl.enable(Capability::FramebufferSrgb);
    }
    capable
}

/// 順番に並べて使う context と、current にする先の device context。
///
/// current にするのは `make_current` が返す値の間だけ。
pub(super) struct PooledContext<C: ContextCalls> {
    owned: OwnedContext<C>,
    dc: NonZeroUsize,
    /// 一度、current を外せなかったか。そのあとは current にしない。
    broken: Cell<bool>,
}

impl<C: ContextCalls> PooledContext<C> {
    /// どのスレッドでも current でない `owned` を受ける。呼ぶ側は、この値より長く `dc` を生かす。
    pub(super) fn new(owned: OwnedContext<C>, dc: NonZeroUsize) -> Self {
        Self {
            owned,
            dc,
            broken: Cell::new(false),
        }
    }
}

/// このスレッドで current にした context。落とすと外す。
///
/// current はスレッドに属するので、`G` の型に依らず、この値はほかのスレッドへ渡せない。
pub(super) struct Binding<G, C>(G, PhantomData<*const ()>)
where
    C: ExtensionCalls,
    G: Deref<Target = PooledContext<C>>;

/// `context` をこのスレッドで current にする。
///
/// このスレッドで別の context を current にしたままなら、呼び出しをせずに断る。
pub(super) fn make_current<G, C>(context: G) -> Result<Binding<G, C>, String>
where
    C: ExtensionCalls,
    G: Deref<Target = PooledContext<C>>,
{
    if BOUND_HERE.get() {
        return Err("another GL context is already current on this thread".into());
    }
    if context.broken.get() {
        return Err("the context was not released before and is not used again".into());
    }
    let owned = &context.owned;
    owned.calls.make_current(context.dc, owned.context)?;
    BOUND_HERE.set(true);
    Ok(Binding(context, PhantomData))
}

impl<G, C> Drop for Binding<G, C>
where
    C: ExtensionCalls,
    G: Deref<Target = PooledContext<C>>,
{
    fn drop(&mut self) {
        BOUND_HERE.set(false);
        if self.0.owned.calls.release_current().is_err() {
            self.0.broken.set(true);
        }
    }
}

impl<G, C> HoldsCurrent for Binding<G, C>
where
    C: ExtensionCalls,
    G: Deref<Target = PooledContext<C>>,
{
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;
    use crate::backend_gl::simulation::{Call, GlCall, NoContext};
    use crate::backend_gl::values::{GlValues, SAMPLE};

    const DC: NonZeroUsize = NonZeroUsize::new(0x10).unwrap();
    const CHOSEN: NonZeroUsize = NonZeroUsize::new(7).unwrap();
    const CONTEXT: NonZeroUsize = NonZeroUsize::new(0x20).unwrap();

    /// 失敗させる呼び出しの名前と、設定されている番号・読み取る記述を持つ模擬。
    struct Simulation {
        log: RefCell<Vec<&'static str>>,
        fails: Cell<&'static str>,
        current: Cell<Option<NonZeroUsize>>,
        described: PixelFormatDescriptor,
        /// 作った context の数と、このスレッドで current の context。
        created: Cell<usize>,
        bound: Cell<Option<NonZeroUsize>>,
        /// WGL の拡張の並びと、属性を受ける関数が在るか。
        extensions: &'static str,
        with_attributes: bool,
        /// 属性で作るときに受けた並び。
        attributes: RefCell<Vec<i32>>,
    }

    impl Simulation {
        fn new(fails: &'static str) -> Rc<Self> {
            Self::offering(fails, "WGL_ARB_create_context_profile", true)
        }

        fn offering(
            fails: &'static str,
            extensions: &'static str,
            with_attributes: bool,
        ) -> Rc<Self> {
            Rc::new(Self {
                log: RefCell::default(),
                fails: Cell::new(fails),
                current: Cell::new(None),
                described: requested_format(),
                created: Cell::new(0),
                bound: Cell::new(None),
                extensions,
                with_attributes,
                attributes: RefCell::default(),
            })
        }

        fn call(&self, name: &'static str) -> Result<(), String> {
            self.log.borrow_mut().push(name);
            match name == self.fails.get() {
                true => Err(format!("{name} failed")),
                false => Ok(()),
            }
        }
    }

    impl ContextCalls for Rc<Simulation> {
        fn choose_pixel_format(
            &self,
            _: NonZeroUsize,
            request: &PixelFormatDescriptor,
        ) -> Result<NonZeroUsize, String> {
            assert_eq!(*request, requested_format());
            self.call("choose").map(|()| CHOSEN)
        }

        fn pixel_format(&self, _: NonZeroUsize) -> Result<NonZeroUsize, String> {
            self.call("get")?;
            self.current.get().ok_or_else(|| "no format".into())
        }

        fn set_pixel_format(
            &self,
            _: NonZeroUsize,
            index: NonZeroUsize,
            _: &PixelFormatDescriptor,
        ) -> Result<(), String> {
            self.call("set")?;
            self.current.set(Some(index));
            Ok(())
        }

        fn describe_pixel_format(
            &self,
            _: NonZeroUsize,
            index: NonZeroUsize,
        ) -> Result<PixelFormatDescriptor, String> {
            assert_eq!(Some(index), self.current.get());
            self.call("describe").map(|()| self.described)
        }

        fn create_context(&self, _: NonZeroUsize) -> Result<NonZeroUsize, String> {
            self.call("create")?;
            let context = CONTEXT.saturating_add(self.created.get());
            self.created.set(self.created.get() + 1);
            Ok(context)
        }

        fn make_current(&self, _: NonZeroUsize, context: NonZeroUsize) -> Result<(), String> {
            self.call("current")?;
            self.bound.set(Some(context));
            Ok(())
        }

        /// OS のとおり、消す対象が current なら外してから消す。
        fn delete_context(&self, context: NonZeroUsize) -> Result<(), String> {
            self.call("delete")?;
            if self.bound.get() == Some(context) {
                self.bound.set(None);
            }
            Ok(())
        }
    }

    impl ExtensionCalls for Rc<Simulation> {
        fn extensions(&self, _: NonZeroUsize) -> String {
            assert!(self.bound.get().is_some(), "no context is current");
            self.extensions.into()
        }

        fn creates_with_attributes(&self) -> bool {
            self.with_attributes
        }

        fn create_context_with_attributes(
            &self,
            _: NonZeroUsize,
            attributes: &[i32],
        ) -> Result<NonZeroUsize, String> {
            self.call("attributes")?;
            *self.attributes.borrow_mut() = attributes.to_vec();
            // robust access の旗を受けない実装の模擬。
            let robust = attributes
                .windows(2)
                .any(|pair| pair[0] == 0x2094 && pair[1] & 4 != 0);
            if robust && self.fails.get() == "robust" {
                return Err("robust failed".into());
            }
            let context = CONTEXT.saturating_add(self.created.get());
            self.created.set(self.created.get() + 1);
            Ok(context)
        }

        fn release_current(&self) -> Result<(), String> {
            self.call("release")?;
            self.bound.set(None);
            Ok(())
        }
    }

    /// 最初の context を作ってから、呼び出しの記録を空にする。
    fn initial(simulation: &Rc<Simulation>) -> InitialContext<Rc<Simulation>> {
        let context = create_initial_context(Rc::clone(simulation), DC).unwrap();
        simulation.log.take();
        context
    }

    fn settle(
        simulation: &Rc<Simulation>,
        flags: InstanceFlags,
    ) -> Result<OwnedContext<Rc<Simulation>>, ContractError> {
        settle_context(initial(simulation), DC, flags, |_| {
            simulation
                .call("load")
                .map_err(ContractError::DeviceUnavailable)
        })
        .map(|(owned, ())| owned)
    }

    // GL-36
    // GL-41
    #[test]
    fn a_core_context_replaces_the_initial_one_and_is_released() {
        for (flags, attributes) in [
            (
                InstanceFlags::empty(),
                vec![0x2091, 3, 0x2092, 3, 0x9126, 1, 0],
            ),
            (
                InstanceFlags::DEBUG,
                vec![0x2091, 3, 0x2092, 3, 0x9126, 1, 0x2094, 1, 0],
            ),
        ] {
            let simulation = Simulation::new("");
            let owned = settle(&simulation, flags).unwrap();
            assert_eq!(*simulation.attributes.borrow(), attributes, "{flags:?}");
            assert_eq!(
                simulation.log.take(),
                ["attributes", "current", "delete", "load", "release"]
            );
            assert_eq!(owned.context, CONTEXT.saturating_add(1));
            assert_eq!(simulation.bound.get(), None);
            drop(owned);
            assert_eq!(simulation.log.take(), ["delete"]);
        }
    }

    #[test]
    fn robust_access_is_asked_for_only_when_the_extension_is_listed() {
        const BOTH: &str = "WGL_ARB_create_context_profile WGL_ARB_create_context_robustness";
        for (extensions, flags, attributes) in [
            (
                BOTH,
                InstanceFlags::empty(),
                vec![0x2091, 3, 0x2092, 3, 0x9126, 1, 0x2094, 4, 0],
            ),
            (
                BOTH,
                InstanceFlags::DEBUG,
                vec![0x2091, 3, 0x2092, 3, 0x9126, 1, 0x2094, 5, 0],
            ),
            (
                "WGL_ARB_create_context_profile WGL_ARB_create_context_robustness_x",
                InstanceFlags::empty(),
                vec![0x2091, 3, 0x2092, 3, 0x9126, 1, 0],
            ),
        ] {
            let simulation = Simulation::offering("", extensions, true);
            settle(&simulation, flags).unwrap();
            assert_eq!(*simulation.attributes.borrow(), attributes, "{extensions}");
        }
    }

    #[test]
    fn a_context_refused_with_robust_access_is_created_without_it() {
        const BOTH: &str = "WGL_ARB_create_context_profile WGL_ARB_create_context_robustness";
        let simulation = Simulation::offering("robust", BOTH, true);
        let owned = settle(&simulation, InstanceFlags::DEBUG).unwrap();
        assert_eq!(
            *simulation.attributes.borrow(),
            [0x2091, 3, 0x2092, 3, 0x9126, 1, 0x2094, 1, 0]
        );
        assert_eq!(
            simulation.log.take(),
            [
                "attributes",
                "attributes",
                "current",
                "delete",
                "load",
                "release"
            ]
        );
        drop(owned);

        // 作り直しは 1 回だけで、それも失敗すれば最初の context を消して返す。
        let simulation = Simulation::offering("", BOTH, true);
        let initial = initial(&simulation);
        simulation.fails.set("attributes");
        let failure = settle_context(initial, DC, InstanceFlags::empty(), |_| Ok(()))
            .map(drop)
            .unwrap_err();
        assert!(
            failure
                .to_string()
                .contains("unable to create OpenGL context"),
            "{failure}"
        );
        assert_eq!(
            simulation.log.take(),
            ["attributes", "attributes", "delete"]
        );
    }

    #[test]
    fn no_context_is_created_while_one_is_bound_on_the_thread() {
        let pooled = Simulation::new("");
        let owned = settle(&pooled, InstanceFlags::empty()).unwrap();
        let pooled_context = PooledContext::new(owned, DC);
        let simulation = Simulation::new("");
        let started = initial(&simulation);
        let binding = make_current(&pooled_context).map_err(drop).unwrap();

        let second = Simulation::new("");
        let failure = create_initial_context(Rc::clone(&second), DC)
            .map(drop)
            .unwrap_err();
        assert!(failure.to_string().contains("already current"), "{failure}");
        assert!(second.log.take().is_empty());

        // 最初の context を作った後で current にされたときは、作り直さずに、最初の context を消す。
        let failure = settle_context(started, DC, InstanceFlags::empty(), |_| Ok(()))
            .map(drop)
            .unwrap_err();
        assert!(failure.to_string().contains("already current"), "{failure}");
        assert_eq!(simulation.log.take(), ["delete"]);
        drop(binding);
        assert!(create_initial_context(second, DC).is_ok());
    }

    // GL-38
    #[test]
    fn framebuffer_srgb_is_enabled_when_any_of_the_extensions_is_listed() {
        for (wgl, gl, capable) in [
            ("WGL_EXT_framebuffer_sRGB", &[][..], true),
            ("a WGL_ARB_framebuffer_sRGB b", &[][..], true),
            ("", &["GL_ARB_framebuffer_sRGB"][..], true),
            (
                "WGL_EXT_framebuffer_sRGB_x GL_ARB_framebuffer_sRGB",
                &["GL_ARB_framebuffer_sRGB_x", "WGL_EXT_framebuffer_sRGB"][..],
                false,
            ),
        ] {
            let values = GlValues {
                extensions: gl,
                ..SAMPLE.gl
            };
            let simulation = crate::backend_gl::simulation::Simulation::new();
            let current = Current::simulated(&simulation, &values, Box::new(NoContext));
            assert_eq!(enable_framebuffer_srgb(&current, wgl), capable, "{wgl}");
            let enabled: Vec<_> = simulation
                .log()
                .into_iter()
                .filter(|logged| logged.call == Call::Gl(GlCall::Enable))
                .map(|logged| logged.args)
                .collect();
            let expected: &[&str] = if capable { &["0x8DB9"] } else { &[] };
            assert_eq!(enabled, expected, "{wgl}");
        }
    }

    #[test]
    fn the_listed_extensions_reach_the_load_while_the_context_is_current() {
        let simulation = Simulation::new("");
        let started = initial(&simulation);
        let (_owned, listed) = settle_context(started, DC, InstanceFlags::empty(), |listed| {
            assert!(simulation.bound.get().is_some());
            Ok(listed.to_owned())
        })
        .map_err(drop)
        .unwrap();
        assert_eq!(listed, "WGL_ARB_create_context_profile");
        assert_eq!(simulation.bound.get(), None);
    }

    // GL-37
    #[test]
    fn the_initial_context_is_kept_without_the_extension_or_the_function() {
        for (extensions, with_attributes) in [
            ("", true),
            ("WGL_ARB_create_context_profile_x", true),
            ("WGL_ARB_create_context_profile", false),
        ] {
            let simulation = Simulation::offering("", extensions, with_attributes);
            let owned = settle(&simulation, InstanceFlags::DEBUG).unwrap();
            assert_eq!(simulation.log.take(), ["load", "release"], "{extensions}");
            assert_eq!(owned.context, CONTEXT);
        }
    }

    // GL-36
    // GL-41
    #[test]
    fn a_failure_while_settling_deletes_every_context() {
        for (fails, step, calls) in [
            (
                "attributes",
                "unable to create OpenGL context",
                &["attributes", "delete"][..],
            ),
            (
                "load",
                "load failed",
                &["attributes", "current", "delete", "load", "delete"],
            ),
            (
                "release",
                "unable to unset the current WGL context",
                &[
                    "attributes",
                    "current",
                    "delete",
                    "load",
                    "release",
                    "delete",
                ],
            ),
        ] {
            let simulation = Simulation::new("");
            let initial = initial(&simulation);
            // 最初の context を作った後の呼び出しから失敗させる。
            simulation.fails.set(fails);
            let failure = settle_context(initial, DC, InstanceFlags::empty(), |_| {
                simulation
                    .call("load")
                    .map_err(ContractError::DeviceUnavailable)
            })
            .map(drop)
            .unwrap_err();
            assert!(failure.to_string().contains(step), "{failure}");
            assert_eq!(simulation.log.take(), calls, "{fails}");
        }
    }

    /// 外し終えた context を、順番に並べて使う値にする。
    fn pooled(simulation: &Rc<Simulation>) -> PooledContext<Rc<Simulation>> {
        let owned = settle(simulation, InstanceFlags::empty()).unwrap();
        simulation.log.take();
        PooledContext::new(owned, DC)
    }

    // GL-39
    #[test]
    fn a_pooled_context_is_current_only_while_it_is_bound() {
        let simulation = Simulation::new("");
        let context = pooled(&simulation);
        for _ in 0..2 {
            let binding = make_current(&context).unwrap();
            assert_eq!(simulation.log.take(), ["current"]);
            assert!(simulation.bound.get().is_some());
            drop(binding);
            assert_eq!(simulation.log.take(), ["release"]);
            assert_eq!(simulation.bound.get(), None);
        }
    }

    #[test]
    fn a_second_context_is_not_made_current_over_the_first() {
        let simulation = Simulation::new("");
        let (first, second) = (pooled(&simulation), pooled(&simulation));
        let binding = make_current(&first).unwrap();
        simulation.log.take();
        assert!(make_current(&second).is_err());
        assert!(simulation.log.take().is_empty());
        drop(binding);
        drop(make_current(&second).unwrap());
    }

    #[test]
    fn a_context_that_is_not_made_current_or_released_is_reported() {
        let simulation = Simulation::new("");
        let context = pooled(&simulation);
        simulation.fails.set("current");
        assert!(make_current(&context).is_err());
        simulation.fails.set("release");
        drop(make_current(&context).unwrap());
        simulation.fails.set("");
        simulation.log.take();
        // 外せなかった context は、以後 current にしない。
        assert!(make_current(&context).is_err());
        assert!(simulation.log.take().is_empty());
    }

    // GL-36
    #[test]
    fn a_core_context_that_cannot_be_made_current_is_deleted_with_the_initial_one() {
        let simulation = Simulation::new("");
        let initial = initial(&simulation);
        simulation.fails.set("current");
        let failure = settle_context(initial, DC, InstanceFlags::empty(), |_| Ok(()))
            .map(drop)
            .unwrap_err();
        let text = failure.to_string();
        assert!(
            text.contains("unable to set OpenGL context as current"),
            "{text}"
        );
        assert_eq!(
            simulation.log.take(),
            ["attributes", "current", "delete", "delete"]
        );
    }

    fn failure(simulation: &Rc<Simulation>) -> String {
        let failure = create_initial_context(Rc::clone(simulation), DC)
            .map(drop)
            .unwrap_err();
        let ContractError::DeviceUnavailable(text) = failure else {
            panic!("{failure:?}");
        };
        text
    }

    // GL-34
    // GL-35
    #[test]
    fn the_context_is_made_current_and_deleted_when_dropped() {
        let simulation = Simulation::new("");
        let context = create_initial_context(Rc::clone(&simulation), DC).unwrap();
        assert_eq!(
            simulation.log.take(),
            [
                "choose", "get", "set", "get", "describe", "create", "current"
            ]
        );
        assert_eq!(simulation.bound.get(), Some(CONTEXT));
        drop(context);
        assert_eq!(simulation.log.take(), ["delete"]);
        assert_eq!(simulation.bound.get(), None);
    }

    #[test]
    fn dropping_an_earlier_context_leaves_the_later_one_current() {
        let simulation = Simulation::new("");
        let earlier = create_initial_context(Rc::clone(&simulation), DC).unwrap();
        let later = create_initial_context(Rc::clone(&simulation), DC).unwrap();
        let bound = simulation.bound.get();
        assert_eq!(bound, Some(CONTEXT.saturating_add(1)));
        simulation.log.take();
        drop(earlier);
        assert_eq!(simulation.log.take(), ["delete"]);
        assert_eq!(simulation.bound.get(), bound);
        drop(later);
        assert_eq!(simulation.bound.get(), None);
    }

    // GL-34
    #[test]
    fn the_format_is_not_set_again_when_it_is_already_current() {
        let simulation = Simulation::new("");
        simulation.current.set(Some(CHOSEN));
        drop(create_initial_context(Rc::clone(&simulation), DC).unwrap());
        assert!(!simulation.log.borrow().contains(&"set"));
    }

    // GL-34
    // GL-35
    #[test]
    fn each_failing_call_is_reported_under_its_step() {
        for (call, step, after) in [
            ("choose", "unable to choose pixel format", &[][..]),
            ("set", "unable to set pixel format", &[]),
            ("get", "unable to get pixel format index", &[]),
            ("describe", "unable to read pixel format", &[]),
            ("create", "unable to create initial OpenGL context", &[]),
            (
                "current",
                "unable to set initial OpenGL context as current",
                &["delete"],
            ),
        ] {
            let simulation = Simulation::new(call);
            let text = failure(&simulation);
            assert!(text.starts_with(step), "{call}: {text}");
            let log = simulation.log.take();
            let at = log.iter().rposition(|name| *name == call).unwrap();
            assert_eq!(&log[at + 1..], after, "{call}");
        }
    }

    // GL-34
    #[test]
    fn a_format_without_opengl_or_rgba_is_refused() {
        let without_opengl = PixelFormatDescriptor {
            flags: PFD_DRAW_TO_WINDOW | PFD_DOUBLEBUFFER,
            ..requested_format()
        };
        let color_index = PixelFormatDescriptor {
            pixel_type: 1,
            ..requested_format()
        };
        for described in [without_opengl, color_index] {
            let mut simulation = Simulation::new("");
            Rc::get_mut(&mut simulation).unwrap().described = described;
            let text = failure(&simulation);
            assert!(text.starts_with("unsuitable pixel format"), "{text}");
            assert!(!simulation.log.borrow().contains(&"create"));
        }
    }
}
