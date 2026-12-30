//! context の版・profile・シェーダー言語の版を読み、adapter を出してよいかを答える子モジュール（TASK-2603 のポインタ）。
//!
//! 版で決める context の設定（`FRAMEBUFFER_SRGB`）も置く。WGL と EGL の両方が呼ぶ。

#![forbid(unsafe_code)]

use std::fmt;

use super::gl::{Capability, Current, IntegerName, StringName};

/// 版の major と minor。
type Version = (u8, u8);

/// GLES と GLSL ES の版の前に付く字句。
const ES_MARK: &str = " ES ";
/// デスクトップの GL の下限。
const DESKTOP_MINIMUM: Version = (3, 3);
/// GLES の下限。
const ES_MINIMUM: Version = (3, 0);
/// profile を持つ最初のデスクトップの GL の版。
const PROFILE_MINIMUM: Version = (3, 2);
/// デスクトップの GLSL の版の上限。
const DESKTOP_GLSL_MAXIMUM: u16 = 450;
/// `GL_CONTEXT_CORE_PROFILE_BIT`。
const CORE_PROFILE_BIT: i32 = 0x1;

/// デスクトップの GL の profile。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ContextProfile {
    /// core。
    Core,
    /// compatibility。profile を問い合わせられなかったときもこの値になる。
    Compatibility,
    /// profile を持たない版（3.2 未満）。
    Legacy,
}

/// context の種類と版。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ContextVersion {
    /// デスクトップの GL。
    Desktop(Version, ContextProfile),
    /// GLES。
    Es(Version),
}

impl ContextVersion {
    /// `glMemoryBarrier` を持つ版か。GL 4.2 以上と GLES 3.1 以上。
    pub(super) fn has_memory_barriers(self) -> bool {
        match self {
            Self::Desktop(version, _) => version >= (4, 2),
            Self::Es(version) => version >= (3, 1),
        }
    }

    /// `glGetProgramResourceIndex` を持つ版か。GL 4.3 以上と GLES 3.1 以上。
    pub(super) fn has_program_interface_query(self) -> bool {
        match self {
            Self::Desktop(version, _) => version >= (4, 3),
            Self::Es(version) => version >= (3, 1),
        }
    }

    /// `glDispatchCompute` を持つ版か。GL 4.3 以上と GLES 3.1 以上。
    pub(super) fn has_compute_shaders(self) -> bool {
        match self {
            Self::Desktop(version, _) => version >= (4, 3),
            Self::Es(version) => version >= (3, 1),
        }
    }

    /// `glShaderStorageBlockBinding` を持つ版か。GL 4.3 以上で、GLES のどの版にも無い。
    pub(super) fn has_storage_block_binding(self) -> bool {
        match self {
            Self::Desktop(version, _) => version >= (4, 3),
            Self::Es(_) => false,
        }
    }
}

/// adapter を出せる context の版。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Supported {
    /// context の種類と版。
    pub(super) context: ContextVersion,
    /// シェーダー言語の版（major×100＋minor×10）。GLSL か GLSL ES かは `context` の種類で決まる。
    pub(super) shading_language: u16,
}

/// adapter を出さない理由。`Display` は英語の文で、字句は約束にしない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Rejection {
    /// `GL_VERSION` を読めない。中は読めなかった文字列で、値が無ければ `None`。
    Version(Option<String>),
    /// 版が下限に満たない。
    TooOld(ContextVersion),
    /// `GL_SHADING_LANGUAGE_VERSION` を読めない。中は読めなかった文字列で、値が無ければ `None`。
    ShadingLanguage(Option<String>),
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Version(None) => f.write_str("Unable to parse OpenGL version: no value"),
            Self::Version(Some(text)) if !text.contains(ES_MARK) => write!(
                f,
                "Unable to parse OpenGL version: OpenGL version {text:?} does not contain 'ES'"
            ),
            Self::Version(Some(text)) => write!(f, "Unable to parse OpenGL version: {text:?}"),
            Self::TooOld(ContextVersion::Desktop((major, minor), _)) => write!(
                f,
                "Returned GL context is {major}.{minor}, when 3.3+ is needed"
            ),
            Self::TooOld(ContextVersion::Es((major, minor))) => write!(
                f,
                "Returned GLES context is {major}.{minor}, when 3.0+ was requested"
            ),
            Self::ShadingLanguage(None) => {
                f.write_str("Unable to parse shading language version: no value")
            }
            Self::ShadingLanguage(Some(text)) => {
                write!(f, "Unable to parse shading language version: {text:?}")
            }
        }
    }
}

