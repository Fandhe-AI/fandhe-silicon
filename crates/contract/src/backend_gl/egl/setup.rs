//! 得た EGL の display の用意（TASK-2598 のポインタ）。
//!
//! EGL の関数もネイティブのポインタも持たない。初期化と終了の回数を display ごとに数え、版・拡張・config の答えから
//! sRGB の方式と使う config を決める。呼び出しは `SetupCalls` を通す。

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use fandhe_silicon_core::error::ContractError;

const EGL_ALPHA_SIZE: i32 = 0x3021;
const EGL_NATIVE_RENDERABLE: i32 = 0x302D;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_NONE: i32 = 0x3038;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_VENDOR: i32 = 0x3053;
const EGL_EXTENSIONS: i32 = 0x3055;

const EGL_PBUFFER_BIT: i32 = 0x1;
const EGL_WINDOW_BIT: i32 = 0x4;
const EGL_OPENGL_ES2_BIT: i32 = 0x4;
const EGL_TRUE: i32 = 1;

/// display ごとの、初期化したまま使っている数。鍵は display の番地。
///
/// 同じ接続から得た display は同じ番地になりうるので、終了の呼び出しは最後の 1 つが行う。
#[derive(Debug)]
pub(super) struct DisplayUses(Mutex<BTreeMap<usize, usize>>);

impl DisplayUses {
    /// 何も使っていない表。
    pub(super) const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    /// `initialize` を呼び、成功したら使っている数に 1 を足す。失敗したら数えない。
    ///
    /// 表のロックは呼び出しの間も持つので、ほかのスレッドの `leave` の終了の呼び出しとは重ならない。
    pub(super) fn enter<T, E>(
        &self,
        display: usize,
        initialize: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let mut uses = self.lock();
        let value = initialize()?;
        *uses.entry(display).or_default() += 1;
        Ok(value)
    }

    /// 使っている数から 1 を引き、0 になったら `terminate` を呼ぶ。
    ///
    /// `enter` が成功した回数より多く呼んだ分は、何もしない。
    pub(super) fn leave(&self, display: usize, terminate: impl FnOnce()) {
        let mut uses = self.lock();
        match uses.get_mut(&display) {
            Some(count) if *count > 1 => *count -= 1,
            Some(_) => {
                uses.remove(&display);
                terminate();
            }
            None => {}
        }
    }

    /// 表を得る。ロックを持ったままの panic は、数を途中の値にしない。
    fn lock(&self) -> MutexGuard<'_, BTreeMap<usize, usize>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// config を探す段。後ろの段は、前の段の条件に自分の条件を重ねる。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::backend_gl) enum Tier {
    /// 画面の外へ描ける。
    OffScreen,
    /// ウィンドウへ表示できる。
    Presentation,
    /// ネイティブの描画と混ぜられる。
    NativeRender,
}

impl Tier {
    /// `eglChooseConfig` に渡す属性。名前と値の組の後に `EGL_NONE` を置く。
    ///
    /// ウィンドウの段は `EGL_SURFACE_TYPE` を 2 回並べる。2 つを 1 つの値に合わせると、
    /// ウィンドウだけに使える config を持つ実装で、どの段にも config が無くなる。
    fn attributes(self, alpha: bool) -> Vec<i32> {
        let mut attributes = vec![
            EGL_SURFACE_TYPE,
            EGL_PBUFFER_BIT,
            EGL_RENDERABLE_TYPE,
            EGL_OPENGL_ES2_BIT,
        ];
        if self >= Self::Presentation {
            attributes.extend([EGL_SURFACE_TYPE, EGL_WINDOW_BIT]);
        }
        if self >= Self::NativeRender {
            attributes.extend([EGL_NATIVE_RENDERABLE, EGL_TRUE]);
        }
        if alpha {
            attributes.extend([EGL_ALPHA_SIZE, 8]);
        }
        attributes.push(EGL_NONE);
        attributes
    }
}

/// target で変わる段の決まり。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TierRules {
    /// 最初に試す段。
    highest: Tier,
    /// この段以上で選んだ config だけを、表示に使えると数える。
    presentable: Tier,
}

impl TierRules {
    /// Android と OHOS か、それ以外かの決まり。
    pub(super) const fn new(android: bool, ohos: bool) -> Self {
        Self {
            highest: if android {
                Tier::Presentation
            } else {
                Tier::NativeRender
            },
            presentable: if android || ohos {
                Tier::Presentation
            } else {
                Tier::NativeRender
            },
        }
    }
}

