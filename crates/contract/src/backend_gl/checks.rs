//! 模擬が受けた GL・EGL・WGL の呼び出しを照らす道具。試験のビルドにだけ在る。
//!
//! 呼び出しの列は、名前・引数・失敗したかの 3 つを 1 行にした表と、行の数と順番も含めて照らす。

#![forbid(unsafe_code)]

use std::fmt;

use super::simulation::{Call, Logged};

/// 期待の表の 1 行。呼び出し 1 回に当たる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Row<'a> {
    call: Call,
    args: &'a str,
    failed: bool,
}

impl<'a> Row<'a> {
    /// 失敗を差し込んでいない呼び出しの行。
    pub(super) const fn passes(call: Call, args: &'a str) -> Self {
        Self {
            call,
            args,
            failed: false,
        }
    }

    /// 差し込んだ失敗が当たった呼び出しの行。
    pub(super) const fn fails(call: Call, args: &'a str) -> Self {
        Self {
            call,
            args,
            failed: true,
        }
    }
}

impl<'a> From<&'a Logged> for Row<'a> {
    fn from(logged: &'a Logged) -> Self {
        Self {
            call: logged.call,
            args: &logged.args,
            failed: logged.failed,
        }
    }
}

/// `関数の名前(引数)` と書き、失敗の行には ` (failed)` を足す。
impl fmt::Display for Row<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let suffix = if self.failed { " (failed)" } else { "" };
        write!(f, "{}({}){suffix}", self.call.function(), self.args)
    }
}

/// 呼び出しの列を表と照らした結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CallComparison {
    /// 最初に食い違った行の説明。一致したときは `None`。
    mismatch: Option<String>,
}

impl CallComparison {
    /// 行の数・順番・中身が全部同じか。
    pub(super) fn is_match(&self) -> bool {
        self.mismatch.is_none()
    }
}

/// 受けた呼び出しの列を、期待の表と照らす。
pub(super) fn compare_calls(actual: &[Logged], expected: &[Row<'_>]) -> CallComparison {
    let show = |row: Option<Row<'_>>| row.map_or("nothing".to_string(), |row| row.to_string());
    let mismatch = (0..actual.len().max(expected.len())).find_map(|index| {
        let got = actual.get(index).map(Row::from);
        let want = expected.get(index).copied();
        (got != want).then(|| {
            let (want, got) = (show(want), show(got));
            format!("call {index}: expected {want}, got {got}")
        })
    });
    CallComparison { mismatch }
}

/// 受けた呼び出しの列が期待の表と違えば、最初に食い違った行を示して panic する。
#[track_caller]
pub(super) fn assert_calls(actual: &[Logged], expected: &[Row<'_>]) {
    if let Some(mismatch) = compare_calls(actual, expected).mismatch {
        panic!("{mismatch}");
    }
}

#[cfg(test)]
mod tests {
    use super::super::gl::{Current, IntegerName, StringName};
    use super::super::simulation::{EglCall, GlCall, NoContext, Simulation, When};
    use super::super::values::SAMPLE;
    use super::*;

    const STRING: Call = Call::Gl(GlCall::GetString);
    const INTEGER: Call = Call::Gl(GlCall::GetIntegerv);

    const EXPECTED: [Row<'static>; 3] = [
        Row::passes(STRING, "Version"),
        Row::fails(INTEGER, "0x0D33"),
        Row::passes(STRING, "Vendor"),
    ];

    /// `EXPECTED` のとおりに `gl` の関数を呼び、受けた呼び出しを返す。
    fn recorded() -> Vec<Logged> {
        let simulation = Simulation::new().failing(INTEGER, When::Always, 0x0500);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(NoContext));
        let _ = gl.string(StringName::Version);
        let _ = gl.integer(IntegerName::MAX_TEXTURE_SIZE);
        let _ = gl.string(StringName::Vendor);
        simulation.log()
    }

    #[test]
    fn the_calls_of_the_gl_functions_match_the_table() {
        assert_calls(&recorded(), &EXPECTED);
        assert!(compare_calls(&recorded(), &EXPECTED).is_match());
        assert!(compare_calls(&[], &[]).is_match());
    }

    #[test]
    fn every_kind_of_difference_is_shown() {
        let [version, integer, vendor] = EXPECTED;
        let create = Row::passes(Call::Egl(EglCall::CreateContext), "Version");
        for (expected, message) in [
            // 名前・引数・失敗の有無。
            (
                vec![create, integer, vendor],
                "call 0: expected eglCreateContext(Version), got glGetString(Version)",
            ),
            (
                vec![version, integer, Row::passes(STRING, "Renderer")],
                "call 2: expected glGetString(Renderer), got glGetString(Vendor)",
            ),
            (
                vec![version, Row::passes(INTEGER, "0x0D33"), vendor],
                "call 1: expected glGetIntegerv(0x0D33), got glGetIntegerv(0x0D33) (failed)",
            ),
            // 順番と数。
            (
                vec![version, vendor, integer],
                "call 1: expected glGetString(Vendor), got glGetIntegerv(0x0D33) (failed)",
            ),
            (
                vec![version, integer],
                "call 2: expected nothing, got glGetString(Vendor)",
            ),
            (
                vec![version, integer, vendor, vendor],
                "call 3: expected glGetString(Vendor), got nothing",
            ),
        ] {
            let comparison = compare_calls(&recorded(), &expected);
            assert!(!comparison.is_match());
            assert_eq!(comparison.mismatch.as_deref(), Some(message));
        }
    }

    #[test]
    #[should_panic(expected = "call 0: expected nothing, got glGetString(Version)")]
    fn an_unexpected_call_panics() {
        assert_calls(&recorded(), &[]);
    }

    #[test]
    fn only_the_calls_of_the_operation_are_returned() {
        let simulation = Simulation::new();
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(NoContext));
        let _ = gl.string(StringName::Version);
        let (vendor, calls) = simulation.during(|| gl.string(StringName::Vendor));
        assert_eq!(vendor.as_deref(), Some("Simulated"));
        assert_calls(&calls, &[Row::passes(STRING, "Vendor")]);
        assert_eq!(simulation.during(|| ()), ((), vec![]));
    }
}
