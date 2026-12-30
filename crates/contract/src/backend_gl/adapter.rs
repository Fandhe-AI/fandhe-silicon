//! GL の adapter の列挙（TASK-2596 のポインタ）。
//!
//! GL の部品は、context 1 つと、それを使う順番（`context`）を持つ。列挙は順番を取って context の版を読み、
//! 版の下限を満たすときだけ adapter を 1 つ返す。adapter は部品を共有所有で持つので、adapter が在る間は context も在る。

#![forbid(unsafe_code)]

use std::sync::Arc;

use fandhe_silicon_core::adapter::{AdapterInfo, InfoValue, PowerPreference};
use fandhe_silicon_core::capability::{
    Capabilities, CapabilityLevel, CapabilityQuery, FeatureId, LimitsTable,
};
use fandhe_silicon_core::device::{Device, DeviceRequest};
#[cfg(feature = "sync-request")]
use fandhe_silicon_core::diagnostic_message::LogKind;
use fandhe_silicon_core::error::{ContractError, UnsupportedReason};
use fandhe_silicon_core::instance::{
    GlBackendOptions, GlDebugFns, GlFenceBehavior, Gles3MinorVersion,
};

use super::clear::{self, Dialect};
use super::context::SharedContext;
use super::debug::{self, DebugChoice, DebugFns, Labels};
use super::device::GlDevice;
use super::info;
use super::version::{Rejection, Supported, examine};
use crate::instance::part::{AdapterPart, BackendPart, PartContext, PartList};

/// GL の adapter と device の上限の表。どの欄も 0。
pub(super) const LIMITS: LimitsTable = LimitsTable {
    max_buffer_bytes: 0,
    max_dispatch_dims: [0, 0, 0],
    max_texture_size: 0,
};

/// どの鍵にも返す答え。
///
/// 理由を持たない `Unsupported` からは、形式と鍵ごとの表が「対応しない」を作れない。
pub(super) const NOT_SUPPORTED: CapabilityQuery = CapabilityQuery {
    level: CapabilityLevel::Unsupported,
    unsupported_reason: Some(UnsupportedReason::NotSupported),
    evidence: None,
};

/// GLES の minor の版の指定を、デスクトップの GL の context で無視したときの警告。
const MINOR_IGNORED: &str = "Ignoring specified GLES minor version as OpenGL is used";

/// GL の背後実装の部品。
pub(super) struct GlPart {
    pub(super) context: SharedContext,
    /// 列挙のたびに警告に積む文。
    warning: Option<&'static str>,
    /// 列挙が使う、debug の関数の指定。
    debug_fns: GlDebugFns,
    /// device の作成が照らす、fence の動作の指定。
    fence_behavior: GlFenceBehavior,
}

impl GlPart {
    /// context から、警告を持たず、debug の関数と fence の動作の指定が既定の部品を作る。
    pub(super) fn new(context: SharedContext) -> Self {
        Self {
            context,
            warning: None,
            debug_fns: GlDebugFns::default(),
            fence_behavior: GlFenceBehavior::default(),
        }
    }

    /// debug の関数の指定を持たせる。
    pub(super) fn with_debug_fns(mut self, debug_fns: GlDebugFns) -> Self {
        self.debug_fns = debug_fns;
        self
    }

    /// fence の動作の指定を持たせる。
    pub(super) fn with_fence_behavior(mut self, fence_behavior: GlFenceBehavior) -> Self {
        self.fence_behavior = fence_behavior;
        self
    }

    /// context がデスクトップの GL の部品にする。GLES への指定が既定でなければ、警告を持たせる。
    pub(super) fn on_desktop(mut self, options: &GlBackendOptions) -> Self {
        if options.gles_minor_version != Gles3MinorVersion::Automatic {
            self.warning = Some(MINOR_IGNORED);
        }
        self
    }

    /// 出せる context なら adapter を 1 つ返し、出せなければ内側の `Err` で理由を返す。
    ///
    /// 順番は版・情報と、debug の関数の選び方に要る拡張の名前を読む間だけ取る。情報は、出せる context のときだけ読む。順番か印を得られないときは、外側の `Err` で理由を返す。
    fn adapter(self: Arc<Self>) -> Result<Result<Arc<GlAdapter>, Rejection>, String> {
        let debug_fns = DebugFns::from(self.debug_fns);
        self.adapter_with(debug_fns)
    }

    /// debug の関数の使い方を指定して、`adapter` と同じことをする。
    fn adapter_with(
        self: Arc<Self>,
        debug_fns: DebugFns,
    ) -> Result<Result<Arc<GlAdapter>, Rejection>, String> {
        let gl = self.context.enter()?;
        let read = examine(&gl).map(|context| {
            let (info, renderer) = info::read(&gl);
            let name = match &info.name {
                InfoValue::Known(name) => Some(name.as_str()),
                _ => None,
            };
            let debug = debug_fns.choose(name, || debug::offered(&gl, context.context));
            (info, renderer, debug, context)
        });
        drop(gl);
        Ok(read.map(|(info, renderer, debug, context)| {
            let external = self.context.is_external();
            Arc::new(GlAdapter {
                info,
                srgb_clear: clear::dialect(external, &renderer, context.context),
                debug,
                context,
                part: self,
            })
        }))
    }
}

impl BackendPart for GlPart {
    fn adapters(self: Arc<Self>) -> Result<PartList, String> {
        let mut list = PartList::default();
        list.warnings.extend(self.warning.map(str::to_owned));
        match self.adapter()? {
            Ok(adapter) => list.adapters.push(adapter),
            Err(reason) => list.warnings.push(reason.to_string()),
        }
        Ok(list)
    }

    #[cfg(feature = "sync-request")]
    fn take_logs(&self) -> Vec<(LogKind, String)> {
        self.context.take_debug_messages()
    }
}

