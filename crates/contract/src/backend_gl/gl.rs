//! GL の背後実装の、EGL と WGL の両方の側で使う子モジュール。
//!
//! GL の関数の表（`Functions`）と、GL を呼べる間だけ在る印（`Current`）を持つ。GL の関数は `Current` を通してだけ呼べる。
//! 印は、context を current にした側（`egl`・`wgl`）が `unsafe` で作る。

#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::ffi::{CStr, CString, c_char};

#[cfg(test)]
use super::simulation::{Call, GlCall, Simulation};
#[cfg(test)]
use super::values::GlValues;

/// `glGetString`。
type GetString = unsafe extern "system" fn(name: u32) -> *const u8;
/// `glGetStringi`。
type GetStringi = unsafe extern "system" fn(name: u32, index: u32) -> *const u8;
/// `glGetIntegerv`。
type GetIntegerv = unsafe extern "system" fn(name: u32, data: *mut i32);

const GL_EXTENSIONS: u32 = 0x1F03;

/// 文字列の問い合わせの名前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum StringName {
    /// `GL_VENDOR`。
    Vendor = 0x1F00,
    /// `GL_RENDERER`。
    Renderer = 0x1F01,
    /// `GL_VERSION`。
    Version = 0x1F02,
    /// `GL_SHADING_LANGUAGE_VERSION`。
    ShadingLanguageVersion = 0x8B8C,
    /// `UNMASKED_VENDOR_WEBGL`。拡張 `WEBGL_debug_renderer_info` があるときだけ在る。
    UnmaskedVendor = 0x9245,
    /// `UNMASKED_RENDERER_WEBGL`。拡張 `WEBGL_debug_renderer_info` があるときだけ在る。
    UnmaskedRenderer = 0x9246,
}

/// 整数の問い合わせの名前。値を 1 つだけ書く名前に限る（2 つ以上書く名前を足すと、`Current::integer` が範囲の外へ書かせる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IntegerName(u32);

impl IntegerName {
    /// `GL_MAX_TEXTURE_SIZE`。
    pub(super) const MAX_TEXTURE_SIZE: Self = Self(0x0D33);
    /// `GL_NUM_EXTENSIONS`。
    pub(super) const NUM_EXTENSIONS: Self = Self(0x821D);
    /// `GL_CONTEXT_PROFILE_MASK`。GL 3.2 以上のデスクトップの context にだけ在る。
    pub(super) const CONTEXT_PROFILE_MASK: Self = Self(0x9126);
    /// `GL_MAX_SHADER_STORAGE_BLOCK_SIZE`。
    pub(super) const MAX_SHADER_STORAGE_BLOCK_SIZE: Self = Self(0x90DE);
}

/// 番号を 16 進の 4 桁で書く。
impl std::fmt::Display for IntegerName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#06X}", self.0)
    }
}

/// ドライバーが返した関数ポインタの組。名前は GL の関数と同じ。
#[derive(Debug, Clone, Copy)]
pub(super) struct FunctionPointers {
    /// `glGetString`。
    pub(super) get_string: GetString,
    /// `glGetStringi`。
    pub(super) get_stringi: GetStringi,
    /// `glGetIntegerv`。
    pub(super) get_integerv: GetIntegerv,
}

/// 呼べることが保証された GL の関数の表。呼ぶには `Current` が要る。
#[derive(Debug)]
pub(super) struct Functions(FunctionPointers);

impl Functions {
    /// 関数ポインタの組から表を作る。
    ///
    /// # Safety
    ///
    /// どのポインタも、欄の名前の GL の関数（GL 3.0 または GLES 3.0 以上）を指し、この値が在る間は読み込まれたままであること。
    pub(super) unsafe fn new(pointers: FunctionPointers) -> Self {
        Self(pointers)
    }
}

/// context を current に保つ値。drop で、context を current から外し、その後で排他を放す。
pub(super) trait HoldsCurrent {}

/// 呼び出しの行き先。
enum Calls<'c> {
    /// ドライバーの関数。
    Driver(&'c Functions),
    /// 模擬。関数ポインタを持たない。
    #[cfg(test)]
    Simulated {
        simulation: &'c Simulation,
        values: &'c GlValues,
    },
}

