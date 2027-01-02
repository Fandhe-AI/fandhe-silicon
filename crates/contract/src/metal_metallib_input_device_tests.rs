//! `PipelineInput::Metallib` に壊れた中身・別の種類の中身を渡したときの値と、ファイルのパスを受ける口との一致を調べる
//! 試験と、その device に触らない部品（TASK-1680 のポインタ）。
//!
//! 壊れた中身は子のプロセスに読ませる。子は 1 件ごとに始めと結果を報告のファイルに書き、途中で異常終了したら、
//! 親がその 1 件を「異常終了した」と記録して残りを新しい子で続ける。全部の行を出し、後片付けをしてから判定する。

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::Path;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineHandle;

use crate::metal_broken_artifact_device_tests::{Breakage, break_with};

/// 子が処理する件の名前を `,` でつないだ環境変数。
const CASES_ENV: &str = "FANDHE_METALLIB_INPUT_CASES";
/// 子が書く報告のファイルのパスの環境変数。
const REPORT_ENV: &str = "FANDHE_METALLIB_INPUT_REPORT";

/// 1 つの子に渡す件の数の上限。時間の上限は子ごとに数えるので、件の合計が増えても 1 件に使える時間は減らない。
const CASES_PER_CHILD: usize = 16;

/// 件を渡す作成の口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Entry {
    /// `create_pipeline`。
    Plain,
    /// `create_pipeline_checked`。
    Checked,
    /// `create_pipeline_with_validation` の `Enabled`。
    Validated,
    /// `create_pipeline_checked_with_validation` の `Enabled`。
    ValidatedChecked,
    /// キャッシュの入れ物を渡した `create_pipeline_reported`。
    Cached,
}

impl Entry {
    const ALL: [Self; 5] = [
        Self::Plain,
        Self::Checked,
        Self::Validated,
        Self::ValidatedChecked,
        Self::Cached,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Checked => "checked",
            Self::Validated => "validated",
            Self::ValidatedChecked => "validated-checked",
            Self::Cached => "cached",
        }
    }
}

/// 1 件。`file` の中身と入口名 `entry` を、`via` の口に渡す。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Case {
    file: String,
    entry: String,
    via: Entry,
}

impl Case {
    fn name(&self) -> String {
        format!("{}/{}/{}", self.via.name(), self.entry, self.file)
    }

    fn parse(name: &str) -> Option<Self> {
        let mut parts = name.split('/');
        let via = parts.next()?;
        let via = Entry::ALL.into_iter().find(|e| e.name() == via)?;
        let (entry, file) = (parts.next()?, parts.next()?);
        parts.next().is_none().then(|| Self {
            file: file.into(),
            entry: entry.into(),
            via,
        })
    }
}

/// 1 件の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    /// パイプラインができた。
    Built,
    /// `ArtifactRejected`。
    Rejected { kind: String, reason: String },
    /// `InvalidArgument`。
    Invalid(String),
    /// ほかの値・子が見つけた食い違い。
    Other(String),
    /// 値が返る前に子が終わった。
    Ended(String),
}

/// 改行とタブを、行の書式を崩さない形にする。
fn one_line(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

impl Outcome {
    fn from_result(result: &Result<PipelineHandle, ContractError>) -> Self {
        match result {
            Ok(_) => Self::Built,
            Err(ContractError::ArtifactRejected { kind, reason }) => Self::Rejected {
                kind: one_line(kind),
                reason: one_line(reason),
            },
            Err(ContractError::InvalidArgument(message)) => Self::Invalid(one_line(message)),
            Err(other) => Self::Other(one_line(&format!("{other:?}"))),
        }
    }

    fn render(&self) -> String {
        match self {
            Self::Built => "built\t\t".into(),
            Self::Rejected { kind, reason } => format!("rejected\t{kind}\t{reason}"),
            Self::Invalid(text) => format!("invalid\t\t{text}"),
            Self::Other(text) => format!("other\t\t{text}"),
            Self::Ended(text) => format!("ended\t\t{text}"),
        }
    }

    /// 子の報告の行から読む。`ended` は親だけが作るので受けない。
    fn parse(line: &str) -> Option<Self> {
        let mut parts = line.splitn(3, '\t');
        let (name, kind, text) = (parts.next()?, parts.next()?, parts.next()?);
        match name {
            "built" => Some(Self::Built),
            "rejected" => Some(Self::Rejected {
                kind: kind.into(),
                reason: text.into(),
            }),
            "invalid" => Some(Self::Invalid(text.into())),
            "other" => Some(Self::Other(text.into())),
            _ => None,
        }
    }
}

/// 1 件に求める結果。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Expect {
    /// パイプラインができる。
    Built,
    /// `metallib` か `compute-pipeline` の `ArtifactRejected`。
    Rejected,
    /// 理由の文まで決まった `metallib` の `ArtifactRejected`。
    RejectedWith(String),
    /// 読めることも断られることもある。できるか、`ArtifactRejected`・`InvalidArgument` で返る。
    AnyValue,
}

/// `outcome` が `expect` と食い違うときの説明。`hidden` のどれかが文に出ていても食い違いとする。
fn problem(expect: &Expect, outcome: &Outcome, hidden: &[&str]) -> Option<String> {
    let artifact = |kind: &str| matches!(kind, "metallib" | "compute-pipeline");
    let matches = match (expect, outcome) {
        (Expect::Built | Expect::AnyValue, Outcome::Built) => true,
        (Expect::Rejected | Expect::AnyValue, Outcome::Rejected { kind, .. }) => artifact(kind),
        (Expect::RejectedWith(expected), Outcome::Rejected { kind, reason }) => {
            kind == "metallib" && reason == expected
        }
        (Expect::AnyValue, Outcome::Invalid(_)) => true,
        _ => false,
    };
    let text = match outcome {
        Outcome::Built => "",
        Outcome::Rejected { reason, .. } => reason,
        Outcome::Invalid(text) | Outcome::Other(text) | Outcome::Ended(text) => text,
    };
    if !matches {
        return Some(format!("expected {expect:?}, got {outcome:?}"));
    }
    hidden
        .iter()
        .any(|word| text.contains(word))
        .then(|| "the message shows a temporary path".into())
}

/// 子の側。`names` を順に処理し、1 件ごとに始めの行と結果の行を `report` に足す。
fn run_cases(names: &[String], report: &Path, mut run: impl FnMut(&str) -> Outcome) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(report)
        .expect("open report");
    for name in names {
        writeln!(file, "start\t{name}").expect("write start");
        let outcome = run(name);
        writeln!(file, "done\t{name}\t{}", outcome.render()).expect("write done");
    }
}