/// GL の adapter。機能はどれも対応しないと答える。
struct GlAdapter {
    info: AdapterInfo,
    /// context とシェーダー言語の版。
    context: Supported,
    /// sRGB のテクスチャのクリアをシェーダーで行うときの言語の版。GL の clear でよければ `None`。
    srgb_clear: Option<Dialect>,
    /// debug の関数を使うか。
    debug: DebugChoice,
    /// 部品と、その口を生かす。
    part: Arc<GlPart>,
}

impl Capabilities for GlAdapter {
    fn query(&self, feature: FeatureId) -> CapabilityLevel {
        self.query_ex(feature).level
    }

    fn limits(&self) -> &LimitsTable {
        &LIMITS
    }

    fn query_ex(&self, _: FeatureId) -> CapabilityQuery {
        NOT_SUPPORTED
    }
}

impl AdapterPart for GlAdapter {
    fn info(&self) -> &AdapterInfo {
        &self.info
    }

    fn fits(&self, _: PowerPreference) -> bool {
        false
    }

    fn create_device(
        &self,
        request: DeviceRequest,
        context: PartContext,
    ) -> Result<Box<dyn Device>, ContractError> {
        if self.debug == DebugChoice::Refuse {
            return Err(ContractError::Unsupported {
                op: "request(forced GL debug functions)",
                backend: self.info.backend,
            });
        }
        if self.part.fence_behavior != GlFenceBehavior::Normal {
            return Err(ContractError::Unsupported {
                op: "request(GL auto finish fence)",
                backend: self.info.backend,
            });
        }
        let name = match &self.info.name {
            InfoValue::Known(name) => name.clone(),
            _ => String::new(),
        };
        let device = GlDevice::open(
            Arc::clone(&self.part),
            name,
            self.srgb_clear,
            Labels::new(self.debug, context.flags),
            self.context.context,
            request,
        )?;
        Ok(Box::new(device))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::adapter::DeviceType;
    use fandhe_silicon_core::capability::{BackendKind, KeyList};
    use fandhe_silicon_core::compute_extension::{
        MemoryOrder, MemoryScope, SyncCombination, SyncOperation,
    };
    use fandhe_silicon_core::device::{DeviceOwnership, Profile, as_custom};
    use fandhe_silicon_core::feature_key::FEATURE_SHADER_F16;
    use fandhe_silicon_core::instance::{MemoryBudgetThresholds, ShaderLogOptions};
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::limit_value::XLIMIT_SIMD_WIDTH;
    use fandhe_silicon_core::texture_format::TextureFormat;

    use super::super::checks::{Row, assert_calls, rejected_before_gl};
    use super::super::context::MarkSource;
    use super::super::simulation::{Call, EglCall, GlCall, SimulatedMarks, Simulation, When};
    use super::super::values::{GlValues, SAMPLE};
    use super::super::version::{ContextProfile, ContextVersion};
    use super::*;

    const MAKE_CURRENT: Call = Call::Egl(EglCall::MakeCurrent);
    const GET_STRING: Call = Call::Gl(GlCall::GetString);
    const VERSION: Row<'_> = Row::passes(GET_STRING, "Version");
    const PROFILE: Row<'_> = Row::passes(Call::Gl(GlCall::GetIntegerv), "0x9126");
    const SHADING: Row<'_> = Row::passes(GET_STRING, "ShadingLanguageVersion");
    const RENDERER: Row<'_> = Row::passes(GET_STRING, "Renderer");
    const VENDOR: Row<'_> = Row::passes(GET_STRING, "Vendor");
    const GET_STRINGI: Call = Call::Gl(GlCall::GetStringi);
    /// `SAMPLE` の 2 つの拡張の名前を読む呼び出し。
    const EXTENSIONS: [Row<'_>; 3] = [
        Row::passes(Call::Gl(GlCall::GetIntegerv), "0x821D"),
        Row::passes(GET_STRINGI, "0"),
        Row::passes(GET_STRINGI, "1"),
    ];

    /// `version` の版を返す口。シェーダー言語の版は、版の種類に合うものを返す。
    fn marks(simulation: Simulation, version: Option<&'static str>) -> Arc<SimulatedMarks> {
        let es = version.is_some_and(|text| text.starts_with("OpenGL ES"));
        let shading = if es { "OpenGL ES GLSL ES 3.00" } else { "4.60" };
        Arc::new(SimulatedMarks {
            simulation,
            values: GlValues {
                version,
                shading_language_version: Some(shading),
                ..SAMPLE.gl
            },
        })
    }

    fn part(source: &Arc<SimulatedMarks>) -> Arc<GlPart> {
        let source = Arc::clone(source) as Arc<dyn MarkSource>;
        Arc::new(GlPart::new(SharedContext::new(source)))
    }

    /// `source` の部品が 1 回の列挙で返す adapter の数。
    fn count(source: &Arc<SimulatedMarks>) -> Result<usize, String> {
        part(source).adapters().map(|list| list.adapters.len())
    }

    // GL-4
    #[test]
    fn an_adapter_is_listed_only_at_or_above_the_minimum_version() {
        const MARK: Row<'_> = Row::passes(MAKE_CURRENT, "");
        let [count_extensions, first, second] = EXTENSIONS;
        let table: &[(Option<&str>, usize, &[Row<'_>])] = &[
            (Some("3.1.0"), 0, &[MARK, VERSION]),
            (Some("3.2.0"), 0, &[MARK, VERSION, PROFILE]),
            (
                Some("3.3.0"),
                1,
                &[
                    MARK,
                    VERSION,
                    PROFILE,
                    SHADING,
                    RENDERER,
                    VENDOR,
                    VERSION,
                    count_extensions,
                    first,
                    second,
                ],
            ),
            (Some("OpenGL ES 2.0"), 0, &[MARK, VERSION]),
            (
                Some("OpenGL ES 3.0"),
                1,
                &[
                    MARK,
                    VERSION,
                    SHADING,
                    RENDERER,
                    VENDOR,
                    VERSION,
                    count_extensions,
                    first,
                    second,
                ],
            ),
            (Some("unknown"), 0, &[MARK, VERSION]),
            (None, 0, &[MARK, VERSION]),
        ];
        for &(version, listed, calls) in table {
            let source = marks(Simulation::new(), version);
            assert_eq!(count(&source), Ok(listed), "{version:?}");
            assert_calls(&source.simulation.log(), calls);
        }
    }

    // TASK-2609
    #[test]
    fn the_given_setting_chooses_the_debug_functions_of_the_listed_adapter() {
        use DebugChoice::{Skip, Use};
        for (setting, expected) in [
            (GlDebugFns::Auto, Use),
            (GlDebugFns::ForceEnabled, Use),
            (GlDebugFns::Disabled, Skip),
        ] {
            let source = marks(Simulation::new(), SAMPLE.gl.version);
            let context = SharedContext::new(source);
            let part = Arc::new(GlPart::new(context).with_debug_fns(setting));
            let adapter = part.adapter().unwrap().unwrap();
            assert_eq!(adapter.debug, expected, "{setting:?}");
        }
    }

    // TASK-2609
    #[test]
    fn a_minor_version_ignored_on_desktop_gl_is_warned_at_every_listing() {
        let listed = |version, minor| {
            let source = marks(Simulation::new(), Some(version));
            let mut options = GlBackendOptions::default();
            options.gles_minor_version = minor;
            let context = SharedContext::new(source);
            let part = Arc::new(GlPart::new(context).on_desktop(&options));
            [(); 2].map(|()| {
                let list = Arc::clone(&part).adapters().unwrap();
                (list.adapters.len(), list.warnings)
            })
        };
        let warned = "Ignoring specified GLES minor version as OpenGL is used".to_owned();
        for minor in [Gles3MinorVersion::Version0, Gles3MinorVersion::Version2] {
            for (count, warnings) in listed("3.3.0", minor) {
                assert_eq!((count, warnings), (1, vec![warned.clone()]));
            }
            // 版が下限に満たず adapter が無くても、理由と一緒に出る。
            for (count, warnings) in listed("3.2.0", minor) {
                assert_eq!(count, 0);
                assert_eq!(warnings.len(), 2, "{warnings:?}");
                assert_eq!(warnings[0], warned);
            }
        }
        for (count, warnings) in listed("3.3.0", Gles3MinorVersion::Automatic) {
            assert_eq!((count, warnings), (1, Vec::new()));
        }
    }

    // GL-43・GL-44・GL-45
    #[test]
    fn an_unlisted_context_leaves_its_reason() {
        let reason = |version| {
            let source = marks(Simulation::new(), version);
            part(&source).adapter().unwrap().err()
        };
        assert_eq!(reason(None), Some(Rejection::Version(None)));
        assert_eq!(
            reason(Some("3.2.0")),
            Some(Rejection::TooOld(ContextVersion::Desktop(
                (3, 2),
                ContextProfile::Core
            )))
        );
        assert_eq!(
            reason(Some("OpenGL ES 2.0")),
            Some(Rejection::TooOld(ContextVersion::Es((2, 0))))
        );
    }

    // GL-46・GL-47・GL-48
    #[test]
    fn the_adapter_keeps_the_versions_it_was_listed_with() {
        for (version, context, shading_language) in [
            (
                "4.6.0 Simulated",
                ContextVersion::Desktop((4, 6), ContextProfile::Core),
                450,
            ),
            ("OpenGL ES 3.2", ContextVersion::Es((3, 2)), 300),
        ] {
            let source = marks(Simulation::new(), Some(version));
            let adapter = part(&source).adapter().unwrap().unwrap();
            assert_eq!(
                adapter.context,
                Supported {
                    context,
                    shading_language,
                }
            );
        }
    }

    /// `renderer` を返す context を列挙して、sRGB のクリアの判定を読む。
    fn srgb_clear(
        renderer: &'static str,
        version: &'static str,
        make: fn(SharedContext) -> SharedContext,
    ) -> Option<Dialect> {
        let source = marks(Simulation::new(), Some(version));
        let source = Arc::new(SimulatedMarks {
            simulation: Simulation::new(),
            values: GlValues {
                renderer: Some(renderer),
                ..source.values
            },
        });
        let context = make(SharedContext::new(source));
        let adapter = Arc::new(GlPart::new(context)).adapter();
        adapter.unwrap().unwrap().srgb_clear
    }

    // GL-57
    #[test]
    fn srgb_is_cleared_by_a_shader_for_the_affected_renderers() {
        for (renderer, affected) in [
            ("Mesa Intel(R) HD Graphics 520 (SKL GT2)", true),
            ("Mesa DRI Intel(R) UHD Graphics 620 (Kabylake KBL)", true),
            ("MESA INTEL CFL", true),
            ("skl intel mesa", true),
            // 前後の区切りは、空白と 2 つの括弧。
            ("mesa intel(skl", true),
            ("mesa intel)skl", true),
            ("mesa (skl)intel", true),
            ("mesa intel/skl", false),
            ("mesa intel-skl", false),
            ("mesa intel skl,", false),
            // 語が 1 つ足りない。
            ("Intel(R) HD Graphics 520 (SKL GT2)", false),
            ("Mesa HD Graphics 520 (SKL GT2)", false),
            ("Mesa Intel(R) HD Graphics 520", false),
            // 3 文字でないか、最後が `l` でない。
            ("mesa intel kl", false),
            ("mesa intel sskl", false),
            ("mesa intel sklt", false),
            ("mesa intel slk", false),
            ("mesa intel lsk", false),
            ("Mesa Intel(R) HD Graphics 5500 (BDW GT2)", false),
            // 数えるのはバイトではなく文字。
            ("mesa intel ééL", true),
            ("mesa intel él", false),
            ("", false),
        ] {
            for (version, dialect) in [
                ("3.3.0", Dialect::Glsl330),
                ("4.6.0", Dialect::Glsl330),
                ("OpenGL ES 3.0", Dialect::GlslEs300),
                ("OpenGL ES 3.2", Dialect::GlslEs300),
            ] {
                assert_eq!(
                    srgb_clear(renderer, version, |context| context),
                    affected.then_some(dialect),
                    "{renderer:?} {version}"
                );
                // 利用者が作った context では、どの語でも GL の clear を使う。
                let external = srgb_clear(renderer, version, SharedContext::made_by_user);
                assert_eq!(external, None, "{renderer:?} {version}");
            }
        }
    }

    // GL-57
    #[test]
    fn an_unreadable_renderer_is_not_affected() {
        // 3 回目の文字列の問い合わせが `GL_RENDERER`。
        let simulation = Simulation::new().failing(GET_STRING, When::Nth(3), 0x0502);
        let source = Arc::new(SimulatedMarks {
            simulation,
            values: GlValues {
                renderer: Some("mesa intel skl"),
                ..SAMPLE.gl
            },
        });
        let adapter = part(&source).adapter().unwrap().unwrap();
        assert_eq!(adapter.srgb_clear, None);
        assert_eq!(source.simulation.unused_failures(), []);
    }

    /// `values` を返す context を、使い方を指定して列挙する。
    fn listed_with(
        simulation: Simulation,
        values: GlValues,
        debug_fns: DebugFns,
    ) -> (Arc<SimulatedMarks>, Arc<GlAdapter>) {
        let source = Arc::new(SimulatedMarks { simulation, values });
        let adapter = part(&source).adapter_with(debug_fns).unwrap().unwrap();
        (source, adapter)
    }

    // GL-65・GL-66・GL-67
    #[test]
    fn debug_functions_follow_the_setting_the_renderer_and_the_context() {
        use DebugChoice::{Refuse, Skip, Use};
        // `4.6.0` の context は関数を持ち、`3.3.0` は持たない。順に `Auto`・`ForceEnabled`・`Disabled`。
        for (renderer, version, expected) in [
            ("Simulated Renderer", "4.6.0", [Use, Use, Skip]),
            ("Simulated Renderer", "3.3.0", [Skip, Skip, Skip]),
            ("Mali-G78", "4.6.0", [Skip, Refuse, Skip]),
            ("ARM MALI T880", "4.6.0", [Skip, Refuse, Skip]),
            ("Mali-G78", "3.3.0", [Skip, Refuse, Skip]),
        ] {
            let values = GlValues {
                renderer: Some(renderer),
                version: Some(version),
                ..SAMPLE.gl
            };
            let settings = [DebugFns::Auto, DebugFns::ForceEnabled, DebugFns::Disabled];
            for (setting, expected) in settings.into_iter().zip(expected) {
                let (_, adapter) = listed_with(Simulation::new(), values, setting);
                assert_eq!(adapter.debug, expected, "{renderer} {version} {setting:?}");
            }
        }
    }

    // GL-65
    #[test]
    fn listing_chooses_the_debug_functions_automatically() {
        for (renderer, expected) in [
            ("Simulated Renderer", DebugChoice::Use),
            ("Mali-G78", DebugChoice::Skip),
        ] {
            let mut source = marks(Simulation::new(), SAMPLE.gl.version);
            Arc::get_mut(&mut source).unwrap().values.renderer = Some(renderer);
            let adapter = part(&source).adapter().unwrap().unwrap();
            assert_eq!(adapter.debug, expected, "{renderer}");
        }
    }

    // GL-65
    #[test]
    fn the_context_offers_debug_functions_by_version_or_extension() {
        const DEBUG: &[&str] = &["GL_ARB_compute_shader", "GL_KHR_debug"];
        const SIMILAR: &[&str] = &["GL_KHR_debug_output", "GL_ARB_debug_output", "gl_khr_debug"];
        for (version, extensions, expected) in [
            ("4.3.0", &[][..], DebugChoice::Use),
            ("4.2.0", &[], DebugChoice::Skip),
            ("4.2.0", DEBUG, DebugChoice::Use),
            ("3.3.0", DEBUG, DebugChoice::Use),
            ("3.3.0", SIMILAR, DebugChoice::Skip),
            ("OpenGL ES 3.2", &[], DebugChoice::Use),
            ("OpenGL ES 3.1", &[], DebugChoice::Skip),
            ("OpenGL ES 3.1", DEBUG, DebugChoice::Use),
            ("OpenGL ES 3.0", SIMILAR, DebugChoice::Skip),
        ] {
            let mut source = marks(Simulation::new(), Some(version));
            Arc::get_mut(&mut source).unwrap().values.extensions = extensions;
            let adapter = part(&source).adapter().unwrap().unwrap();
            assert_eq!(adapter.debug, expected, "{version} {extensions:?}");
        }
    }

    // GL-65・GL-66・GL-67
    #[test]
    fn extensions_are_read_only_when_they_change_the_choice() {
        let read = |renderer, version, setting| {
            let values = GlValues {
                renderer: Some(renderer),
                version: Some(version),
                ..SAMPLE.gl
            };
            let (source, _) = listed_with(Simulation::new(), values, setting);
            // 印・版・profile・シェーダー言語の版と、情報の 3 つの文字列の後ろ。
            source.simulation.log().split_off(7)
        };
        for setting in [DebugFns::Auto, DebugFns::ForceEnabled] {
            assert_calls(&read("Simulated Renderer", "3.3.0", setting), &EXTENSIONS);
            assert_calls(&read("Simulated Renderer", "4.6.0", setting), &[]);
            assert_calls(&read("Mali-G78", "3.3.0", setting), &[]);
        }
        assert_calls(
            &read("Simulated Renderer", "3.3.0", DebugFns::Disabled),
            &[],
        );
    }

    // GL-65・GL-66
    #[test]
    fn an_unreadable_string_never_turns_the_debug_functions_on() {
        let values = GlValues {
            version: Some("3.3.0"),
            extensions: &["GL_KHR_debug"],
            ..SAMPLE.gl
        };
        for (call, nth, forced) in [
            // 3 回目の文字列の問い合わせが `GL_RENDERER`。
            (GET_STRING, 3, DebugChoice::Refuse),
            (GET_STRINGI, 1, DebugChoice::Skip),
        ] {
            for (setting, expected) in [
                (DebugFns::Auto, DebugChoice::Skip),
                (DebugFns::ForceEnabled, forced),
            ] {
                let simulation = Simulation::new().failing(call, When::Nth(nth), 0x0502);
                let (source, adapter) = listed_with(simulation, values, setting);
                assert_eq!(adapter.debug, expected, "{call:?} {setting:?}");
                assert_eq!(source.simulation.unused_failures(), []);
            }
        }
    }

    // GL-47・GL-48
    #[test]
    fn an_unreadable_shading_language_version_lists_nothing() {
        let simulation = Simulation::new().failing(GET_STRING, When::Nth(2), 0x0502);
        let source = marks(simulation, SAMPLE.gl.version);
        assert_eq!(count(&source), Ok(0));
        assert_eq!(source.simulation.unused_failures(), []);
    }

    #[test]
    fn a_failed_version_query_lists_nothing() {
        let simulation = Simulation::new().failing(GET_STRING, When::Always, 0x0502);
        let source = marks(simulation, SAMPLE.gl.version);
        assert_eq!(count(&source), Ok(0));
        assert_eq!(source.simulation.unused_failures(), []);
    }

    #[test]
    fn a_missing_mark_is_a_failure_and_not_an_empty_list() {
        let simulation = Simulation::new().failing(MAKE_CURRENT, When::Always, 0x3009);
        let source = marks(simulation, SAMPLE.gl.version);
        assert_eq!(
            count(&source),
            Err("simulated eglMakeCurrent failed: 0x3009".to_owned())
        );
        assert_calls(&source.simulation.log(), &[Row::fails(MAKE_CURRENT, "")]);
    }

    #[test]
    fn a_turn_that_never_comes_is_a_failure_and_makes_no_call() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let limit = Duration::from_millis(20);
        let context = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
        let part = Arc::new(GlPart::new(context.with_limit(limit)));
        let entered = part.context.enter().unwrap();
        let (listed, calls) = source
            .simulation
            .during(|| Arc::clone(&part).adapters().map(|list| list.adapters.len()));
        assert_eq!(
            listed,
            Err("timed out after 20ms waiting for the GL context".to_owned())
        );
        assert_calls(&calls, &[]);
        drop(entered);
        assert!(part.adapters().is_ok());
    }

    // GL-4
    #[test]
    fn listed_adapters_share_one_part_and_keep_its_source_alive() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let part = part(&source);
        let first = Arc::clone(&part).adapter().unwrap().unwrap();
        let second = Arc::clone(&part).adapter().unwrap().unwrap();
        assert!(Arc::ptr_eq(&first.part, &part));
        assert!(Arc::ptr_eq(&second.part, &part));
        // この試験と部品の 2 つだけが口を持つ。
        assert_eq!(Arc::strong_count(&source), 2);

        let alive = Arc::downgrade(&source);
        drop((source, part, first));
        assert!(alive.upgrade().is_some());
        drop(second);
        assert!(alive.upgrade().is_none());
    }

    // GL-1・GL-49
    #[test]
    fn the_adapter_belongs_to_gl_and_keeps_its_information() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let adapter = part(&source).adapter().unwrap().unwrap();
        let mut expected = AdapterInfo::new(BackendKind::Gl, DeviceType::Other);
        expected.name = InfoValue::Known("Simulated Renderer".to_owned());
        expected.vendor = InfoValue::Known(0);
        expected.driver_info = InfoValue::Known("4.6.0 Simulated".to_owned());
        let calls = source.simulation.log().len();
        assert_eq!(*adapter.info(), expected);
        // 情報を返すときは GL を呼ばない。
        assert_eq!(source.simulation.log().len(), calls);
    }