/// 版を読み、adapter を出せるならその値を、出せないなら理由を返す。
///
/// profile は、profile を持つデスクトップの版のときだけ問い合わせる。シェーダー言語の版は、下限を満たしたときだけ読む。
pub(super) fn examine(gl: &Current<'_>) -> Result<Supported, Rejection> {
    let text = gl.string(StringName::Version);
    let context = match text.as_deref().and_then(context_version) {
        Some((version, true)) => ContextVersion::Desktop(version, profile(gl, version)),
        Some((version, false)) => ContextVersion::Es(version),
        None => return Err(Rejection::Version(text)),
    };
    let supported = match context {
        ContextVersion::Desktop(version, _) => version >= DESKTOP_MINIMUM,
        ContextVersion::Es(version) => version >= ES_MINIMUM,
    };
    if !supported {
        return Err(Rejection::TooOld(context));
    }
    let text = gl.string(StringName::ShadingLanguageVersion);
    match text
        .as_deref()
        .and_then(|text| shading_language(context, text))
    {
        Some(shading_language) => Ok(Supported {
            context,
            shading_language,
        }),
        None => Err(Rejection::ShadingLanguage(text)),
    }
}

/// `GL_VERSION` の値から、下限を満たす context の種類と版を読む。profile は問い合わせず、デスクトップは `Legacy`。
pub(super) fn required_version(text: Option<String>) -> Result<ContextVersion, Rejection> {
    let context = match text.as_deref().and_then(context_version) {
        Some((version, true)) => ContextVersion::Desktop(version, ContextProfile::Legacy),
        Some((version, false)) => ContextVersion::Es(version),
        None => return Err(Rejection::Version(text)),
    };
    let supported = match context {
        ContextVersion::Desktop(version, _) => version >= DESKTOP_MINIMUM,
        ContextVersion::Es(version) => version >= ES_MINIMUM,
    };
    if supported {
        Ok(context)
    } else {
        Err(Rejection::TooOld(context))
    }
}

/// `version` のデスクトップの context の profile。
fn profile(gl: &Current<'_>, version: Version) -> ContextProfile {
    if version < PROFILE_MINIMUM {
        ContextProfile::Legacy
    } else if gl.integer(IntegerName::CONTEXT_PROFILE_MASK) & CORE_PROFILE_BIT != 0 {
        ContextProfile::Core
    } else {
        ContextProfile::Compatibility
    }
}

/// `GL_VERSION` の値から、版と、デスクトップの GL かを読む。デスクトップの形で読めなければ GLES として読み直す。
pub(super) fn context_version(text: &str) -> Option<(Version, bool)> {
    let desktop = major_minor(text).map(|version| (version, true));
    desktop.or_else(|| es_version(text).map(|version| (version, false)))
}

/// デスクトップの GL の版が 3.0 以上なら `FRAMEBUFFER_SRGB` を有効にする。
///
/// 3.0 から core に在り、拡張の名前が並ばないこともあるので、版で決める。関数の表の読み込みは 3.3 未満を断るので、
/// 読み込みの後ではデスクトップの GL の全部が当たる。有効にしないと、sRGB の描画先への書き込みは変換されない。
pub(super) fn enable_framebuffer_srgb(gl: &Current<'_>) {
    let version = gl.string(StringName::Version);
    if let Some(((3.., _), true)) = version.as_deref().and_then(context_version) {
        gl.enable(Capability::FramebufferSrgb);
    }
}

/// `context` のシェーダー言語の版。
fn shading_language(context: ContextVersion, text: &str) -> Option<u16> {
    let value = |(major, minor): Version| u16::from(major) * 100 + u16::from(minor) * 10;
    match context {
        ContextVersion::Desktop(..) => major_minor(text)
            .map(value)
            .map(|v| v.min(DESKTOP_GLSL_MAXIMUM)),
        ContextVersion::Es(_) => es_version(text).map(value),
    }
}

/// 最後の ` ES ` の後ろを読む。GLSL ES の `OpenGL ES GLSL ES 3.20` の形も読める。
fn es_version(text: &str) -> Option<Version> {
    let (_, rest) = text.rsplit_once(ES_MARK)?;
    major_minor(rest)
}