/// 報告のファイルの文。無ければ空。
fn read_text(report: &Path) -> String {
    std::fs::read_to_string(report).unwrap_or_default()
}

/// 報告を、結果のそろった件と、始めだけがある最後の件に分ける。読めない行は飛ばす。
fn read_report(text: &str) -> (Vec<(String, Outcome)>, Option<String>) {
    let mut done = Vec::new();
    let mut open = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("start\t") {
            open = Some(name.to_string());
        } else if let Some((name, outcome)) = line
            .strip_prefix("done\t")
            .and_then(|rest| rest.split_once('\t'))
            && let Some(outcome) = Outcome::parse(outcome)
            && open.as_deref() == Some(name)
        {
            done.push((name.to_string(), outcome));
            open = None;
        }
    }
    (done, open)
}

/// 子を、件が無くなるまで起こす。`child` は残りの件の先頭から `CASES_PER_CHILD` 件までを渡されて子を 1 つ流し、終わり方と報告の文を返す。
///
/// 途中で終わった子の件は `Ended` にして、残りを次の子に渡す。返すのは集めた行と、件に結び付かない失敗。
fn collect(
    names: &[String],
    mut child: impl FnMut(&[String]) -> (Result<(), String>, String),
) -> (Vec<(String, Outcome)>, Option<String>) {
    let mut rows = Vec::new();
    while rows.len() < names.len() {
        let remaining = &names[rows.len()..];
        let remaining = &remaining[..remaining.len().min(CASES_PER_CHILD)];
        let (ended, report) = child(remaining);
        let (mut done, open) = read_report(&report);
        if let (Err(how), Some(name)) = (&ended, open) {
            done.push((name, Outcome::Ended(one_line(how))));
        } else if let Err(how) = ended {
            rows.extend(done);
            return (rows, Some(format!("a child failed between cases: {how}")));
        }
        if done.is_empty()
            || done.len() > remaining.len()
            || done.iter().zip(remaining).any(|((a, _), b)| a != b)
        {
            rows.extend(done);
            return (rows, Some("a child did not report its cases".into()));
        }
        rows.extend(done);
    }
    (rows, None)
}

/// 正しい `metallib` から作る、壊れた中身の一覧（ファイルの名前・中身・求める結果）。
fn corruptions(valid: &[u8]) -> Vec<(String, Vec<u8>, Expect)> {
    let len = valid.len();
    let flipped = |range: std::ops::Range<usize>| {
        let mut out = valid.to_vec();
        for byte in &mut out[range] {
            *byte ^= 0xff;
        }
        out
    };
    let mut out = Vec::new();
    for b in Breakage::ALL {
        let expect = match b {
            // 3 バイトだけを変えた中身は、読み込みを通ることがある。
            Breakage::FlipSparse => Expect::AnyValue,
            _ => Expect::Rejected,
        };
        let bytes = break_with(b, valid).expect("the valid library can be broken");
        out.push((b.name().to_string(), bytes, expect));
    }
    for cut in [1, 4, 16, 64, len / 4] {
        let bytes = valid[..cut].to_vec();
        out.push((format!("cut-at-{cut}"), bytes, Expect::Rejected));
    }
    for cut in [len * 3 / 4, len - 16, len - 1] {
        let bytes = valid[..cut].to_vec();
        out.push((format!("cut-at-{cut}"), bytes, Expect::AnyValue));
    }
    // 先頭の表の 8 バイトごと。大きさと位置の欄は、どれかの語に入る。
    for word in 0..16 {
        let bytes = flipped(word * 8..word * 8 + 8);
        out.push((format!("flip-word-{word}"), bytes, Expect::AnyValue));
    }
    for part in 0..16 {
        let at = len * part / 16;
        let bytes = flipped(at..at + 1);
        out.push((format!("flip-byte-{part}"), bytes, Expect::AnyValue));
    }
    out.push(("flip-tail".into(), flipped(len - 16..len), Expect::AnyValue));
    let mut grown = valid.to_vec();
    grown.extend([0xff; 4096]);
    out.push(("grown".into(), grown, Expect::AnyValue));
    out
}

/// 子の環境変数から件の名前の列を読む。変数が無ければ `None`。
fn cases_from(value: Option<&OsStr>) -> Option<Vec<String>> {
    let text = value?.to_str().expect("case names are UTF-8");
    Some(text.split(',').map(str::to_string).collect())
}

mod pure_tests {
    use super::*;
    use crate::metal_broken_artifact_device_tests::{RunError, Setting, child_command, run_child};
    use std::path::PathBuf;
    use std::time::Duration;