    #[test]
    fn the_adapter_answers_that_nothing_is_supported() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let adapter = part(&source).adapter().unwrap().unwrap();
        let unsupported = NOT_SUPPORTED;
        let key = FEATURE_SHADER_F16;
        assert_eq!(adapter.query(key), CapabilityLevel::Unsupported);
        assert_eq!(adapter.query_ex(key), unsupported);
        assert!(
            adapter
                .query_list(KeyList::Features)
                .iter()
                .all(|(_, row)| *row == unsupported)
        );
        assert_eq!(adapter.query_entries(key).key_query(), unsupported);
        assert_eq!(
            adapter
                .texture_format_features(TextureFormat::Rgba8Unorm)
                .format_query(),
            unsupported
        );
        let combination = SyncCombination {
            operation: SyncOperation::Barrier,
            scope: MemoryScope::Workgroup,
            order: MemoryOrder::AcqRel,
        };
        assert_eq!(
            adapter.query_sync_combination(combination).level,
            CapabilityLevel::Unsupported
        );
        assert_eq!(
            adapter.query_value(XLIMIT_SIMD_WIDTH).query().level,
            CapabilityLevel::Unsupported
        );
        assert_eq!(adapter.query_value(XLIMIT_SIMD_WIDTH).value(), None);
        assert_eq!(
            *adapter.limits(),
            LimitsTable {
                max_buffer_bytes: 0,
                max_dispatch_dims: [0, 0, 0],
                max_texture_size: 0,
            }
        );
    }

    #[test]
    fn the_adapter_fits_no_preference() {
        let source = marks(Simulation::new(), SAMPLE.gl.version);
        let adapter = part(&source).adapter().unwrap().unwrap();
        for preference in [PowerPreference::LowPower, PowerPreference::HighPerformance] {
            assert!(!adapter.fits(preference), "{preference:?}");
        }
    }

    /// 開く処理の最後に `errors` を読む口。
    fn opening(errors: &[u64]) -> Arc<SimulatedMarks> {
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::GenVertexArrays), &[1])
            .answering(Call::Gl(GlCall::GenBuffers), &[2])
            .answering(Call::Gl(GlCall::GenFramebuffers), &[3, 4])
            .answering(Call::Gl(GlCall::GetError), errors);
        marks(simulation, SAMPLE.gl.version)
    }

    fn create(adapter: &GlAdapter) -> Result<Box<dyn Device>, ContractError> {
        create_with(adapter, InstanceFlags::empty())
    }

    /// `flags` の instance の device を作る。
    fn create_with(
        adapter: &GlAdapter,
        flags: InstanceFlags,
    ) -> Result<Box<dyn Device>, ContractError> {
        let request = DeviceRequest {
            backend: BackendKind::Gl,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let context = PartContext {
            flags,
            memory_budget_thresholds: MemoryBudgetThresholds::default(),
            shader_log: ShaderLogOptions::default(),
        };
        adapter.create_device(request, context)
    }

    #[test]
    fn a_device_keeps_the_name_of_its_adapter() {
        let adapter = part(&opening(&[0])).adapter().unwrap().unwrap();
        let device = create(&adapter).unwrap();
        assert_eq!(device.diagnostics().adapter_name, "Simulated Renderer");
    }

    // TASK-2609
    #[test]
    fn an_auto_finish_fence_opens_no_device() {
        let source = opening(&[0]);
        let context = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
        let auto = Arc::new(GlPart::new(context).with_fence_behavior(GlFenceBehavior::AutoFinish));
        let list = Arc::clone(&auto).adapters().unwrap();
        assert_eq!(list.adapters.len(), 1);
        let refused = auto.adapter().unwrap().unwrap();
        assert_eq!(
            rejected_before_gl(&source.simulation, || create(&refused)),
            ContractError::Unsupported {
                op: "request(GL auto finish fence)",
                backend: BackendKind::Gl,
            }
        );
        // 同じ context でも、既定の指定なら開ける。
        let normal = part(&source).adapter().unwrap().unwrap();
        assert!(create(&normal).is_ok());
    }

    // GL-66
    #[test]
    fn forcing_the_debug_functions_on_mali_opens_no_device() {
        for (renderer, version, opens) in [
            (Some("Mali-G78"), "4.6.0", false),
            (Some("Mali-G78"), "3.3.0", false),
            (None, "4.6.0", false),
            (Some("Simulated Renderer"), "4.6.0", true),
            (Some("Simulated Renderer"), "3.3.0", true),
        ] {
            let mut source = opening(&[0]);
            let values = &mut Arc::get_mut(&mut source).unwrap().values;
            (values.renderer, values.version) = (renderer, Some(version));
            let forced = part(&source).adapter_with(DebugFns::ForceEnabled);
            let forced = forced.unwrap().unwrap();
            if opens {
                assert!(create(&forced).is_ok(), "{renderer:?} {version}");
                continue;
            }
            let error = rejected_before_gl(&source.simulation, || create(&forced));
            assert_eq!(
                error,
                ContractError::Unsupported {
                    op: "request(forced GL debug functions)",
                    backend: BackendKind::Gl,
                },
                "{renderer:?} {version}"
            );
            // 同じ context でも、ほかの指定なら開ける。
            let automatic = part(&source).adapter().unwrap().unwrap();
            assert!(create(&automatic).is_ok(), "{renderer:?} {version}");
        }
    }

    // GL-65・GL-67・GL-71
    #[test]
    fn a_device_sends_labels_by_the_choice_and_the_flags_with_the_same_calls() {
        let discard = InstanceFlags::DISCARD_HAL_LABELS;
        let mut seen: Vec<Vec<_>> = Vec::new();
        for (setting, flags, sends) in [
            (DebugFns::Auto, InstanceFlags::empty(), true),
            (DebugFns::Auto, discard.complement(), true),
            (DebugFns::Auto, discard, false),
            (DebugFns::Disabled, InstanceFlags::empty(), false),
        ] {
            let source = opening(&[0]);
            let adapter = part(&source).adapter_with(setting).unwrap().unwrap();
            let (device, calls) = source
                .simulation
                .during(|| create_with(&adapter, flags).unwrap());
            let device: &GlDevice = as_custom(&*device).unwrap();
            let label = device.labels.prepare("name").unwrap();
            assert_eq!(label.is_some(), sends, "{setting:?} {flags:?}");
            seen.push(calls);
        }
        // 開くときの GL の呼び出しは、どの組でも同じ。
        assert!(seen.iter().all(|calls| *calls == seen[0]));
    }

    #[test]
    fn a_device_of_an_unnamed_adapter_has_an_empty_name() {
        let mut source = opening(&[0]);
        Arc::get_mut(&mut source).unwrap().values.renderer = None;
        let adapter = part(&source).adapter().unwrap().unwrap();
        let device = create(&adapter).unwrap();
        assert_eq!(device.diagnostics().adapter_name, "");
    }

    // GL-57
    #[test]
    fn a_device_has_a_clear_program_only_for_an_affected_renderer() {
        for (renderer, programs) in [
            ("Mesa Intel(R) HD Graphics 520 (SKL GT2)", 1),
            ("Mesa Intel(R) HD Graphics 5500 (BDW GT2)", 0),
        ] {
            let mut source = opening(&[0]);
            let values = Arc::get_mut(&mut source).unwrap();
            values.values.renderer = Some(renderer);
            let simulation = std::mem::take(&mut values.simulation);
            values.simulation = simulation
                .answering(Call::Gl(GlCall::CreateShader), &[5, 6])
                .answering(Call::Gl(GlCall::GetShaderiv), &[1, 1])
                .answering(Call::Gl(GlCall::CreateProgram), &[7])
                .answering(Call::Gl(GlCall::GetProgramiv), &[1]);
            let adapter = part(&source).adapter().unwrap().unwrap();
            drop(create(&adapter).unwrap());
            for call in [GlCall::CreateProgram, GlCall::DeleteProgram] {
                let log = source.simulation.log();
                let count = log.iter().filter(|l| l.call == Call::Gl(call)).count();
                assert_eq!(count, programs, "{renderer} {}", call.function());
            }
        }
    }

    #[test]
    fn running_out_of_memory_ends_every_adapter_of_the_context() {
        let source = opening(&[0x0505, 0]);
        let part = part(&source);
        let first = Arc::clone(&part).adapter().unwrap().unwrap();
        let second = Arc::clone(&part).adapter().unwrap().unwrap();
        assert!(create(&first).is_err());
        // 後から列挙した adapter でも同じ。
        let third = part.adapter().unwrap().unwrap();
        for adapter in [first, second, third] {
            let (result, calls) = source.simulation.during(|| create(&adapter).map(|_| ()));
            assert_eq!(
                result,
                Err(ContractError::DeviceUnavailable(
                    "the GL context ran out of memory earlier".to_owned()
                ))
            );
            assert_calls(&calls, &[Row::passes(MAKE_CURRENT, "")]);
        }
    }
}