/// sRGB の framebuffer の方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::backend_gl) enum SrgbFramebuffer {
    /// EGL 1.5 の色空間。
    Core,
    /// `EGL_KHR_gl_colorspace` の色空間。
    Khr,
    /// sRGB の framebuffer を持たない。
    Unavailable,
}

impl SrgbFramebuffer {
    /// EGL の版と、display の拡張の文字列（空白区切り）から決める。
    fn of(version: (i32, i32), extensions: &str) -> Self {
        let khr = || {
            extensions
                .split_ascii_whitespace()
                .any(|name| name == "EGL_KHR_gl_colorspace")
        };
        if version >= (1, 5) {
            Self::Core
        } else if khr() {
            Self::Khr
        } else {
            Self::Unavailable
        }
    }
}

/// display の用意ができなかった。`code` は `eglGetError` の番号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::backend_gl) enum SetupFailure {
    /// 初期化の失敗。
    Initialize(i32),
    /// vendor の文字列を読めない。
    Vendor(i32),
    /// 拡張の文字列を読めない。
    Extensions(i32),
    /// どの段でも config が無い。中は、エラーが返った段と番号。
    NoConfig(Vec<(Tier, i32)>),
}

impl From<SetupFailure> for ContractError {
    fn from(failure: SetupFailure) -> Self {
        let with_code = |text: &str, code: i32| format!("{text}: eglGetError {code:#06X}");
        Self::DeviceUnavailable(match failure {
            SetupFailure::Initialize(code) => {
                with_code("failed to initialize EGL display connection", code)
            }
            SetupFailure::Vendor(code) => with_code("failed to query EGL vendor", code),
            SetupFailure::Extensions(code) => {
                with_code("failed to query EGL display extensions", code)
            }
            SetupFailure::NoConfig(errors) => format!(
                "unable to find an acceptable EGL framebuffer configuration: errors {errors:X?}"
            ),
        })
    }
}

/// 用意に使う EGL の呼び出し。どれも 1 つの初期化済みの display に当てる。失敗は `eglGetError` の番号。
pub(super) trait SetupCalls {
    /// config。
    type Config;

    /// `name` の文字列。
    fn string(&self, name: i32) -> Result<String, i32>;

    /// `attributes`（名前と値の組の後に `EGL_NONE`）を満たす最初の config。無ければ `None`。
    fn choose_config(&self, attributes: &[i32]) -> Result<Option<Self::Config>, i32>;
}

/// 用意できた display の答え。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::backend_gl) struct Setup<C> {
    /// EGL の版（major・minor）。
    pub(in crate::backend_gl) version: (i32, i32),
    /// vendor の文字列。
    pub(in crate::backend_gl) vendor: String,
    /// display の拡張の文字列（空白区切り）。
    pub(in crate::backend_gl) extensions: String,
    /// sRGB の framebuffer の方式。
    pub(in crate::backend_gl) srgb: SrgbFramebuffer,
    /// 使う config。
    pub(in crate::backend_gl) config: C,
    /// `config` を選んだ段。
    pub(in crate::backend_gl) tier: Tier,
    /// surface を表示に使えるか。
    pub(in crate::backend_gl) presentable: bool,
    /// `config` を選ぶ前にエラーが返った段と番号。
    pub(in crate::backend_gl) skipped: Vec<(Tier, i32)>,
}