    const DUMMY_TEST_NAME: &str =
        "metal_metallib_input_device_tests::pure_tests::a_dummy_child_runs_its_cases";

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| n.to_string()).collect()
    }

    fn rejected(reason: &str) -> Outcome {
        Outcome::Rejected {
            kind: "metallib".into(),
            reason: reason.into(),
        }
    }

    #[test]
    fn case_names_and_outcomes_round_trip() {
        for via in Entry::ALL {
            let case = Case {
                file: "flip-head".into(),
                entry: "relu_f32".into(),
                via,
            };
            assert_eq!(Case::parse(&case.name()), Some(case));
        }
        for name in ["", "plain", "plain/a", "other/a/b", "plain/a/b/c"] {
            assert_eq!(Case::parse(name), None, "{name}");
        }
        for outcome in [
            Outcome::Built,
            rejected(&one_line("a\tb\nc\\d")),
            Outcome::Invalid("C2: x".into()),
            Outcome::Other("y".into()),
        ] {
            let line = outcome.render();
            assert!(!line.contains('\n'));
            assert_eq!(Outcome::parse(&line), Some(outcome));
        }
        assert_eq!(Outcome::parse(&Outcome::Ended("z".into()).render()), None);
    }

    #[test]
    fn a_result_keeps_its_kind_and_text_on_one_line() {
        let of = |error| Outcome::from_result(&Err(error));
        assert_eq!(
            Outcome::from_result(&Ok(PipelineHandle::__backend_new(1, 1))),
            Outcome::Built
        );
        assert_eq!(
            of(ContractError::ArtifactRejected {
                kind: "metallib",
                reason: "a\nb".into(),
            }),
            rejected("a\\nb")
        );
        assert_eq!(
            of(ContractError::InvalidArgument("C2: x".into())),
            Outcome::Invalid("C2: x".into())
        );
        assert!(matches!(
            of(ContractError::DeviceMismatch),
            Outcome::Other(_)
        ));
    }

    #[test]
    fn only_the_expected_values_pass() {
        let reason = "metallib loading failed: x";
        let all = [
            Outcome::Built,
            rejected(reason),
            Outcome::Invalid("C2: x".into()),
            Outcome::Other("BackendFailure".into()),
            Outcome::Ended("signal 6".into()),
        ];
        let passing = |expect: Expect| -> Vec<usize> {
            (0..all.len())
                .filter(|&i| problem(&expect, &all[i], &["/tmp/d"]).is_none())
                .collect()
        };
        assert_eq!(passing(Expect::Built), [0]);
        assert_eq!(passing(Expect::Rejected), [1]);
        assert_eq!(passing(Expect::RejectedWith(reason.into())), [1]);
        assert_eq!(passing(Expect::RejectedWith("other".into())), []);
        assert_eq!(passing(Expect::AnyValue), [0, 1, 2]);

        let kind = |kind: &str| Outcome::Rejected {
            kind: kind.into(),
            reason: reason.into(),
        };
        assert_eq!(
            problem(&Expect::Rejected, &kind("compute-pipeline"), &[]),
            None
        );
        for wrong in ["msl", "unsupported-input", "binary-archive"] {
            assert!(problem(&Expect::Rejected, &kind(wrong), &[]).is_some());
            assert!(problem(&Expect::AnyValue, &kind(wrong), &[]).is_some());
        }
        let shown = rejected("cannot open /tmp/d/library.metallib");
        assert!(problem(&Expect::Rejected, &shown, &["/tmp/d"]).is_some());
        assert!(problem(&Expect::AnyValue, &shown, &["/tmp/d"]).is_some());
    }

    /// 壊した中身は、どれも元と違い、名前が重ならない。
    #[test]
    fn corruptions_differ_from_the_valid_bytes_and_have_distinct_names() {
        let valid: Vec<u8> = (0..1000_u32).map(|i| (i % 251) as u8).collect();
        let made = corruptions(&valid);
        assert_eq!(made.len(), 47);
        let mut seen: Vec<&str> = made.iter().map(|(name, _, _)| name.as_str()).collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), made.len());
        for (name, bytes, expect) in &made {
            assert_ne!(bytes, &valid, "{name}");
            assert_ne!(expect, &Expect::Built, "{name}");
            assert!(!name.contains(['/', ',', '\t']), "{name}");
        }
        let must_reject = made.iter().filter(|(_, _, e)| *e == Expect::Rejected);
        assert_eq!(must_reject.count(), 9);
    }

    /// 途中で終わった子の件だけが `Ended` になり、残りは次の子が続ける。
    #[test]
    fn an_ended_child_marks_one_case_and_the_rest_go_on() {
        let all = names(&["a", "b", "c", "d"]);
        let mut given = Vec::new();
        let (rows, failure) = collect(&all, |rest| {
            given.push(rest.to_vec());
            if given.len() == 1 {
                let report = "start\ta\ndone\ta\tbuilt\t\t\nstart\tb\n";
                (Err("signal 6".into()), report.into())
            } else {
                let report = rest
                    .iter()
                    .map(|n| format!("start\t{n}\ndone\t{n}\tbuilt\t\t\n"))
                    .collect();
                (Ok(()), report)
            }
        });
        assert_eq!(failure, None);
        assert_eq!(given, [all.clone(), names(&["c", "d"])]);
        assert_eq!(
            rows,
            [
                ("a".to_string(), Outcome::Built),
                ("b".to_string(), Outcome::Ended("signal 6".into())),
                ("c".to_string(), Outcome::Built),
                ("d".to_string(), Outcome::Built),
            ]
        );
    }

    /// 1 つの子に渡す件は上限までで、終わった子の続きを次の子が受け取る。
    #[test]
    fn a_child_never_gets_more_cases_than_the_limit() {
        let all: Vec<String> = (0..CASES_PER_CHILD * 2 + 3)
            .map(|n| n.to_string())
            .collect();
        let mut given = Vec::new();
        let (rows, failure) = collect(&all, |rest| {
            given.push(rest.len());
            let report = rest
                .iter()
                .map(|n| format!("start\t{n}\ndone\t{n}\tbuilt\t\t\n"))
                .collect();
            (Ok(()), report)
        });
        assert_eq!(failure, None);
        assert_eq!(given, [CASES_PER_CHILD, CASES_PER_CHILD, 3]);
        assert!(rows.iter().map(|(name, _)| name).eq(&all));
    }

    /// 件に結び付かない失敗・報告の無い子・頼んでいない件の報告は、続けずに失敗として返る。
    #[test]
    fn a_child_without_a_matching_report_stops_the_collection() {
        let all = names(&["a", "b"]);
        for (ended, report, rows) in [
            (Err("exit 101".to_string()), "", 0),
            (Ok(()), "", 0),
            (Ok(()), "start\tb\ndone\tb\tbuilt\t\t\n", 1),
            (
                Err("signal 11".into()),
                "start\ta\ndone\ta\tbuilt\t\t\nstart\tb\ndone\tb\tbuilt\t\t\n",
                2,
            ),
        ] {
            let mut calls = 0;
            let (got, failure) = collect(&all, |_| {
                calls += 1;
                (ended.clone(), report.into())
            });
            assert_eq!(calls, 1, "{report}");
            assert_eq!(got.len(), rows, "{report}");
            assert!(failure.is_some(), "{report}");
        }
    }

    /// 本物の子の役。環境変数が無ければ何もしない。
    #[test]
    fn a_dummy_child_runs_its_cases() {
        let Some(list) = cases_from(std::env::var_os(CASES_ENV).as_deref()) else {
            return;
        };
        let report = PathBuf::from(std::env::var_os(REPORT_ENV).expect("report variable"));
        run_cases(&list, &report, |name| match name {
            "abort" => std::process::abort(),
            "panic" => panic!("the case panics"),
            _ => Outcome::Built,
        });
    }

    /// 本物の子が中断・panic しても、その件は「異常終了した」の行になり、後の件も流れる。
    #[test]
    fn a_real_child_that_aborts_leaves_its_row_and_the_rest_run() {
        let dir = crate::metal_broken_artifact_device_tests::ScratchDir::new("metallib-dummy")
            .expect("scratch directory");
        let exe = std::env::current_exe().expect("current exe");
        let all = names(&["first", "abort", "middle", "panic", "last"]);
        let mut children = 0;
        let (rows, failure) = collect(&all, |rest| {
            children += 1;
            let report = dir.path().join(format!("report-{children}"));
            let list = rest.join(",");
            let command = child_command(
                &exe,
                DUMMY_TEST_NAME,
                false,
                Setting::Normal,
                &[
                    (CASES_ENV, OsStr::new(&list)),
                    (REPORT_ENV, report.as_os_str()),
                ],
            );
            let ended = run_child(command, Duration::from_secs(60));
            (
                ended.map(drop).map_err(|e| ended_as(&e)),
                read_text(&report),
            )
        });
        assert_eq!(failure, None);
        assert_eq!(children, 3);
        let ended: Vec<bool> = rows
            .iter()
            .map(|(_, outcome)| matches!(outcome, Outcome::Ended(_)))
            .collect();
        assert_eq!(ended, [false, true, false, true, false]);
        assert_eq!(rows.len(), all.len());
    }

    #[test]
    fn the_way_a_child_ended_names_the_signal_or_the_code() {
        let failed = |code, signal| RunError::Failed {
            code,
            signal,
            last_stdout_line: Some("text".into()),
        };
        assert_eq!(ended_as(&failed(None, Some(6))), "ended by signal 6");
        assert_eq!(ended_as(&failed(Some(101), None)), "ended with code 101");
        assert_eq!(ended_as(&failed(None, None)), "ended without a code");
        assert_eq!(ended_as(&RunError::TimedOut), "did not end in time");
        assert_eq!(ended_as(&RunError::Spawn), "could not be run");
    }
}