/// GL の模擬の部品と、ほかの背後実装の小さい部品を、束ねた instance に渡して確かめる。
#[cfg(test)]
mod bundled_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use fandhe_silicon_core::adapter::{AdapterOptions, DeviceType, no_adapters_found};
    use fandhe_silicon_core::backend_set::BackendSet;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::diagnostic_message::{DiagnosticMessage, LogKind};
    use fandhe_silicon_core::instance::{BackendError, Instance, InstanceDescriptor, SyncInstance};

    use super::super::checks::rejected_before_gl;
    use super::super::simulation::{Call, EglCall, GlCall, SimulatedMarks, Simulation, When};
    use super::super::values::{GlValues, SAMPLE};
    use super::*;
    use crate::instance::BundledInstance;
    use crate::instance::part::PartCtor;
    use fandhe_silicon_core::device::{DeviceOwnership, Profile};

    /// GL でない側の部品。自分と同じ中身の adapter を 1 つ返す。
    struct Metal(AdapterInfo);

    impl BackendPart for Metal {
        fn adapters(self: Arc<Self>) -> Result<PartList, String> {
            Ok(PartList {
                adapters: vec![Arc::new(Metal(self.0.clone()))],
                ..PartList::default()
            })
        }
    }

    impl Capabilities for Metal {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            unreachable!()
        }

        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
    }

    impl AdapterPart for Metal {
        fn info(&self) -> &AdapterInfo {
            &self.0
        }

        fn fits(&self, _: PowerPreference) -> bool {
            unreachable!()
        }

        fn create_device(
            &self,
            _: DeviceRequest,
            _: PartContext,
        ) -> Result<Box<dyn Device>, ContractError> {
            unreachable!()
        }
    }

    /// 束ねた instance と、GL の部品を作った回数。
    struct Bundle {
        instance: BundledInstance,
        gl_parts: Arc<AtomicUsize>,
    }

    /// Metal と GL を持つビルドで `requested` の instance を作る。`gl` が `Err` なら GL の部品を作れない。
    fn bundle(requested: BackendSet, gl: Result<&Arc<SimulatedMarks>, &'static str>) -> Bundle {
        let gl_parts = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&gl_parts);
        let source = gl.map(Arc::clone);
        let gl_ctor: Box<PartCtor> = Box::new(move |_| {
            count.fetch_add(1, Ordering::Relaxed);
            let source = Arc::clone(source.as_ref().map_err(|reason| (*reason).to_owned())?);
            Ok(Arc::new(GlPart::new(SharedContext::new(source))))
        });
        let metal_ctor: Box<PartCtor> = Box::new(|_| {
            let info = AdapterInfo::new(BackendKind::Metal, DeviceType::IntegratedGpu);
            Ok(Arc::new(Metal(info)))
        });
        let mut descriptor = InstanceDescriptor::default();
        descriptor.backends = requested;
        // 部品の順は列挙の順に効かないことを見るため、GL を先に渡す。
        let instance = BundledInstance::from_parts(
            &descriptor,
            BackendSet::METAL.union(BackendSet::GL),
            &[
                (BackendKind::Gl, &*gl_ctor),
                (BackendKind::Metal, &*metal_ctor),
            ],
        )
        .unwrap();
        Bundle { instance, gl_parts }
    }

    fn marks(simulation: Simulation, version: Option<&'static str>) -> Arc<SimulatedMarks> {
        Arc::new(SimulatedMarks {
            simulation,
            values: GlValues {
                version,
                ..SAMPLE.gl
            },
        })
    }

    fn supported() -> Arc<SimulatedMarks> {
        marks(Simulation::new(), SAMPLE.gl.version)
    }

    /// 列挙した adapter の背後実装の列と、列挙の失敗。
    fn listed(instance: &BundledInstance) -> (Vec<BackendKind>, Vec<BackendError>) {
        let list = instance.enumerate_adapters().unwrap();
        let backends = list
            .adapters
            .iter()
            .map(|adapter| adapter.info().backend)
            .collect();
        (backends, list.errors)
    }

    /// 条件を指定しないで選んだ adapter の背後実装。
    fn selected(instance: &BundledInstance) -> Result<BackendKind, ContractError> {
        instance
            .request_adapter(&AdapterOptions::default())
            .map(|adapter| adapter.info().backend)
    }

    fn unavailable(reason: &str) -> BackendError {
        BackendError::new(
            BackendKind::Gl,
            ContractError::DeviceUnavailable(reason.to_owned()),
        )
    }

    // GL-2
    #[test]
    fn a_set_without_gl_builds_lists_and_selects_no_gl() {
        let source = supported();
        let bundle = bundle(BackendSet::METAL, Ok(&source));
        assert_eq!(bundle.instance.backends(), BackendSet::METAL);
        assert_eq!(listed(&bundle.instance), (vec![BackendKind::Metal], vec![]));
        assert_eq!(selected(&bundle.instance), Ok(BackendKind::Metal));
        assert_eq!(bundle.gl_parts.load(Ordering::Relaxed), 0);
        assert_eq!(source.simulation.log(), []);
    }

    // GL-2
    #[test]
    fn a_gl_only_set_lists_the_gl_adapter_alone() {
        let source = supported();
        let bundle = bundle(BackendSet::GL, Ok(&source));
        assert_eq!(bundle.instance.backends(), BackendSet::GL);
        assert_eq!(listed(&bundle.instance), (vec![BackendKind::Gl], vec![]));
    }

    #[test]
    fn the_gl_adapter_is_listed_last() {
        let source = supported();
        let bundle = bundle(BackendSet::all(), Ok(&source));
        assert_eq!(
            listed(&bundle.instance),
            (vec![BackendKind::Metal, BackendKind::Gl], vec![])
        );
        assert_eq!(selected(&bundle.instance), Ok(BackendKind::Metal));
        assert_eq!(bundle.gl_parts.load(Ordering::Relaxed), 1);
    }

    // GL-4
    #[test]
    fn a_gl_part_that_cannot_be_built_leaves_the_others() {
        let bundle = bundle(BackendSet::all(), Err("boom"));
        assert_eq!(bundle.instance.backends(), BackendSet::METAL);
        assert_eq!(bundle.instance.backend_errors(), [unavailable("boom")]);
        assert_eq!(listed(&bundle.instance), (vec![BackendKind::Metal], vec![]));
        assert_eq!(selected(&bundle.instance), Ok(BackendKind::Metal));
    }

    // GL-4
    #[test]
    fn a_version_below_the_minimum_lists_no_gl_adapter_and_is_not_a_failure() {
        let source = marks(Simulation::new(), Some("3.2.0"));
        let both = bundle(BackendSet::all(), Ok(&source)).instance;
        assert_eq!(both.backends(), BackendSet::METAL.union(BackendSet::GL));
        assert_eq!(both.backend_errors(), []);
        assert_eq!(listed(&both), (vec![BackendKind::Metal], vec![]));
        let alone = bundle(BackendSet::GL, Ok(&source)).instance;
        assert_eq!(listed(&alone), (vec![], vec![]));
        assert_eq!(selected(&alone), Err(no_adapters_found(BackendKind::Gl)));
    }

    // GL-43・GL-44・GL-45
    #[test]
    fn the_reason_of_an_unlisted_adapter_is_a_warning() {
        let messages = |version| {
            let source = marks(Simulation::new(), version);
            let bundle = bundle(BackendSet::all(), Ok(&source));
            let list = bundle.instance.enumerate_adapters().unwrap();
            assert_eq!(list.errors, []);
            list.messages
        };
        let warning =
            |text: &str| DiagnosticMessage::from_log(BackendKind::Gl, LogKind::Warning, text);
        for (version, text) in [
            (
                "unknown",
                "Unable to parse OpenGL version: OpenGL version \"unknown\" does not contain 'ES'",
            ),
            ("3.2.0", "Returned GL context is 3.2, when 3.3+ is needed"),
            (
                "OpenGL ES 2.0",
                "Returned GLES context is 2.0, when 3.0+ was requested",
            ),
        ] {
            assert_eq!(messages(Some(version)), [warning(text)]);
        }
        assert_eq!(messages(SAMPLE.gl.version), []);
    }

    #[test]
    fn a_missing_mark_is_reported_with_the_other_adapters() {
        let simulation =
            Simulation::new().failing(Call::Egl(EglCall::MakeCurrent), When::Always, 0x3009);
        let source = marks(simulation, SAMPLE.gl.version);
        let bundle = bundle(BackendSet::all(), Ok(&source));
        assert_eq!(
            listed(&bundle.instance),
            (
                vec![BackendKind::Metal],
                vec![unavailable("simulated eglMakeCurrent failed: 0x3009")]
            )
        );
    }

    // TASK-2609
    #[test]
    fn the_debug_functions_of_the_descriptor_reach_the_device_creation() {
        const FORCED: GlDebugFns = GlDebugFns::ForceEnabled;
        const PLAIN: &str = "Simulated Renderer";
        for (setting, renderer, opens) in [
            (FORCED, Some("Mali-G78"), false),
            (FORCED, None, false),
            (FORCED, Some(PLAIN), true),
            (GlDebugFns::Auto, Some("Mali-G78"), true),
            (GlDebugFns::Auto, None, true),
            (GlDebugFns::Auto, Some(PLAIN), true),
            (GlDebugFns::Disabled, Some("Mali-G78"), true),
            (GlDebugFns::Disabled, None, true),
            (GlDebugFns::Disabled, Some(PLAIN), true),
        ] {
            let simulation = Simulation::new()
                .answering(Call::Gl(GlCall::GenVertexArrays), &[1])
                .answering(Call::Gl(GlCall::GenBuffers), &[2])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[3, 4])
                .answering(Call::Gl(GlCall::GetError), &[0]);
            let mut source = marks(simulation, SAMPLE.gl.version);
            Arc::get_mut(&mut source).unwrap().values.renderer = renderer;
            let for_part = Arc::clone(&source);
            let gl_ctor: Box<PartCtor> = Box::new(move |descriptor| {
                let context = SharedContext::new(Arc::clone(&for_part) as _);
                let part = GlPart::new(context).with_debug_fns(descriptor.gl.debug_fns);
                Ok(Arc::new(part))
            });
            let mut descriptor = InstanceDescriptor::default();
            descriptor.backends = BackendSet::GL;
            descriptor.gl.debug_fns = setting;
            let parts = [(BackendKind::Gl, &*gl_ctor)];
            let instance =
                BundledInstance::from_parts(&descriptor, BackendSet::GL, &parts).unwrap();
            let adapters = instance.enumerate_adapters().unwrap().adapters;
            assert_eq!(adapters.len(), 1, "{setting:?} {renderer:?}");
            let request = || {
                adapters[0].request_device(DeviceRequest {
                    backend: BackendKind::Gl,
                    profile: Profile::ComputeOnly,
                    ownership: DeviceOwnership::ProductIndependent,
                })
            };
            if opens {
                assert!(request().is_ok(), "{setting:?} {renderer:?}");
                continue;
            }
            assert_eq!(
                rejected_before_gl(&source.simulation, request),
                ContractError::Unsupported {
                    op: "request(forced GL debug functions)",
                    backend: BackendKind::Gl,
                },
                "{renderer:?}"
            );
        }
    }
}