/// 先頭の `<major>.<minor>` を読む。続く `.<release>` と、空白の後ろのドライバーの文字列は見ない。
///
/// minor は、先頭が `0` なら 0、それ以外は末尾の `0` を除いた数（`3.10` は 3.1）。
fn major_minor(text: &str) -> Option<Version> {
    let mut parts = text.split(' ').next()?.split('.');
    let (major, minor) = (parts.next()?, parts.next()?);
    let major = number(major)?;
    if minor.starts_with('0') {
        // 数字だけの並びであることは、ほかの minor と同じに求める。
        return minor
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then_some((major, 0));
    }
    Some((major, number(minor.trim_end_matches('0'))?))
}

/// ASCII の数字だけの並びを読む。空・符号つき・桁あふれは `None`。
fn number(digits: &str) -> Option<u8> {
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::super::checks::{Row, assert_calls};
    use super::super::simulation::{Call, GlCall, NoContext, Simulation, When};
    use super::super::values::{GlValues, SAMPLE};
    use super::*;

    const GET_STRING: Call = Call::Gl(GlCall::GetString);
    const GET_INTEGER: Call = Call::Gl(GlCall::GetIntegerv);
    const VERSION: Row<'_> = Row::passes(GET_STRING, "Version");
    const PROFILE: Row<'_> = Row::passes(GET_INTEGER, "0x9126");
    const SHADING: Row<'_> = Row::passes(GET_STRING, "ShadingLanguageVersion");

    /// 版の文字列・シェーダー言語の版の文字列・profile の値を返す模擬で `examine` を呼ぶ。
    fn run(
        simulation: &Simulation,
        version: Option<&'static str>,
        shading: Option<&'static str>,
        mask: &'static [(IntegerName, i32)],
    ) -> Result<Supported, Rejection> {
        let values = GlValues {
            version,
            shading_language_version: shading,
            integers: mask,
            ..SAMPLE.gl
        };
        examine(&Current::simulated(
            simulation,
            &values,
            Box::new(NoContext),
        ))
    }

    /// `version` だけを替えて呼ぶ。シェーダー言語の版は、版の種類に合うものを返す。
    fn context_of(version: Option<&'static str>) -> Result<ContextVersion, Rejection> {
        let es = version.is_some_and(|text| text.starts_with("OpenGL ES"));
        let shading = if es { "OpenGL ES GLSL ES 3.00" } else { "3.30" };
        let simulation = Simulation::new();
        run(&simulation, version, Some(shading), SAMPLE.gl.integers).map(|found| found.context)
    }

    fn desktop(major: u8, minor: u8) -> ContextVersion {
        let profile = if (major, minor) < (3, 2) {
            ContextProfile::Legacy
        } else {
            ContextProfile::Core
        };
        ContextVersion::Desktop((major, minor), profile)
    }

    fn es(major: u8, minor: u8) -> ContextVersion {
        ContextVersion::Es((major, minor))
    }

    // GL-42・GL-44・GL-45
    #[test]
    fn versions_are_read_and_judged_against_the_minimum() {
        let table: &[(&str, ContextVersion, bool)] = &[
            // デスクトップ
            ("2.1", desktop(2, 1), false),
            ("3.1.0", desktop(3, 1), false),
            ("3.10", desktop(3, 1), false),
            ("3.03", desktop(3, 0), false),
            ("3.2.0", desktop(3, 2), false),
            ("3.2.9", desktop(3, 2), false),
            ("3.3", desktop(3, 3), true),
            ("3.3.0", desktop(3, 3), true),
            ("3.3.0 Mesa 24.0", desktop(3, 3), true),
            ("3.3 (Core Profile) Simulated", desktop(3, 3), true),
            ("3.3.x", desktop(3, 3), true),
            ("3.30", desktop(3, 3), true),
            ("3.300", desktop(3, 3), true),
            ("4.0", desktop(4, 0), true),
            ("4.6.0 Simulated", desktop(4, 6), true),
            // デスクトップの形で読めれば、後ろの ES は見ない。
            ("4.6.0 Simulated ES 2.0", desktop(4, 6), true),
            // ES
            ("OpenGL ES 2.0", es(2, 0), false),
            ("OpenGL ES 2.9", es(2, 9), false),
            ("OpenGL ES 3.0", es(3, 0), true),
            ("OpenGL ES 3.10", es(3, 1), true),
            ("OpenGL ES 3.2 Simulated", es(3, 2), true),
            // 最後の ES の後ろを読む。
            ("OpenGL ES 2.0 on ES 3.1", es(3, 1), true),
            ("OpenGL ES 3.1 on ES 2.0", es(2, 0), false),
        ];
        for &(input, context, listed) in table {
            let expected = if listed {
                Ok(context)
            } else {
                Err(Rejection::TooOld(context))
            };
            assert_eq!(context_of(Some(input)), expected, "input: {input:?}");
        }
    }

    // GL-43
    #[test]
    fn an_unreadable_version_is_rejected() {
        let table: &[&str] = &[
            "",
            " ",
            "unknown",
            "3",
            "4.",
            ".3",
            "+4.6",
            "4.+6",
            "4.6x",
            "4.0x",
            "x.6",
            "4,6",
            " 4.6",
            "256.0",
            "4.256",
            "4294967296.0",
            "OpenGL ES",
            "OpenGL ES ",
            "OpenGL ES 3",
            "OpenGL ES 256.0",
            "OpenGL ES-CM 1.1",
            "OpenGL ES 3.2 on ES unknown",
        ];
        for &input in table {
            let simulation = Simulation::new();
            assert_eq!(
                run(&simulation, Some(input), Some("4.60"), &[]),
                Err(Rejection::Version(Some(input.to_owned()))),
                "input: {input:?}"
            );
            assert_calls(&simulation.log(), &[VERSION]);
        }
        let simulation = Simulation::new();
        assert_eq!(
            run(&simulation, None, Some("4.60"), &[]),
            Err(Rejection::Version(None))
        );
        assert_calls(&simulation.log(), &[VERSION]);
    }

    // GL-46
    #[test]
    fn the_profile_is_asked_only_where_it_exists_and_changes_no_decision() {
        const MASK: IntegerName = IntegerName::CONTEXT_PROFILE_MASK;
        const CORE: &[(IntegerName, i32)] = &[(MASK, 0x1)];
        const COMPATIBILITY: &[(IntegerName, i32)] = &[(MASK, 0x2)];
        const NOTHING: &[(IntegerName, i32)] = &[(MASK, 0)];
        // 表に無い整数を問い合わせると、模擬が試験を失敗させる。
        const UNLISTED: &[(IntegerName, i32)] = &[];

        for (mask, profile) in [
            (CORE, ContextProfile::Core),
            (COMPATIBILITY, ContextProfile::Compatibility),
            (NOTHING, ContextProfile::Compatibility),
        ] {
            let simulation = Simulation::new();
            assert_eq!(
                run(&simulation, Some("3.2.0"), Some("1.50"), mask),
                Err(Rejection::TooOld(ContextVersion::Desktop((3, 2), profile)))
            );
            assert_calls(&simulation.log(), &[VERSION, PROFILE]);

            let simulation = Simulation::new();
            assert_eq!(
                run(&simulation, Some("3.3.0"), Some("3.30"), mask),
                Ok(Supported {
                    context: ContextVersion::Desktop((3, 3), profile),
                    shading_language: 330,
                })
            );
            assert_calls(&simulation.log(), &[VERSION, PROFILE, SHADING]);
        }

        let simulation = Simulation::new();
        assert_eq!(
            run(&simulation, Some("3.1.0"), Some("1.40"), UNLISTED),
            Err(Rejection::TooOld(ContextVersion::Desktop(
                (3, 1),
                ContextProfile::Legacy
            )))
        );
        assert_calls(&simulation.log(), &[VERSION]);

        let simulation = Simulation::new();
        assert_eq!(
            run(
                &simulation,
                Some("OpenGL ES 3.2"),
                Some("OpenGL ES GLSL ES 3.20"),
                UNLISTED
            ),
            Ok(Supported {
                context: es(3, 2),
                shading_language: 320,
            })
        );
        assert_calls(&simulation.log(), &[VERSION, SHADING]);
    }

    // GL-46
    #[test]
    fn a_failed_profile_query_still_lists_the_context() {
        let simulation = Simulation::new().failing(GET_INTEGER, When::Always, 0x0500);
        assert_eq!(
            run(&simulation, Some("4.6.0"), Some("4.50"), SAMPLE.gl.integers),
            Ok(Supported {
                context: ContextVersion::Desktop((4, 6), ContextProfile::Compatibility),
                shading_language: 450,
            })
        );
        assert_eq!(simulation.unused_failures(), []);
    }

    /// `version` の context で、シェーダー言語の版の文字列ごとの値を照らす。`None` は読めない。
    fn check_shading(version: &'static str, table: &[(Option<&'static str>, Option<u16>)]) {
        for &(input, expected) in table {
            let simulation = Simulation::new();
            let found = run(&simulation, Some(version), input, SAMPLE.gl.integers);
            assert_eq!(
                found.map(|found| found.shading_language),
                expected.ok_or(Rejection::ShadingLanguage(input.map(str::to_owned))),
                "input: {input:?}"
            );
            assert_eq!(simulation.log().last().map(Row::from), Some(SHADING));
        }
    }

    // GL-47
    #[test]
    fn the_desktop_shading_language_is_capped_at_450() {
        check_shading(
            "4.6.0",
            &[
                (Some("1.50"), Some(150)),
                (Some("3.30"), Some(330)),
                (Some("4.40 NVIDIA"), Some(440)),
                (Some("4.50"), Some(450)),
                (Some("4.60"), Some(450)),
                (Some("4.60.8 Simulated"), Some(450)),
                (Some("255.255"), Some(450)),
                (Some("OpenGL ES GLSL ES 3.20"), None),
                (Some("unknown"), None),
                (Some("4"), None),
                (Some(""), None),
                (None, None),
            ],
        );
    }

    // GL-48
    #[test]
    fn the_es_shading_language_is_used_as_is() {
        check_shading(
            "OpenGL ES 3.2",
            &[
                (Some("OpenGL ES GLSL ES 1.00"), Some(100)),
                (Some("OpenGL ES GLSL ES 3.00"), Some(300)),
                (Some("OpenGL ES GLSL ES 3.20"), Some(320)),
                (Some("OpenGL ES GLSL ES 4.60 Simulated"), Some(460)),
                (Some("OpenGL ES GLSL ES 255.255"), Some(28_050)),
                (Some("3.20"), None),
                (Some("OpenGL ES GLSL ES"), None),
                (Some("OpenGL ES GLSL ES unknown"), None),
                (None, None),
            ],
        );
    }

    // GL-43・GL-44・GL-45
    #[test]
    fn each_rejection_has_its_own_sentence() {
        let text = |text: &str| Some(text.to_owned());
        for (rejection, sentence) in [
            (
                Rejection::Version(None),
                "Unable to parse OpenGL version: no value",
            ),
            (
                Rejection::Version(text("unknown")),
                "Unable to parse OpenGL version: OpenGL version \"unknown\" does not contain 'ES'",
            ),
            (
                Rejection::Version(text("OpenGL ES x")),
                "Unable to parse OpenGL version: \"OpenGL ES x\"",
            ),
            (
                Rejection::TooOld(desktop(3, 2)),
                "Returned GL context is 3.2, when 3.3+ is needed",
            ),
            (
                Rejection::TooOld(es(2, 0)),
                "Returned GLES context is 2.0, when 3.0+ was requested",
            ),
            (
                Rejection::ShadingLanguage(None),
                "Unable to parse shading language version: no value",
            ),
            (
                Rejection::ShadingLanguage(text("x\n")),
                "Unable to parse shading language version: \"x\\n\"",
            ),
        ] {
            assert_eq!(rejection.to_string(), sentence);
        }
    }

    // GL-38
    #[test]
    fn framebuffer_srgb_is_enabled_by_the_version_of_a_desktop_context() {
        for (version, enabled) in [
            (Some("4.6.0 vendor"), true),
            (Some("3.3"), true),
            (Some("3.0"), true),
            (Some("2.1"), false),
            (Some("OpenGL ES 3.2"), false),
            (None, false),
        ] {
            let values = GlValues {
                version,
                extensions: &[],
                ..SAMPLE.gl
            };
            let simulation = crate::backend_gl::simulation::Simulation::new();
            let current = Current::simulated(&simulation, &values, Box::new(NoContext));
            enable_framebuffer_srgb(&current);
            let calls: Vec<_> = simulation
                .log()
                .into_iter()
                .filter(|logged| logged.call == Call::Gl(GlCall::Enable))
                .map(|logged| logged.args)
                .collect();
            let expected: &[&str] = if enabled { &["0x8DB9"] } else { &[] };
            assert_eq!(calls, expected, "{version:?}");
        }
    }
}