/// 子の終わり方の文。子の出力は載せない。
fn ended_as(error: &crate::metal_broken_artifact_device_tests::RunError) -> String {
    use crate::metal_broken_artifact_device_tests::RunError;
    match error {
        RunError::Failed {
            signal: Some(signal),
            ..
        } => format!("ended by signal {signal}"),
        RunError::Failed {
            code: Some(code), ..
        } => format!("ended with code {code}"),
        RunError::Failed { .. } => "ended without a code".into(),
        RunError::TimedOut => "did not end in time".into(),
        RunError::Spawn | RunError::Wait => "could not be run".into(),
    }
}

/// device と Metal のツールチェーンの要る試験。
#[cfg(target_os = "macos")]
mod device {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    #[cfg(feature = "shader-validation")]
    use fandhe_silicon_core::execution::PipelineShaderValidation;
    use fandhe_silicon_core::execution::{
        Binding, BindingLayout, DType, MslMathMode, OperandSpec, PipelineInput,
    };
    use fandhe_silicon_core::memory::BufferUsage;
    use fandhe_silicon_core::parity::case_inputs::CaseId;
    use fandhe_silicon_core::pipeline_cache::{PipelineCacheDescriptor, PipelineCreationOptions};
    use fandhe_silicon_core::pipeline_input_kind::PipelineInputKind;

    use crate::backend_metal::MetalDeviceProvider;
    use crate::metal_broken_artifact_device_tests::{
        CHILD_LIMIT, METAL_COMPILE_ARGS, METALLIB_LINK_ARGS, SHADER_VALIDATION_ENV, ScratchDir,
        Setting, child_command, require_no_shader_validation, run_child, without_dir,
    };
    use crate::metal_options_parity_device_tests::{Kernel, plan};

    const CHILD_TEST_NAME: &str = "metal_metallib_input_device_tests::device::metallib_input_child";
    /// 子が読む成果物を置くディレクトリの環境変数。
    const DIR_ENV: &str = "FANDHE_METALLIB_INPUT_DIR";

    /// 種類の違う関数を持つ。function constant は宣言しない。
    const ENTRIES_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        struct Out { float4 position [[position]]; };\n\
        kernel void seven(device uint* out [[buffer(0)]]) { out[0] = 7u; }\n\
        vertex Out a_vertex(uint id [[vertex_id]]) { Out o; o.position = float4(float(id)); return o; }\n\
        fragment float4 a_fragment() { return float4(1.0f); }\n\
        [[visible]] uint a_visible(uint x) { return x + 1u; }\n";

    /// 必須の function constant を使う入口だけを持つ。通るはずの入口と同じソースに置かない。
    const NEEDS_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        constant uint NEEDED [[function_constant(0)]];\n\
        kernel void needs_constant(device uint* out [[buffer(0)]]) { out[0] = NEEDED; }\n";

    /// 省略可能な function constant を使う入口だけを持つ。
    const OPTIONAL_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        constant uint EXTRA [[function_constant(0)]];\n\
        constant bool HAS_EXTRA = is_function_constant_defined(EXTRA);\n\
        kernel void optional_constant(device uint* out [[buffer(0)]]) { out[0] = HAS_EXTRA ? EXTRA : 9u; }\n";

    /// 動的ライブラリにする、ほかのライブラリから呼ばれる関数だけのソース。
    const SHARED_MSL: &str = "#include <metal_stdlib>\n\
        using namespace metal;\n\
        [[visible]] uint shared_add(uint x) { return x + 1u; }\n";

    /// 基盤が作る一時の名前の頭。失敗の文と、子の一時の場所に残ってはならない。
    const SCRATCH_PREFIX: &str = "fandhe-silicon-";

    /// 理由の文まで決まった拒否。
    fn not_found(entry: &str) -> Expect {
        Expect::RejectedWith(format!(
            "entry point `{entry}` was not found in the metallib"
        ))
    }

    fn not_a_kernel(entry: &str) -> Expect {
        Expect::RejectedWith(format!("entry point `{entry}` is not a kernel function"))
    }

    fn request_device() -> Box<dyn Device> {
        MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .unwrap_or_else(|e| panic!("device request failed: {e:?}"))
    }