/// `version` の初期化済みの display から、文字列を読んで config を選ぶ。
pub(super) fn set_up<C: SetupCalls>(
    calls: &C,
    version: (i32, i32),
    rules: TierRules,
) -> Result<Setup<C::Config>, SetupFailure> {
    let vendor = calls.string(EGL_VENDOR).map_err(SetupFailure::Vendor)?;
    let extensions = calls
        .string(EGL_EXTENSIONS)
        .map_err(SetupFailure::Extensions)?;
    let srgb = SrgbFramebuffer::of(version, &extensions);
    let mut skipped = Vec::new();
    // 条件の多い段から試す。
    for tier in [Tier::NativeRender, Tier::Presentation, Tier::OffScreen] {
        if tier > rules.highest {
            continue;
        }
        match calls.choose_config(&tier.attributes(srgb != SrgbFramebuffer::Unavailable)) {
            Ok(Some(config)) => {
                return Ok(Setup {
                    version,
                    vendor,
                    extensions,
                    srgb,
                    config,
                    tier,
                    presentable: tier >= rules.presentable,
                    skipped,
                });
            }
            Ok(None) => {}
            Err(code) => skipped.push((tier, code)),
        }
    }
    Err(SetupFailure::NoConfig(skipped))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::backend_gl::simulation::{Call, EglCall, Failure, Simulation, When};
    use crate::backend_gl::values::{EglValues, SAMPLE};

    /// 1 つの config の属性。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct Config {
        surface: i32,
        native: bool,
        alpha: i32,
    }

    const PBUFFER: Config = Config {
        surface: EGL_PBUFFER_BIT,
        native: false,
        alpha: 8,
    };
    const WINDOW: Config = Config {
        surface: EGL_WINDOW_BIT,
        ..PBUFFER
    };
    const NATIVE: Config = Config {
        native: true,
        ..WINDOW
    };

    impl Config {
        /// 属性の並びを満たすか。同じ属性が 2 回あれば、後ろの値を使う。知らない属性は panic する。
        fn matches(self, attributes: &[i32]) -> bool {
            let (pairs, end) = attributes.split_at(attributes.len() - 1);
            assert_eq!(end, [EGL_NONE]);
            let last: BTreeMap<i32, i32> = pairs.chunks(2).map(|pair| (pair[0], pair[1])).collect();
            last.into_iter().all(|(name, value)| match name {
                EGL_SURFACE_TYPE => self.surface & value == value,
                EGL_RENDERABLE_TYPE => value == EGL_OPENGL_ES2_BIT,
                EGL_NATIVE_RENDERABLE => self.native == (value == EGL_TRUE),
                EGL_ALPHA_SIZE => self.alpha >= value,
                other => panic!("{other:#X}"),
            })
        }
    }

    /// 値の表と config の並びを返す模擬。
    struct Simulated<'a> {
        simulation: Simulation,
        values: EglValues,
        configs: &'a [Config],
    }

    const QUERY: Call = Call::Egl(EglCall::QueryString);
    const CHOOSE: Call = Call::Egl(EglCall::ChooseConfig);

    fn code(failure: Failure) -> i32 {
        i32::try_from(failure.code).unwrap()
    }

    impl SetupCalls for Simulated<'_> {
        type Config = Config;

        fn string(&self, name: i32) -> Result<String, i32> {
            let value = match name {
                EGL_VENDOR => self.values.vendor,
                EGL_EXTENSIONS => self.values.display_extensions,
                other => panic!("{other:#X}"),
            };
            self.simulation
                .call_with(QUERY, format!("{name:#X}"), || value.unwrap().to_owned())
                .map_err(code)
        }

        fn choose_config(&self, attributes: &[i32]) -> Result<Option<Config>, i32> {
            self.simulation
                .call_with(CHOOSE, format!("{attributes:X?}"), || {
                    let mut configs = self.configs.iter().copied();
                    configs.find(|config| config.matches(attributes))
                })
                .map_err(code)
        }
    }

    const DESKTOP: TierRules = TierRules::new(false, false);

    fn simulated(configs: &[Config], simulation: Simulation) -> Simulated<'_> {
        Simulated {
            simulation,
            values: SAMPLE.egl.unwrap(),
            configs,
        }
    }

    // GL-16
    #[test]
    fn an_unreadable_string_is_a_failure() {
        for (nth, failure) in [
            (1, SetupFailure::Vendor(0x3001)),
            (2, SetupFailure::Extensions(0x3001)),
        ] {
            let failing = Simulation::new().failing(QUERY, When::Nth(nth), 0x3001);
            let egl = simulated(&[NATIVE], failing);
            assert_eq!(set_up(&egl, (1, 5), DESKTOP), Err(failure));
            assert_eq!(egl.simulation.log().len(), usize::try_from(nth).unwrap());
            assert_eq!(egl.simulation.unused_failures(), []);
        }
    }

    // GL-16
    #[test]
    fn the_strings_and_the_version_are_kept() {
        let egl = simulated(&[NATIVE], Simulation::new());
        let setup = set_up(&egl, (1, 4), DESKTOP).unwrap();
        let values = SAMPLE.egl.unwrap();
        assert_eq!(setup.version, (1, 4));
        assert_eq!(Some(setup.vendor.as_str()), values.vendor);
        assert_eq!(Some(setup.extensions.as_str()), values.display_extensions);
    }

    // GL-17・GL-18
    #[test]
    fn the_first_config_from_the_highest_tier_is_used() {
        let android = TierRules::new(true, false);
        let ohos = TierRules::new(false, true);
        for (configs, rules, config, tier, presentable, tried) in [
            (
                &[PBUFFER, WINDOW, NATIVE][..],
                DESKTOP,
                NATIVE,
                Tier::NativeRender,
                true,
                1,
            ),
            (
                &[PBUFFER, WINDOW],
                DESKTOP,
                WINDOW,
                Tier::Presentation,
                false,
                2,
            ),
            (&[PBUFFER], DESKTOP, PBUFFER, Tier::OffScreen, false, 3),
            (
                &[PBUFFER, WINDOW, NATIVE],
                ohos,
                NATIVE,
                Tier::NativeRender,
                true,
                1,
            ),
            (
                &[PBUFFER, WINDOW],
                ohos,
                WINDOW,
                Tier::Presentation,
                true,
                2,
            ),
            (&[PBUFFER], ohos, PBUFFER, Tier::OffScreen, false, 3),
            (
                &[PBUFFER, NATIVE],
                android,
                NATIVE,
                Tier::Presentation,
                true,
                1,
            ),
            (&[PBUFFER], android, PBUFFER, Tier::OffScreen, false, 2),
        ] {
            let egl = simulated(configs, Simulation::new());
            let setup = set_up(&egl, (1, 5), rules).unwrap();
            assert_eq!(
                (setup.config, setup.tier, setup.presentable),
                (config, tier, presentable)
            );
            assert_eq!(setup.skipped, []);
            // 前の 2 回は文字列の問い合わせ。
            assert_eq!(egl.simulation.log().len(), 2 + tried);
        }
    }

    // GL-17
    #[test]
    fn each_tier_adds_to_the_conditions_of_the_previous_one() {
        for (tier, expected) in [
            (Tier::OffScreen, vec![0x3033, 0x1, 0x3040, 0x4]),
            (
                Tier::Presentation,
                vec![0x3033, 0x1, 0x3040, 0x4, 0x3033, 0x4],
            ),
            (
                Tier::NativeRender,
                vec![0x3033, 0x1, 0x3040, 0x4, 0x3033, 0x4, 0x302D, 1],
            ),
        ] {
            let plain = [expected.clone(), vec![0x3038]].concat();
            let alpha = [expected, vec![0x3021, 8, 0x3038]].concat();
            assert_eq!(tier.attributes(false), plain);
            assert_eq!(tier.attributes(true), alpha);
        }
    }

    // GL-17
    #[test]
    fn an_error_from_one_tier_moves_on_to_the_next() {
        let failing = Simulation::new()
            .failing(CHOOSE, When::Nth(1), 0x3004)
            .failing(CHOOSE, When::Nth(2), 0x3005);
        let egl = simulated(&[NATIVE, PBUFFER], failing);
        let setup = set_up(&egl, (1, 5), DESKTOP).unwrap();
        assert_eq!(setup.tier, Tier::OffScreen);
        assert_eq!(
            setup.skipped,
            [(Tier::NativeRender, 0x3004), (Tier::Presentation, 0x3005)]
        );
        assert_eq!(egl.simulation.unused_failures(), []);
    }

    // GL-19
    #[test]
    fn no_config_in_any_tier_is_a_failure() {
        let failing = Simulation::new().failing(CHOOSE, When::Nth(2), 0x3004);
        for (simulation, errors) in [
            (Simulation::new(), vec![]),
            (failing, vec![(Tier::Presentation, 0x3004)]),
        ] {
            let egl = simulated(&[], simulation);
            assert_eq!(
                set_up(&egl, (1, 5), DESKTOP),
                Err(SetupFailure::NoConfig(errors))
            );
            assert_eq!(egl.simulation.log().len(), 5);
        }
    }

    // GL-17・GL-20
    #[test]
    fn the_srgb_kind_follows_the_version_and_the_extension() {
        let khr = "EGL_KHR_image EGL_KHR_gl_colorspace";
        let near = "EGL_KHR_gl_colorspace2 XEGL_KHR_gl_colorspace";
        let opaque = Config { alpha: 0, ..NATIVE };
        let configs = [opaque, NATIVE];
        for (version, extensions, srgb, config) in [
            ((1, 5), "", SrgbFramebuffer::Core, NATIVE),
            ((1, 5), khr, SrgbFramebuffer::Core, NATIVE),
            ((2, 0), "", SrgbFramebuffer::Core, NATIVE),
            ((1, 4), khr, SrgbFramebuffer::Khr, NATIVE),
            ((1, 4), near, SrgbFramebuffer::Unavailable, opaque),
            ((1, 4), "", SrgbFramebuffer::Unavailable, opaque),
        ] {
            let mut egl = simulated(&configs, Simulation::new());
            egl.values.display_extensions = Some(extensions);
            let setup = set_up(&egl, version, DESKTOP).unwrap();
            // sRGB を持つときだけ、alpha が 8 の config を求める。
            assert_eq!((setup.srgb, setup.config), (srgb, config), "{version:?}");
        }
    }

    // GL-15
    #[test]
    fn only_the_last_use_of_a_display_terminates_it() {
        let uses = DisplayUses::new();
        let calls = RefCell::new(Vec::new());
        let enter = |display: usize| {
            let initialize = || -> Result<_, i32> {
                calls.borrow_mut().push(("initialize", display));
                Ok(())
            };
            uses.enter(display, initialize).unwrap();
        };
        let leave = |display: usize| {
            uses.leave(display, || calls.borrow_mut().push(("terminate", display)));
        };
        // 1 は 2 つ、2 は 1 つが使う。
        for display in [1, 2, 1] {
            enter(display);
        }
        calls.take();
        leave(1);
        assert_eq!(calls.take(), []);
        leave(2);
        assert_eq!(calls.take(), [("terminate", 2)]);
        leave(1);
        assert_eq!(calls.take(), [("terminate", 1)]);
        // 使っていない display は終了しない。
        leave(1);
        assert_eq!(calls.take(), []);
        // 終了した後にまた使えば、また終了する。
        enter(1);
        leave(1);
        assert_eq!(calls.take(), [("initialize", 1), ("terminate", 1)]);
    }

    // GL-15
    #[test]
    fn a_failed_initialization_is_not_counted() {
        let uses = DisplayUses::new();
        let terminated = RefCell::new(0);
        let leave = || uses.leave(1, || *terminated.borrow_mut() += 1);
        assert_eq!(uses.enter(1, || Err::<(), _>(0x3001)), Err(0x3001));
        leave();
        assert_eq!(terminated.take(), 0);
        uses.enter(1, || Ok::<_, i32>(())).unwrap();
        assert_eq!(uses.enter(1, || Err::<(), _>(0x3001)), Err(0x3001));
        leave();
        assert_eq!(terminated.take(), 1);
    }

    // GL-15
    #[test]
    fn a_panic_inside_a_call_leaves_the_counts_usable() {
        let uses = DisplayUses::new();
        uses.enter(1, || Ok::<_, i32>(())).unwrap();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            uses.enter(1, || -> Result<(), i32> { panic!("initialize") })
        }));
        assert!(panicked.is_err());
        let mut terminated = false;
        uses.leave(1, || terminated = true);
        assert!(terminated);
    }

    // GL-15・GL-16・GL-19
    #[test]
    fn every_failure_is_device_unavailable_with_its_reason() {
        for (failure, texts) in [
            (
                SetupFailure::Initialize(0x3001),
                ["failed to initialize EGL display connection", "0x3001"],
            ),
            (
                SetupFailure::Vendor(0x3001),
                ["failed to query EGL vendor", "0x3001"],
            ),
            (
                SetupFailure::Extensions(0x3001),
                ["failed to query EGL display extensions", "0x3001"],
            ),
            (
                SetupFailure::NoConfig(vec![(Tier::Presentation, 0x3004)]),
                [
                    "unable to find an acceptable EGL framebuffer configuration",
                    "(Presentation, 3004)",
                ],
            ),
        ] {
            let ContractError::DeviceUnavailable(text) = ContractError::from(failure) else {
                panic!("another kind of failure");
            };
            assert!(texts.iter().all(|part| text.contains(part)), "{text}");
        }
    }
}