/// このスレッドで context が current であることの印。在る間だけ GL を呼べる。
///
/// 中の `HoldsCurrent` が `Send` でも `Sync` でもないので、印もほかのスレッドへ渡せない。
pub(super) struct Current<'c> {
    calls: Calls<'c>,
    _held: Box<dyn HoldsCurrent + 'c>,
}

impl<'c> Current<'c> {
    /// 印を作る。context を current にした側が、その直後に呼ぶ。
    ///
    /// # Safety
    ///
    /// - `functions` の関数を返した context が、このスレッドで current であること。
    /// - `held` が在る間、その context はこのスレッドで current のままで、ほかのスレッドでは current にならないこと。
    pub(super) unsafe fn new(functions: &'c Functions, held: Box<dyn HoldsCurrent + 'c>) -> Self {
        Self {
            calls: Calls::Driver(functions),
            _held: held,
        }
    }

    /// 模擬の印を作る。表の値を返し、ドライバーの関数には届かない。
    #[cfg(test)]
    pub(super) fn simulated(
        simulation: &'c Simulation,
        values: &'c GlValues,
        held: Box<dyn HoldsCurrent + 'c>,
    ) -> Self {
        Self {
            calls: Calls::Simulated { simulation, values },
            _held: held,
        }
    }

    /// 文字列を読む。ドライバーが null を返したときは `None`。UTF-8 でない並びは置き換える。
    pub(super) fn string(&self, name: StringName) -> Option<String> {
        self.raw_string(name).map(replaced)
    }

    /// 文字列を、ドライバーが返したバイトのまま読む。null は `None`。
    pub(super) fn raw_string(&self, name: StringName) -> Option<CString> {
        match &self.calls {
            Calls::Driver(functions) => {
                // SAFETY: context は current（`Current::new` の条件）。`name` は番号だけで、`glGetString` は受けない番号に null を返す。
                let text = unsafe { (functions.0.get_string)(name as u32) };
                // SAFETY: `text` は `glGetString` が返した値で、null か、context が在る間は変わらない NUL 終端の文字列。
                unsafe { copy_text(text) }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, values } => simulation
                .call_with(Call::Gl(GlCall::GetString), format!("{name:?}"), || {
                    let text = values.string(name)?;
                    Some(CString::new(text).expect("simulated text has no NUL"))
                })
                .unwrap_or(None),
        }
    }

    /// 整数を 1 つ読む。ドライバーが値を書かなかったときは 0。
    pub(super) fn integer(&self, name: IntegerName) -> i32 {
        match &self.calls {
            Calls::Driver(functions) => {
                let mut value = 0;
                // SAFETY: context は current（`Current::new` の条件）。`IntegerName` は値を 1 つだけ書く名前に限られ、
                // `value` は呼び出しの間だけ書かれる 1 つの `i32`。
                unsafe { (functions.0.get_integerv)(name.0, &raw mut value) };
                value
            }
            #[cfg(test)]
            Calls::Simulated { simulation, values } => simulation
                .call_with(Call::Gl(GlCall::GetIntegerv), name.to_string(), || {
                    values.integer(name)
                })
                .unwrap_or(0),
        }
    }

    /// 拡張の名前を、ドライバーの順で全部読む。1 つでも null なら `None`。
    pub(super) fn extensions(&self) -> Option<Vec<String>> {
        let count = u32::try_from(self.integer(IntegerName::NUM_EXTENSIONS)).ok()?;
        (0..count).map(|index| self.extension(index)).collect()
    }

    /// `index` 番目の拡張の名前。
    fn extension(&self, index: u32) -> Option<String> {
        match &self.calls {
            Calls::Driver(functions) => {
                // SAFETY: context は current（`Current::new` の条件）。`GL_EXTENSIONS` は `glGetStringi` が受ける名前で、
                // 範囲の外の `index` には null が返る。
                let text = unsafe { (functions.0.get_stringi)(GL_EXTENSIONS, index) };
                // SAFETY: `text` は `glGetStringi` が返した値で、null か、context が在る間は変わらない NUL 終端の文字列。
                unsafe { copy_text(text) }.map(replaced)
            }
            #[cfg(test)]
            Calls::Simulated { simulation, values } => simulation
                .call_with(Call::Gl(GlCall::GetStringi), index.to_string(), || {
                    values.extension(index).map(String::from)
                })
                .unwrap_or(None),
        }
    }
}