    /// `/usr/bin/xcrun` を流し、成功を確かめて標準出力を返す。失敗の文から `dir` のパスを除く。
    fn xcrun(what: &str, dir: &ScratchDir, args: &[&OsStr]) -> String {
        let out = Command::new("/usr/bin/xcrun")
            .args(args)
            .output()
            .expect("run xcrun");
        assert!(
            out.status.success(),
            "{what} failed: {}",
            without_dir(
                &String::from_utf8_lossy(&out.stderr),
                &dir.path().to_string_lossy()
            )
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn write_source(dir: &ScratchDir, name: &str, source: &str) -> PathBuf {
        let path = dir.path().join(format!("{name}.metal"));
        std::fs::write(&path, source).expect("write metal source");
        path
    }

    /// `source` から実行のライブラリを作り、パスを返す。
    fn build_library(dir: &ScratchDir, name: &str, source: &str) -> PathBuf {
        let metal = write_source(dir, name, source);
        let air = dir.path().join(format!("{name}.air"));
        let lib = dir.path().join(format!("{name}.metallib"));
        let mut args: Vec<&OsStr> = METAL_COMPILE_ARGS.iter().map(OsStr::new).collect();
        args.extend([air.as_os_str(), metal.as_os_str()]);
        xcrun("metal", dir, &args);
        let mut args: Vec<&OsStr> = METALLIB_LINK_ARGS.iter().map(OsStr::new).collect();
        args.extend([lib.as_os_str(), air.as_os_str()]);
        xcrun("metallib", dir, &args);
        lib
    }

    /// `SHARED_MSL` から動的ライブラリを作り、パスを返す。
    fn build_dynamic_library(dir: &ScratchDir) -> PathBuf {
        let metal = write_source(dir, "shared", SHARED_MSL);
        let lib = dir.path().join("shared.metallib");
        let mut args: Vec<&OsStr> = ["-sdk", "macosx", "metal", "-dynamiclib"]
            .iter()
            .map(OsStr::new)
            .collect();
        args.extend([metal.as_os_str(), OsStr::new("-o"), lib.as_os_str()]);
        args.extend(["-install_name", "shared.metallib"].iter().map(OsStr::new));
        xcrun("metal -dynamiclib", dir, &args);
        lib
    }

    /// 動的ライブラリを GPU の機械語にしたもののパスを返す。
    fn build_native_dynamic_library(dir: &ScratchDir) -> PathBuf {
        let ir = build_dynamic_library(dir);
        let lib = dir.path().join("shared-native.metallib");
        let config = ["-sdk", "macosx", "metal-config", "--native-arch-flags"]
            .iter()
            .chain(&["--gpu-family=metal3"])
            .map(OsStr::new)
            .collect::<Vec<_>>();
        let flags = xcrun("metal-config", dir, &config);
        let mut args: Vec<&OsStr> = ["-sdk", "macosx", "metal-tt"]
            .iter()
            .map(OsStr::new)
            .collect();
        args.extend([ir.as_os_str(), OsStr::new("-o"), lib.as_os_str()]);
        args.extend(flags.split_whitespace().map(OsStr::new));
        xcrun("metal-tt", dir, &args);
        lib
    }

    fn relu_plan() -> crate::metal_options_parity_device_tests::Plan {
        let input = CaseId::E2.input().expect("the relu case input");
        plan(&input).expect("the relu plan")
    }

    /// 子の役。`CASES_ENV` の件を順に公開の口へ渡し、報告を書く。変数が無ければ何もしない。
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn metallib_input_child() {
        let Some(names) = cases_from(std::env::var_os(CASES_ENV).as_deref()) else {
            return;
        };
        let dir = PathBuf::from(std::env::var_os(DIR_ENV).expect("directory variable"));
        let report = PathBuf::from(std::env::var_os(REPORT_ENV).expect("report variable"));
        let plan = relu_plan();
        let layout = BindingLayout::new(plan.layout());
        let device = request_device();
        let compute = device.compute().expect("compute ops");
        run_cases(&names, &report, |name| {
            let case = Case::parse(name).expect("case name");
            let bytes = std::fs::read(dir.join(&case.file)).expect("read artifact");
            let input = PipelineInput::Metallib {
                bytes: &bytes,
                entry_point: &case.entry,
            };
            let result = match case.via {
                Entry::Plain => compute.create_pipeline(input, &layout),
                Entry::Checked => compute.create_pipeline_checked(input, &layout, &plan.specs()),
                Entry::Cached => {
                    let cache = device
                        .pipeline_caches()
                        .expect("pipeline caches")
                        .create_cache(&PipelineCacheDescriptor::new())
                        .expect("create cache");
                    let mut options = PipelineCreationOptions::new();
                    options.cache = Some(&cache);
                    compute
                        .create_pipeline_reported(input, &layout, &options)
                        .map(|(pipeline, _)| pipeline)
                }
                #[cfg(feature = "shader-validation")]
                Entry::Validated => compute.create_pipeline_with_validation(
                    input,
                    &layout,
                    PipelineShaderValidation::Enabled,
                ),
                #[cfg(feature = "shader-validation")]
                Entry::ValidatedChecked => compute.create_pipeline_checked_with_validation(
                    input,
                    &layout,
                    &plan.specs(),
                    PipelineShaderValidation::Enabled,
                ),
                #[cfg(not(feature = "shader-validation"))]
                Entry::Validated | Entry::ValidatedChecked => {
                    return Outcome::Other("the entry is not built".into());
                }
            };
            let left = std::fs::read_dir(std::env::temp_dir())
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .any(|e| e.file_name().to_string_lossy().starts_with(SCRATCH_PREFIX));
            if left {
                return Outcome::Other("a temporary file is left".into());
            }
            Outcome::from_result(&result)
        });
    }

    /// `names` の件を処理する子を 1 つ、検証の設定 `setting` で流し、終わり方と報告の文を返す。子の一時の場所は `temporary`。
    fn run_input_child(
        setting: Setting,
        names: &[String],
        inputs: &Path,
        report: &Path,
        temporary: &Path,
    ) -> (Result<(), String>, String) {
        let exe = std::env::current_exe().expect("current exe");
        let list = names.join(",");
        let command = child_command(
            &exe,
            CHILD_TEST_NAME,
            true,
            setting,
            &[
                (CASES_ENV, OsStr::new(&list)),
                (DIR_ENV, inputs.as_os_str()),
                (REPORT_ENV, report.as_os_str()),
                ("TMPDIR", temporary.as_os_str()),
            ],
        );
        let ended = run_child(command, CHILD_LIMIT);
        (ended.map(drop).map_err(|e| ended_as(&e)), read_text(report))
    }

    /// `files` の中身を書いて、2 つの作成の口に 1 件ずつ渡す子を流し、全部の行を出してから判定する。
    /// 最初と最後に正しい中身の件を足す。
    fn observe(dir: ScratchDir, valid: &[u8], files: Vec<(String, String, Vec<u8>, Expect)>) {
        let relu = Kernel::Relu.entry().to_string();
        let mut all = vec![("valid".into(), relu.clone(), valid.to_vec(), Expect::Built)];
        all.extend(files);
        all.push(("valid-again".into(), relu, valid.to_vec(), Expect::Built));
        let inputs = dir.path().join("inputs");
        std::fs::create_dir(&inputs).expect("create input directory");
        let mut names = Vec::new();
        let mut expected = Vec::new();
        for (file, entry, bytes, expect) in all {
            std::fs::write(inputs.join(&file), bytes).expect("write artifact");
            for via in [Entry::Plain, Entry::Checked] {
                let case = Case {
                    file: file.clone(),
                    entry: entry.clone(),
                    via,
                };
                names.push(case.name());
                expected.push(expect.clone());
            }
        }
        let mut children = 0;
        let (rows, failure) = collect(&names, |rest| {
            children += 1;
            // 子の一時の場所は子ごとに新しく作る。異常終了した子の残りを、次の子が自分のものと取り違えない。
            let temporary = dir.path().join(format!("child-{children}"));
            std::fs::create_dir(&temporary).expect("create child directory");
            let report = dir.path().join(format!("report-{children}"));
            run_input_child(Setting::Normal, rest, &inputs, &report, &temporary)
        });
        let dir_text = dir.path().to_string_lossy().into_owned();
        let mut problems = Vec::new();
        for ((name, outcome), expect) in rows.iter().zip(&expected) {
            let line = without_dir(&outcome.render(), &dir_text).replace('\t', " ");
            println!("metallib-input case={name} result={line}");
            if let Some(p) = problem(expect, outcome, &[&dir_text, SCRATCH_PREFIX]) {
                problems.push(format!("{name}: {}", without_dir(&p, &dir_text)));
            }
        }
        let ended = rows
            .iter()
            .filter(|(_, o)| matches!(o, Outcome::Ended(_)))
            .count();
        println!(
            "metallib-input total={} reported={} ended={ended} children={children}",
            names.len(),
            rows.len()
        );
        let kept = dir.path().to_path_buf();
        drop(dir);
        assert!(!kept.exists());
        assert_eq!(failure, None);
        assert_eq!(rows.len(), names.len());
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    fn refuse_shader_validation() {
        if let Err(message) =
            require_no_shader_validation(std::env::var_os(SHADER_VALIDATION_ENV).as_deref())
        {
            panic!("{message}");
        }
    }

    /// 壊れた中身・別の種類の成果物・合わない入口は、どれも値で返る。プロセスは止まらず、一時ファイルも残らない。
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn broken_and_foreign_bytes_come_back_as_values() {
        refuse_shader_validation();
        let dir = ScratchDir::new("metallib-input").expect("scratch directory");
        let read = |path: &Path| std::fs::read(path).expect("read artifact");
        let valid = read(&build_library(&dir, "relu", Kernel::Relu.source()));
        let entries = read(&build_library(&dir, "entries", ENTRIES_MSL));
        let dynamic = read(&build_dynamic_library(&dir));
        let archive = request_device()
            .artifact_hooks()
            .expect("artifact hooks")
            .compile_and_write_binary_archive(
                Kernel::Relu.source(),
                Kernel::Relu.entry(),
                MslMathMode::Safe,
                &dir.path().join("relu.archive"),
            )
            .expect("write binary archive");
        let relu = Kernel::Relu.entry();
        let mut files: Vec<(String, String, Vec<u8>, Expect)> = corruptions(&valid)
            .into_iter()
            .map(|(name, bytes, expect)| (name, relu.to_string(), bytes, expect))
            .collect();
        let mut add = |file: &str, entry: &str, bytes: &[u8], expect| {
            files.push((file.into(), entry.into(), bytes.to_vec(), expect));
        };
        add(
            "source-text",
            relu,
            Kernel::Relu.source().as_bytes(),
            Expect::Rejected,
        );
        add("binary-archive", relu, &archive, Expect::Rejected);
        add("dynamic-library", relu, &dynamic, Expect::Rejected);
        add(
            "dynamic-library-own",
            "shared_add",
            &dynamic,
            Expect::Rejected,
        );
        add(
            "missing-entry",
            "no_such_entry",
            &valid,
            not_found("no_such_entry"),
        );
        add(
            "vertex-entry",
            "a_vertex",
            &entries,
            not_a_kernel("a_vertex"),
        );
        add(
            "fragment-entry",
            "a_fragment",
            &entries,
            not_a_kernel("a_fragment"),
        );
        add(
            "visible-entry",
            "a_visible",
            &entries,
            not_a_kernel("a_visible"),
        );
        observe(dir, &valid, files);
    }

    /// GPU の機械語にした動的ライブラリも値で断られる。
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn a_native_dynamic_library_comes_back_as_a_value() {
        refuse_shader_validation();
        let dir = ScratchDir::new("metallib-native").expect("scratch directory");
        let read = |path: &Path| std::fs::read(path).expect("read artifact");
        let valid = read(&build_library(&dir, "relu", Kernel::Relu.source()));
        let native = read(&build_native_dynamic_library(&dir));
        let files = [Kernel::Relu.entry(), "shared_add"]
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let file = format!("native-dynamic-library-{i}");
                (file, entry.to_string(), native.clone(), Expect::Rejected)
            })
            .collect();
        observe(dir, &valid, files);
    }

    /// 一時の場所が無ければ、パスを載せない `BackendFailure` になる。
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn a_missing_temporary_directory_is_a_backend_failure() {
        refuse_shader_validation();
        let dir = ScratchDir::new("metallib-missing").expect("scratch directory");
        let lib = build_library(&dir, "relu", Kernel::Relu.source());
        let file = lib.file_name().expect("file name").to_string_lossy();
        let names: Vec<String> = [Entry::Plain, Entry::Checked]
            .map(|via| {
                let case = Case {
                    file: file.to_string(),
                    entry: Kernel::Relu.entry().into(),
                    via,
                };
                case.name()
            })
            .into();
        let (ended, report) = run_input_child(
            Setting::Normal,
            &names,
            dir.path(),
            &dir.path().join("report"),
            &dir.path().join("missing"),
        );
        assert_eq!(ended, Ok(()));
        let (rows, open) = read_report(&report);
        assert_eq!((rows.len(), open), (names.len(), None));
        for (name, outcome) in rows {
            let Outcome::Other(text) = outcome else {
                panic!("{name}: {outcome:?}");
            };
            let head = "BackendFailure { op: \"create_pipeline\", backend: Metal, detail: ";
            assert!(text.starts_with(head), "{name}: {text}");
            assert!(
                text.contains("cannot create temporary directory: "),
                "{name}"
            );
            assert!(!text.contains(SCRATCH_PREFIX), "{name}");
            assert!(!text.contains(&*dir.path().to_string_lossy()), "{name}");
        }
    }

    /// 検証を有効にした 2 つの作成の口も、検証の変数を付けた子でバイト列を受け、壊れた中身を値で断る。
    #[cfg(feature = "shader-validation")]
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn the_validated_entries_take_the_bytes() {
        refuse_shader_validation();
        let dir = ScratchDir::new("metallib-validated").expect("scratch directory");
        let lib = build_library(&dir, "relu", Kernel::Relu.source());
        std::fs::write(dir.path().join("garbage"), b"not a metallib").expect("write garbage");
        let valid = lib.file_name().expect("file name").to_string_lossy();
        let mut names = Vec::new();
        for via in [Entry::Validated, Entry::ValidatedChecked] {
            for file in [&*valid, "garbage"] {
                let case = Case {
                    file: file.into(),
                    entry: Kernel::Relu.entry().into(),
                    via,
                };
                names.push(case.name());
            }
        }
        let temporary = dir.path().join("child");
        std::fs::create_dir(&temporary).expect("create child directory");
        let (ended, report) = run_input_child(
            Setting::Validation,
            &names,
            dir.path(),
            &dir.path().join("report"),
            &temporary,
        );
        assert_eq!(ended, Ok(()), "{report}");
        let (rows, open) = read_report(&report);
        assert_eq!((rows.len(), open), (names.len(), None));
        for ((name, outcome), rejected) in rows.iter().zip([false, true, false, true]) {
            let as_expected = match outcome {
                Outcome::Built => !rejected,
                Outcome::Rejected { kind, .. } => rejected && kind == "metallib",
                _ => false,
            };
            assert!(as_expected, "{name}: {outcome:?}");
        }
    }

    fn spec<'a>(slot: u32, dtype: DType, shape: &'a [u64], stride: &'a [i64]) -> OperandSpec<'a> {
        OperandSpec {
            slot,
            dtype,
            shape,
            stride,
            alignment: 4,
        }
    }

    /// バイト列を受ける公開の口は、ファイルのパスを受ける口と同じ値を返す。
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn the_bytes_and_the_path_give_the_same_result() {
        let device = request_device();
        let compute = device.compute().expect("compute ops");
        let hooks = device.artifact_hooks().expect("artifact hooks");
        let dir = ScratchDir::new("metallib-same").expect("scratch directory");
        let both = |lib: &Path, entry: &str, declared: &[OperandSpec<'_>]| {
            let bytes = std::fs::read(lib).expect("read artifact");
            let layout = BindingLayout::new(declared.iter().map(|d| d.slot).collect());
            let input = PipelineInput::Metallib {
                bytes: &bytes,
                entry_point: entry,
            };
            let made = compute
                .create_pipeline_checked(input, &layout, declared)
                .map(drop);
            let by_path = hooks
                .create_pipeline_checked_from_metallib(lib, entry, declared)
                .map(drop);
            assert_eq!(made, by_path, "{entry}");
            made
        };
        let metallib = |reason: &str| {
            Err(ContractError::ArtifactRejected {
                kind: "metallib",
                reason: reason.into(),
            })
        };

        // 3 演算の宣言が合えばできる。
        for id in CaseId::ALL {
            let plan = plan(&id.input().expect("input")).expect("plan");
            let lib = dir.path().join(format!("{}.metallib", plan.kernel.entry()));
            if !lib.exists() {
                build_library(&dir, plan.kernel.entry(), plan.kernel.source());
            }
            assert_eq!(both(&lib, plan.kernel.entry(), &plan.specs()), Ok(()));
        }

        // 型だけの違いは `C2`、次元数の違いは `C3`。
        let relu = dir
            .path()
            .join(format!("{}.metallib", Kernel::Relu.entry()));
        let entry = Kernel::Relu.entry();
        let wrong_type = [
            spec(0, DType::U32, &[8], &[1]),
            spec(1, DType::F32, &[8], &[1]),
            spec(2, DType::U32, &[1], &[1]),
        ];
        let wrong_rank = [
            spec(0, DType::F32, &[4, 2], &[1]),
            spec(1, DType::F32, &[8], &[1]),
            spec(2, DType::U32, &[1], &[1]),
        ];
        for (declared, prefix) in [(&wrong_type, "C2:"), (&wrong_rank, "C3:")] {
            match both(&relu, entry, declared) {
                Err(ContractError::InvalidArgument(m)) => assert!(m.starts_with(prefix), "{m}"),
                other => panic!("{prefix} {other:?}"),
            }
        }

        let entries = build_library(&dir, "entries", ENTRIES_MSL);
        let needs = build_library(&dir, "needs", NEEDS_MSL);
        let optional = build_library(&dir, "optional", OPTIONAL_MSL);
        let one = [spec(0, DType::U32, &[1], &[1])];
        assert_eq!(both(&entries, "seven", &one), Ok(()));
        assert_eq!(both(&optional, "optional_constant", &one), Ok(()));
        assert_eq!(
            both(&needs, "needs_constant", &one),
            metallib("required function constant at index 0 was not provided")
        );
        assert_eq!(
            both(&entries, "no_such_entry", &one),
            metallib("entry point `no_such_entry` was not found in the metallib")
        );
        assert_eq!(
            both(&entries, "a_vertex", &one),
            metallib("entry point `a_vertex` is not a kernel function")
        );
    }

    /// `pipeline` を 1 回流し、slot 0 に書いた値を返す。
    fn written(device: &dyn Device, pipeline: &PipelineHandle) -> u32 {
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = device.memory().allocate(4, usage).expect("allocate");
        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch_ex(
                &mut encoder,
                pipeline,
                &[Binding::new(0, &buffer, 0)],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch");
        let token = queue.submit(encoder, &[]).expect("submit");
        queue.wait_blocking(token, None).expect("wait");
        let bytes = device
            .memory()
            .download_blocking(&buffer, 0, 4)
            .expect("download");
        u32::from_ne_bytes(bytes.try_into().expect("4 bytes"))
    }

    /// キャッシュを渡した `Metallib` の作成は、一時ファイルを書く前に断る。一時の場所が無くても `Unsupported` で
    /// （同じ子の `create_pipeline` は `BackendFailure` になる）、在る場所には何も残らない。
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn a_cache_with_metallib_bytes_is_refused_before_any_file() {
        refuse_shader_validation();
        let dir = ScratchDir::new("metallib-cached").expect("scratch directory");
        let lib = build_library(&dir, "relu", Kernel::Relu.source());
        let file = lib.file_name().expect("file name").to_string_lossy();
        let name = |via| {
            let case = Case {
                file: file.to_string(),
                entry: Kernel::Relu.entry().into(),
                via,
            };
            case.name()
        };
        let refused = "Unsupported { op: \"create_pipeline_reported\", backend: Metal }";
        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).expect("create temporary directory");
        for (temporary, missing) in [(dir.path().join("missing"), true), (empty, false)] {
            let mut names = vec![name(Entry::Cached)];
            if missing {
                names.push(name(Entry::Plain));
            }
            let report = dir.path().join(format!("report-{missing}"));
            let (ended, text) =
                run_input_child(Setting::Normal, &names, dir.path(), &report, &temporary);
            assert_eq!(ended, Ok(()));
            let (rows, open) = read_report(&text);
            assert_eq!((rows.len(), open), (names.len(), None));
            assert_eq!(rows[0].1, Outcome::Other(refused.into()));
            if missing {
                let Outcome::Other(plain) = &rows[1].1 else {
                    panic!("{:?}", rows[1]);
                };
                assert!(plain.starts_with("BackendFailure "), "{plain}");
            } else {
                let left = std::fs::read_dir(&temporary)
                    .expect("read temporary directory")
                    .filter_map(Result::ok)
                    .any(|e| e.file_name().to_string_lossy().starts_with(SCRATCH_PREFIX));
                assert!(!left);
            }
        }
    }

    /// MSL から作ってキャッシュに足したパイプラインの取り出しは成功し、データに一時の置き場の名前も、
    /// ホームと一時の場所のパスも入らない。
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn the_cache_data_of_a_source_pipeline_holds_no_scratch_name_or_home_path() {
        let device = request_device();
        let compute = device.compute().expect("compute ops");
        let caches = device.pipeline_caches().expect("pipeline caches");
        let mut cache = caches
            .create_cache(&PipelineCacheDescriptor::new())
            .expect("create cache");
        let mut options = PipelineCreationOptions::new();
        options.cache = Some(&cache);
        compute
            .create_pipeline_reported(
                PipelineInput::Msl {
                    source: ENTRIES_MSL,
                    entry_point: "seven",
                },
                &BindingLayout::new(vec![0]),
                &options,
            )
            .expect("create with the cache");
        let data = caches.pipeline_cache_data(&mut cache).expect("cache data");
        let home = std::env::var("HOME").expect("HOME");
        let temporary = std::env::temp_dir().to_string_lossy().into_owned();
        for (what, text) in [
            ("the scratch directory name", "fandhe-silicon-cache-"),
            ("the scratch file name", "library.metallib"),
            ("the home path", home.trim_end_matches('/')),
            ("the temporary path", temporary.trim_end_matches('/')),
        ] {
            assert!(text.len() > 1, "{what} is empty");
            let held = data.windows(text.len()).any(|w| w == text.as_bytes());
            assert!(!held, "the cache data holds {what}");
        }
        println!("cache-data bytes={}", data.len());
    }

    /// 元のファイルを消した後のバイト列だけから、どの作成の口でも動くパイプラインができ、中身の差し替えにも使える。
    /// 診断とキャッシュキーの口は `metallib` を受けない。
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn every_creation_entry_runs_the_bytes_after_their_file_is_removed() {
        let device = request_device();
        let dir = ScratchDir::new("metallib-entries").expect("scratch directory");
        let bytes = std::fs::read(build_library(&dir, "entries", ENTRIES_MSL)).expect("read");
        let optional = std::fs::read(build_library(&dir, "optional", OPTIONAL_MSL)).expect("read");
        drop(dir);
        let input = |entry_point| PipelineInput::Metallib {
            bytes: match entry_point {
                "optional_constant" => &optional,
                _ => &bytes,
            },
            entry_point,
        };
        let layout = BindingLayout::new(vec![0]);
        let declared = [spec(0, DType::U32, &[1], &[1])];
        let compute = device.compute().expect("compute ops");
        assert!(
            device
                .accepted_pipeline_inputs()
                .contains(PipelineInputKind::Metallib)
        );
        // `Metallib` はキャッシュの入れ物と組にできないので、指定は入れ物なし。
        let options = PipelineCreationOptions::new();

        // 省略可能な定数の入口は、空の値で特殊化した関数になる。
        for (entry, value) in [("seven", 7), ("optional_constant", 9)] {
            let made = [
                compute.create_pipeline(input(entry), &layout),
                compute.create_pipeline_checked(input(entry), &layout, &declared),
                compute.create_pipeline_with_requirements(input(entry), &layout, &[]),
                compute
                    .create_pipeline_reported(input(entry), &layout, &options)
                    .map(|(pipeline, _)| pipeline),
            ];
            for (i, pipeline) in made.into_iter().enumerate() {
                let pipeline = pipeline.unwrap_or_else(|e| panic!("{entry} {i}: {e:?}"));
                assert_eq!(written(&*device, &pipeline), value, "{entry} {i}");
            }
        }
        // 配置の slot の重複は、中身を読む前に断る。
        let twice = BindingLayout::new(vec![0, 0]);
        assert!(matches!(
            compute.create_pipeline(input("seven"), &twice),
            Err(ContractError::InvalidArgument(_))
        ));

        assert_eq!(
            compute
                .compile_diagnostics(input("seven"), &layout)
                .map(drop),
            Err(ContractError::Unsupported {
                op: "compile_diagnostics",
                backend: BackendKind::Metal,
            })
        );
        assert!(compute.pipeline_cache_key(&input("seven"), false).is_none());

        #[cfg(feature = "hot-reload")]
        {
            let source = "#include <metal_stdlib>\n\
                using namespace metal;\n\
                kernel void one(device uint* out [[buffer(0)]]) { out[0] = 1u; }\n";
            let msl = PipelineInput::Msl {
                source,
                entry_point: "one",
            };
            let mut pipeline = compute.create_pipeline(msl, &layout).expect("create");
            assert_eq!(written(&*device, &pipeline), 1);
            assert_eq!(
                compute.replace_pipeline(&mut pipeline, input("seven")),
                Ok(())
            );
            assert_eq!(written(&*device, &pipeline), 7);
            let refused = Err(ContractError::ArtifactRejected {
                kind: "metallib",
                reason: "entry point `a_vertex` is not a kernel function".into(),
            });
            assert_eq!(
                compute.replace_pipeline(&mut pipeline, input("a_vertex")),
                refused
            );
            assert_eq!(
                compute.replace_pipeline_checked(&mut pipeline, input("a_vertex"), &declared),
                refused
            );
            assert_eq!(written(&*device, &pipeline), 7);
            assert_eq!(
                compute.replace_pipeline_checked(
                    &mut pipeline,
                    input("optional_constant"),
                    &declared
                ),
                Ok(())
            );
            assert_eq!(written(&*device, &pipeline), 9);
        }
    }
}
