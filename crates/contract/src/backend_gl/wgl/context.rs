//! 非表示のウィンドウの device context に pixel format を設定し、最初の context を作って current にする流れ
//! （TASK-2601 のポインタ）。
//!
//! WGL と Win32 の関数は持たない。呼び出しは `ContextCalls` を通し、ハンドルは番地の整数として受け渡す。
//! ロックは持たない（context を複数のスレッドで共有する形は、ここには無い）。

#![forbid(unsafe_code)]

use std::marker::PhantomData;
use std::num::NonZeroUsize;

use fandhe_silicon_core::error::ContractError;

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

/// 最初の context。作ったスレッドで持ち、落とすと消す。
///
/// current はスレッドに属するので、この値はほかのスレッドへ渡せない。
pub(super) struct InitialContext<C: ContextCalls> {
    calls: C,
    context: NonZeroUsize,
    _thread: PhantomData<*const ()>,
}

impl<C: ContextCalls> Drop for InitialContext<C> {
    fn drop(&mut self) {
        // 先に外さない。後から current にした別の context まで外れる。消す対象がこのスレッドで current なら
        // `wglDeleteContext` が外してから消す（Microsoft の `wglDeleteContext` の頁）。返せる先が無いので、失敗は捨てる。
        let _ = self.calls.delete_context(self.context);
    }
}

/// `dc` に pixel format を設定し、context を作って、このスレッドで current にする。
///
/// 呼ぶ側は、戻り値より長く `dc` を生かす。このスレッドで current だった context は置き換わり、戻さない。
pub(super) fn create_initial_context<C: ContextCalls>(
    calls: C,
    dc: NonZeroUsize,
) -> Result<InitialContext<C>, ContractError> {
    set_up_pixel_format(&calls, dc)?;
    let context = calls
        .create_context(dc)
        .map_err(|cause| unavailable("unable to create initial OpenGL context", cause))?;
    if let Err(cause) = calls.make_current(dc, context) {
        let _ = calls.delete_context(context);
        return Err(unavailable(
            "unable to set initial OpenGL context as current",
            cause,
        ));
    }
    Ok(InitialContext {
        calls,
        context,
        _thread: PhantomData,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use super::*;

    const DC: NonZeroUsize = NonZeroUsize::new(0x10).unwrap();
    const CHOSEN: NonZeroUsize = NonZeroUsize::new(7).unwrap();
    const CONTEXT: NonZeroUsize = NonZeroUsize::new(0x20).unwrap();

    /// 失敗させる呼び出しの名前と、設定されている番号・読み取る記述を持つ模擬。
    struct Simulation {
        log: RefCell<Vec<&'static str>>,
        fails: &'static str,
        current: Cell<Option<NonZeroUsize>>,
        described: PixelFormatDescriptor,
        /// 作った context の数と、このスレッドで current の context。
        created: Cell<usize>,
        bound: Cell<Option<NonZeroUsize>>,
    }

    impl Simulation {
        fn new(fails: &'static str) -> Rc<Self> {
            Rc::new(Self {
                log: RefCell::default(),
                fails,
                current: Cell::new(None),
                described: requested_format(),
                created: Cell::new(0),
                bound: Cell::new(None),
            })
        }

        fn call(&self, name: &'static str) -> Result<(), String> {
            self.log.borrow_mut().push(name);
            match name == self.fails {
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