/// ドライバーの文字列を写す。null は `None`。
///
/// # Safety
///
/// `text` は null か、この呼び出しの間は変わらない NUL 終端の文字列を指すこと。
unsafe fn copy_text(text: *const u8) -> Option<CString> {
    if text.is_null() {
        return None;
    }
    // SAFETY: null でなく、呼び出し側が NUL 終端と、呼び出しの間は変わらないことを保証している。
    let text = unsafe { CStr::from_ptr(text.cast::<c_char>()) };
    Some(text.to_owned())
}

/// UTF-8 でない並びを置き換えの文字にする。
fn replaced(text: CString) -> String {
    text.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::super::simulation::{Failure, When};
    use super::super::values::SAMPLE;
    use super::*;

    /// 何も保たない値。ここの関数は context を使わない。
    struct Nothing;
    impl HoldsCurrent for Nothing {}

    /// drop の順を記録する値。
    struct Release<'a>(&'a RefCell<Vec<&'static str>>);
    impl HoldsCurrent for Release<'_> {}
    impl Drop for Release<'_> {
        fn drop(&mut self) {
            self.0.borrow_mut().push("released");
        }
    }

    thread_local! {
        /// `integer_of` が書く値。`None` は書かない。
        static INTEGER: Cell<Option<i32>> = const { Cell::new(None) };
    }

    extern "system" fn string_of(name: u32) -> *const u8 {
        match name {
            0x1F00 => c"vendor".as_ptr().cast(),
            // UTF-8 でない 1 バイトを含む。
            0x1F01 => c"r\xFFr".as_ptr().cast(),
            0x1F02 => c"3.3.0".as_ptr().cast(),
            0x9245 => c"unmasked vendor".as_ptr().cast(),
            0x9246 => c"unmasked renderer".as_ptr().cast(),
            _ => std::ptr::null(),
        }
    }

    extern "system" fn stringi_of(name: u32, index: u32) -> *const u8 {
        match (name, index) {
            (GL_EXTENSIONS, 0) => c"GL_A".as_ptr().cast(),
            (GL_EXTENSIONS, 1) => c"GL_B".as_ptr().cast(),
            _ => std::ptr::null(),
        }
    }

    /// `glGetIntegerv` の模擬。`INTEGER` の値を `data` へ書く。
    ///
    /// # Safety
    ///
    /// `data` は、呼び出しの間は書き込み可能な、有効で適切にアラインされた `i32` を指すこと。
    unsafe extern "system" fn integer_of(_name: u32, data: *mut i32) {
        if let Some(value) = INTEGER.get() {
            // SAFETY: `Current::integer` だけが呼び、生きている `i32` 1 つを渡す。
            unsafe { data.write(value) };
        }
    }

    fn functions() -> Functions {
        // SAFETY: 3 つとも同じ署名の、プロセスが終わるまで在る関数で、context を使わない。
        unsafe {
            Functions::new(FunctionPointers {
                get_string: string_of,
                get_stringi: stringi_of,
                get_integerv: integer_of,
            })
        }
    }

    fn driver(functions: &Functions) -> Current<'_> {
        // SAFETY: `functions` の関数は context を使わないので、current の条件は要らない。
        unsafe { Current::new(functions, Box::new(Nothing)) }
    }

    #[test]
    fn driver_strings_are_copied() {
        let functions = functions();
        let gl = driver(&functions);
        assert_eq!(gl.string(StringName::Vendor).as_deref(), Some("vendor"));
        assert_eq!(
            gl.string(StringName::Renderer).as_deref(),
            Some("r\u{FFFD}r")
        );
        assert_eq!(
            gl.raw_string(StringName::Renderer).as_deref(),
            Some(c"r\xFFr")
        );
        assert_eq!(gl.raw_string(StringName::ShadingLanguageVersion), None);
        assert_eq!(gl.string(StringName::Version).as_deref(), Some("3.3.0"));
        assert_eq!(gl.string(StringName::ShadingLanguageVersion), None);
        assert_eq!(
            gl.string(StringName::UnmaskedVendor).as_deref(),
            Some("unmasked vendor")
        );
        assert_eq!(
            gl.string(StringName::UnmaskedRenderer).as_deref(),
            Some("unmasked renderer")
        );
    }

    #[test]
    fn driver_integer_is_zero_when_nothing_is_written() {
        let functions = functions();
        let gl = driver(&functions);
        INTEGER.set(None);
        assert_eq!(gl.integer(IntegerName::MAX_TEXTURE_SIZE), 0);
        INTEGER.set(Some(-7));
        assert_eq!(gl.integer(IntegerName::MAX_TEXTURE_SIZE), -7);
    }

    #[test]
    fn driver_extensions_need_every_name() {
        let functions = functions();
        let gl = driver(&functions);
        for (count, expected) in [
            (Some(2), Some(vec!["GL_A".to_string(), "GL_B".to_string()])),
            (Some(0), Some(vec![])),
            // 3 つ目は null。
            (Some(3), None),
            (Some(-1), None),
            (None, Some(vec![])),
        ] {
            INTEGER.set(count);
            assert_eq!(gl.extensions(), expected, "{count:?}");
        }
    }

    #[test]
    fn dropping_the_mark_releases_the_holder() {
        let order = RefCell::new(Vec::new());
        let functions = functions();
        // SAFETY: `functions` の関数は context を使わないので、current の条件は要らない。
        let gl = unsafe { Current::new(&functions, Box::new(Release(&order))) };
        let _ = gl.string(StringName::Version);
        order.borrow_mut().push("used");
        drop(gl);
        assert_eq!(*order.borrow(), ["used", "released"]);
    }

    /// `T` が `Send` か `Sync` なら、`marker` の型が決まらずコンパイルが失敗する。
    trait NotSend<A> {
        fn marker() {}
    }
    trait NotSync<A> {
        fn marker() {}
    }
    impl<T: ?Sized> NotSend<()> for T {}
    impl<T: ?Sized + Send> NotSend<u8> for T {}
    impl<T: ?Sized> NotSync<()> for T {}
    impl<T: ?Sized + Sync> NotSync<u8> for T {}

    #[test]
    fn the_mark_stays_on_its_thread() {
        <Current<'static> as NotSend<_>>::marker();
        <Current<'static> as NotSync<_>>::marker();
    }

    #[test]
    fn simulated_values_match_the_table() {
        let simulation = Simulation::new();
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        for name in [
            StringName::Vendor,
            StringName::Renderer,
            StringName::Version,
            StringName::ShadingLanguageVersion,
        ] {
            assert_eq!(gl.string(name).as_deref(), SAMPLE.gl.string(name));
        }
        for (name, value) in SAMPLE.gl.integers {
            assert_eq!(gl.integer(*name), *value);
        }
        assert_eq!(gl.extensions().unwrap(), SAMPLE.gl.extensions);
        let calls: Vec<&str> = simulation.log().iter().map(|l| l.call.function()).collect();
        assert_eq!(calls[..4], ["glGetString"; 4]);
    }

    #[test]
    fn simulated_failures_look_like_the_driver_ones() {
        let run = |call, when| {
            let simulation = Simulation::new().failing(Call::Gl(call), when, 0x0500);
            let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
            let got = (
                gl.string(StringName::Version).is_some(),
                gl.integer(IntegerName::MAX_TEXTURE_SIZE) != 0,
                gl.extensions().is_some(),
            );
            assert_eq!(simulation.unused_failures(), Vec::<Failure>::new());
            got
        };
        assert_eq!(run(GlCall::GetString, When::Always), (false, true, true));
        assert_eq!(run(GlCall::GetIntegerv, When::Nth(1)), (true, false, true));
        assert_eq!(run(GlCall::GetStringi, When::Nth(2)), (true, true, false));
    }
}
