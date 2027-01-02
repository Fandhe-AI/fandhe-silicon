//! 壊した binary archive・metallib を Metal の読み込みに渡して結果を区別する試験の枠と、
//! device に触らない部品（TASK-500 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。部品は、壊し方・読み込ませる種類・設定・観察の値・
//! 子の出力の行と親の観察の行の書式・`Reading` を決める関数で、どこでも流れる。
//! 解析に失敗する入力は `None` で返し、panic しない。

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::PipelineHandle;

/// 成果物のバイト列の壊し方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Breakage {
    FlipSparse,
    FlipHead,
    TruncateHalf,
    ZeroFill,
    Empty,
}

impl Breakage {
    /// 固定の順の全件。
    pub(crate) const ALL: [Breakage; 5] = [
        Breakage::FlipSparse,
        Breakage::FlipHead,
        Breakage::TruncateHalf,
        Breakage::ZeroFill,
        Breakage::Empty,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Breakage::FlipSparse => "flip-sparse",
            Breakage::FlipHead => "flip-head",
            Breakage::TruncateHalf => "truncate-half",
            Breakage::ZeroFill => "zero-fill",
            Breakage::Empty => "empty",
        }
    }
}

/// `bytes` を壊した列。入力が空、または元と同じ列にしかならないときは `None`。
pub(crate) fn break_with(b: Breakage, bytes: &[u8]) -> Option<Vec<u8>> {
    let len = bytes.len();
    if len == 0 {
        return None;
    }
    let out = match b {
        Breakage::FlipSparse => {
            let mut positions = if len >= 4 {
                vec![len / 4, len / 2, len / 4 * 3 + (len % 4) * 3 / 4]
            } else {
                vec![0]
            };
            positions.dedup();
            let mut out = bytes.to_vec();
            for p in positions {
                out[p] ^= 0xff;
            }
            out
        }
        Breakage::FlipHead => {
            let mut out = bytes.to_vec();
            for byte in out.iter_mut().take(16) {
                *byte ^= 0xff;
            }
            out
        }
        Breakage::TruncateHalf => bytes[..len / 2].to_vec(),
        Breakage::ZeroFill => vec![0; len],
        Breakage::Empty => Vec::new(),
    };
    (out != bytes).then_some(out)
}

/// 読み込ませる成果物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variant {
    Valid,
    OtherFunction,
    Break(Breakage),
}

impl Variant {
    /// 固定の順の全件。
    const ALL: [Variant; 7] = [
        Variant::Valid,
        Variant::OtherFunction,
        Variant::Break(Breakage::FlipSparse),
        Variant::Break(Breakage::FlipHead),
        Variant::Break(Breakage::TruncateHalf),
        Variant::Break(Breakage::ZeroFill),
        Variant::Break(Breakage::Empty),
    ];

    fn name(self) -> &'static str {
        match self {
            Variant::Valid => "valid",
            Variant::OtherFunction => "other-function",
            Variant::Break(b) => b.name(),
        }
    }

    fn from_name(name: &str) -> Option<Variant> {
        Variant::ALL.into_iter().find(|v| v.name() == name)
    }
}

/// 子に渡す検査の設定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Setting {
    Normal,
    Validation,
}

impl Setting {
    fn name(self) -> &'static str {
        match self {
            Setting::Normal => "normal",
            Setting::Validation => "validation",
        }
    }

    /// 子の環境に渡す `MTL_SHADER_VALIDATION` の値。`None` は変数を外す。
    fn env_value(self) -> Option<&'static str> {
        match self {
            Setting::Normal => None,
            Setting::Validation => Some("1"),
        }
    }

    /// 子が自分の環境の変数から判定する設定。変数があれば検査つき。
    fn from_env(var: Option<&OsStr>) -> Setting {
        if var.is_some() {
            Setting::Validation
        } else {
            Setting::Normal
        }
    }

    /// 子の行の `validation=` の値。
    fn flag(self) -> &'static str {
        match self {
            Setting::Normal => "off",
            Setting::Validation => "on",
        }
    }

    fn from_flag(flag: &str) -> Option<Setting> {
        [Setting::Normal, Setting::Validation]
            .into_iter()
            .find(|s| s.flag() == flag)
    }
}

/// 成果物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArtifactKind {
    Archive,
    Metallib,
}

impl ArtifactKind {
    fn name(self) -> &'static str {
        match self {
            ArtifactKind::Archive => "archive",
            ArtifactKind::Metallib => "metallib",
        }
    }

    fn from_name(name: &str) -> Option<ArtifactKind> {
        [ArtifactKind::Archive, ArtifactKind::Metallib]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

/// 読み込みの観察の値。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Observation {
    Loaded,
    RejectedAtArchive,
    RejectedAtPipeline,
    RejectedOther,
    /// 子が signal で終わった。親だけが作り、子の行では受け付けない。
    ChildSignaled,
}

impl Observation {
    fn from_result(result: &Result<PipelineHandle, ContractError>) -> Observation {
        match result {
            Ok(_) => Observation::Loaded,
            Err(ContractError::ArtifactRejected { kind, .. }) => match *kind {
                "binary-archive" => Observation::RejectedAtArchive,
                "compute-pipeline" => Observation::RejectedAtPipeline,
                _ => Observation::RejectedOther,
            },
            Err(_) => Observation::RejectedOther,
        }
    }

    /// 種類ごとの名前。metallib は拒否を区別せず `rejected` とする。
    fn name(self, kind: ArtifactKind) -> &'static str {
        match (kind, self) {
            (_, Observation::Loaded) => "ok",
            (_, Observation::ChildSignaled) => "child-signaled",
            (ArtifactKind::Archive, Observation::RejectedAtArchive) => "rejected-binary-archive",
            (ArtifactKind::Archive, Observation::RejectedAtPipeline) => "rejected-compute-pipeline",
            (ArtifactKind::Archive, Observation::RejectedOther) => "rejected-other",
            (ArtifactKind::Metallib, _) => "rejected",
        }
    }

    fn from_name(kind: ArtifactKind, name: &str) -> Option<Observation> {
        match (kind, name) {
            (_, "ok") => Some(Observation::Loaded),
            (ArtifactKind::Archive, "rejected-binary-archive") => {
                Some(Observation::RejectedAtArchive)
            }
            (ArtifactKind::Archive, "rejected-compute-pipeline") => {
                Some(Observation::RejectedAtPipeline)
            }
            (ArtifactKind::Archive, "rejected-other") | (ArtifactKind::Metallib, "rejected") => {
                Some(Observation::RejectedOther)
            }
            _ => None,
        }
    }
}

/// `fail_on_miss` の欄の字句。
fn fail_on_miss_name(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "true",
        Some(false) => "false",
        None => "none",
    }
}

/// 子が標準出力に出す 1 行の中身。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ChildLine {
    kind: ArtifactKind,
    validation: Setting,
    variant: Variant,
    fail_on_miss: Option<bool>,
    result: Observation,
}

impl ChildLine {
    fn render(&self) -> String {
        format!(
            "broken-child kind={} validation={} variant={} fail_on_miss={} result={}",
            self.kind.name(),
            self.validation.flag(),
            self.variant.name(),
            fail_on_miss_name(self.fail_on_miss),
            self.result.name(self.kind),
        )
    }

    /// 欄の順・名前・小文字・値の組が固定の形に合うときだけ読む。
    fn parse(line: &str) -> Option<ChildLine> {
        let mut it = line.split(' ');
        if it.next()? != "broken-child" {
            return None;
        }
        let kind = ArtifactKind::from_name(it.next()?.strip_prefix("kind=")?)?;
        let validation = Setting::from_flag(it.next()?.strip_prefix("validation=")?)?;
        let variant = Variant::from_name(it.next()?.strip_prefix("variant=")?)?;
        let fail_on_miss = match (kind, it.next()?.strip_prefix("fail_on_miss=")?) {
            (ArtifactKind::Archive, "true") => Some(true),
            (ArtifactKind::Archive, "false") => Some(false),
            (ArtifactKind::Metallib, "none") => None,
            _ => return None,
        };
        let result = Observation::from_name(kind, it.next()?.strip_prefix("result=")?)?;
        if it.next().is_some() {
            return None;
        }
        Some(ChildLine {
            kind,
            validation,
            variant,
            fail_on_miss,
            result,
        })
    }
}

/// 親の観察の行（binary archive）の中身。
#[derive(Debug, Clone, Copy)]
struct ArchiveRow {
    setting: Setting,
    variant: Variant,
    fail_on_miss: bool,
    result: Observation,
}

impl ArchiveRow {
    fn render(&self) -> String {
        format!(
            "broken-archive setting={} variant={} fail_on_miss={} result={}",
            self.setting.name(),
            self.variant.name(),
            self.fail_on_miss,
            self.result.name(ArtifactKind::Archive),
        )
    }
}

/// 親の観察の行（metallib）の中身。
#[derive(Debug, Clone, Copy)]
struct MetallibRow {
    setting: Setting,
    variant: Variant,
    result: Observation,
}

impl MetallibRow {
    fn render(&self) -> String {
        format!(
            "broken-metallib setting={} variant={} result={}",
            self.setting.name(),
            self.variant.name(),
            self.result.name(ArtifactKind::Metallib),
        )
    }
}

/// 壊した成果物の区別。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    ValidControlFailed,
    MissControlNotDetected,
    RejectedAtLoad,
    Ignored,
    RejectedAtPipeline,
    Used,
    Mixed,
    SameAsValidControl,
    DiffersFromValidControl,
    Loaded,
    Rejected,
}

impl Reading {
    fn name(self) -> &'static str {
        match self {
            Reading::ValidControlFailed => "indeterminate:valid-control-failed",
            Reading::MissControlNotDetected => "indeterminate:miss-control-not-detected",
            Reading::RejectedAtLoad => "rejected-at-load",
            Reading::Ignored => "ignored",
            Reading::RejectedAtPipeline => "rejected-at-pipeline",
            Reading::Used => "used",
            Reading::Mixed => "indeterminate:mixed",
            Reading::SameAsValidControl => "same-as-valid-control",
            Reading::DiffersFromValidControl => "differs-from-valid-control",
            Reading::Loaded => "loaded",
            Reading::Rejected => "rejected",
        }
    }
}

/// `Reading` の行。`prefix` は `broken-archive`・`broken-metallib`。
fn reading_line(prefix: &str, setting: Setting, variant: Variant, reading: Reading) -> String {
    format!(
        "{prefix} reading setting={} variant={} reading={}",
        setting.name(),
        variant.name(),
        reading.name(),
    )
}

/// 全行が共有する設定。空、または設定が混ざる入力は呼び方の誤りなので panic にする。
fn single_setting(mut settings: impl Iterator<Item = Setting>) -> Setting {
    let first = settings.next().expect("rows must not be empty");
    assert!(settings.all(|s| s == first), "rows must share one setting");
    first
}

/// 1 つの設定の全行から、5 つの壊し方の `Reading` を固定の順で返す。欠けた行は一致しない側に流す。
fn read_archive_rows(rows: &[ArchiveRow]) -> Vec<(Variant, Reading)> {
    let setting = single_setting(rows.iter().map(|r| r.setting));
    let find = |variant: Variant, fail: bool| {
        rows.iter()
            .find(|r| r.variant == variant && r.fail_on_miss == fail)
            .map(|r| r.result)
    };
    let pair = |variant: Variant| (find(variant, true), find(variant, false));
    let baseline = match setting {
        Setting::Normal => {
            if find(Variant::Valid, true) != Some(Observation::Loaded) {
                Some(Reading::ValidControlFailed)
            } else if find(Variant::OtherFunction, true) != Some(Observation::RejectedAtPipeline) {
                Some(Reading::MissControlNotDetected)
            } else {
                None
            }
        }
        // 基準の子が signal で終わったときは、比べる相手がないので区別しない。
        Setting::Validation => {
            if find(Variant::Valid, true) == Some(Observation::ChildSignaled)
                || find(Variant::Valid, false) == Some(Observation::ChildSignaled)
            {
                Some(Reading::ValidControlFailed)
            } else {
                None
            }
        }
    };
    Breakage::ALL
        .into_iter()
        .map(|b| {
            let variant = Variant::Break(b);
            let reading = match (setting, baseline) {
                (_, Some(r)) => r,
                (Setting::Validation, None) => match (pair(variant), pair(Variant::Valid)) {
                    ((Some(a), Some(b)), (Some(c), Some(d))) => {
                        if (a, b) == (c, d) {
                            Reading::SameAsValidControl
                        } else {
                            Reading::DiffersFromValidControl
                        }
                    }
                    _ => Reading::Mixed,
                },
                (Setting::Normal, None) => {
                    use Observation::{Loaded, RejectedAtArchive, RejectedAtPipeline};
                    match pair(variant) {
                        (Some(RejectedAtArchive), Some(RejectedAtArchive)) => {
                            Reading::RejectedAtLoad
                        }
                        (Some(RejectedAtPipeline), Some(Loaded)) => Reading::Ignored,
                        (Some(RejectedAtPipeline), Some(RejectedAtPipeline)) => {
                            Reading::RejectedAtPipeline
                        }
                        (Some(Loaded), Some(_)) => Reading::Used,
                        _ => Reading::Mixed,
                    }
                }
            };
            (variant, reading)
        })
        .collect()
}

/// metallib の全行から、5 つの壊し方の `Reading` を固定の順で返す。欠けた行は一致しない側に流す。
fn read_metallib_rows(rows: &[MetallibRow]) -> Vec<(Variant, Reading)> {
    let setting = single_setting(rows.iter().map(|r| r.setting));
    let find = |variant: Variant| rows.iter().find(|r| r.variant == variant).map(|r| r.result);
    let valid_failed = match setting {
        Setting::Normal => find(Variant::Valid) != Some(Observation::Loaded),
        Setting::Validation => find(Variant::Valid) == Some(Observation::ChildSignaled),
    };
    Breakage::ALL
        .into_iter()
        .map(|b| {
            let variant = Variant::Break(b);
            let reading = match (setting, valid_failed) {
                (_, true) => Reading::ValidControlFailed,
                (Setting::Validation, false) => match (find(variant), find(Variant::Valid)) {
                    // metallib の拒否は段で区別せず、名前（ok・rejected・child-signaled）で比べる。
                    (Some(a), Some(b))
                        if a.name(ArtifactKind::Metallib) == b.name(ArtifactKind::Metallib) =>
                    {
                        Reading::SameAsValidControl
                    }
                    (Some(_), Some(_)) => Reading::DiffersFromValidControl,
                    _ => Reading::Mixed,
                },
                (Setting::Normal, false) => match find(variant) {
                    Some(Observation::Loaded) => Reading::Loaded,
                    Some(
                        Observation::RejectedOther
                        | Observation::RejectedAtArchive
                        | Observation::RejectedAtPipeline,
                    ) => Reading::Rejected,
                    // 親は通常の設定でこの値を作らない。
                    Some(Observation::ChildSignaled) | None => Reading::Mixed,
                },
            };
            (variant, reading)
        })
        .collect()
}

/// 子の役を渡す環境変数。
const ROLE_ENV: &str = "FANDHE_BROKEN_ARTIFACT_ROLE";
/// 子が読み込む成果物の絶対パスを渡す環境変数。
const PATH_ENV: &str = "FANDHE_BROKEN_ARTIFACT_PATH";
/// 通常の設定で動かすために、親で検査し子ごとに外すか渡す環境変数。
pub(crate) const SHADER_VALIDATION_ENV: &str = "MTL_SHADER_VALIDATION";
/// 子として起こす試験の名前（`--list` の表記）。
const CHILD_TEST_NAME: &str = "metal_broken_artifact_device_tests::device::broken_artifact_child";
/// 子 1 つの待ちの上限。
pub(crate) const CHILD_LIMIT: Duration = Duration::from_secs(120);
/// 子の終了を見る間隔。
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// 子の標準出力を取り込む上限のバイト数。
const MAX_CHILD_OUTPUT: u64 = 1 << 20;

/// 子の役。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Role {
    kind: ArtifactKind,
    variant: Variant,
    fail_on_miss: Option<bool>,
}

/// 役の値の解析の失敗。
#[derive(Debug, PartialEq, Eq)]
struct RoleError;

/// 環境変数の値の形（`<kind>/<variant>/<true|false|none>`）。
fn role_value(role: &Role) -> String {
    format!(
        "{}/{}/{}",
        role.kind.name(),
        role.variant.name(),
        fail_on_miss_name(role.fail_on_miss),
    )
}

/// 環境変数の値から役を読む。変数が無ければ `Ok(None)`。組は binary archive の `true`・`false` と
/// metallib の `none` だけを受ける。
fn parse_role(value: Option<&str>) -> Result<Option<Role>, RoleError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let mut it = value.split('/');
    let kind = ArtifactKind::from_name(it.next().ok_or(RoleError)?).ok_or(RoleError)?;
    let variant = Variant::from_name(it.next().ok_or(RoleError)?).ok_or(RoleError)?;
    let fail_on_miss = match (kind, it.next().ok_or(RoleError)?) {
        (ArtifactKind::Archive, "true") => Some(true),
        (ArtifactKind::Archive, "false") => Some(false),
        (ArtifactKind::Metallib, "none") => None,
        _ => return Err(RoleError),
    };
    if it.next().is_some() {
        return Err(RoleError);
    }
    Ok(Some(Role {
        kind,
        variant,
        fail_on_miss,
    }))
}

/// 親の環境の `MTL_SHADER_VALIDATION`（無ければ `None`）を検査する。あれば固定の文言で失敗（値は含めない）。
pub(crate) fn require_no_shader_validation(value: Option<&OsStr>) -> Result<(), &'static str> {
    match value {
        None => Ok(()),
        Some(_) => Err("MTL_SHADER_VALIDATION must not be set for this test"),
    }
}

/// 試験のバイナリ自身を、名前が `test_name` の試験だけを流す子として組み立てる。環境は引き継ぎ、
/// `envs` を足し、`MTL_SHADER_VALIDATION` は設定に従って外すか渡す。
pub(crate) fn child_command(
    exe: &Path,
    test_name: &str,
    ignored: bool,
    setting: Setting,
    envs: &[(&str, &OsStr)],
) -> Command {
    let mut command = Command::new(exe);
    command.args(["--exact", test_name]);
    if ignored {
        command.arg("--ignored");
    }
    command.args(["--nocapture", "--test-threads=1"]);
    for (name, value) in envs {
        command.env(name, value);
    }
    match setting.env_value() {
        None => command.env_remove(SHADER_VALIDATION_ENV),
        Some(value) => command.env(SHADER_VALIDATION_ENV, value),
    };
    command
}

/// 子のプロセスの入れ物。落とすと、終わっていなければ kill して wait し、読み取りを閉じる。
struct ChildGuard {
    child: Child,
    reader: Option<JoinHandle<String>>,
    done: bool,
}

impl ChildGuard {
    /// 標準入力なし・標準出力は読み取り・標準エラーは親のものを引き継いで起こす。
    fn spawn(mut command: Command) -> io::Result<Self> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        let mut child = command.spawn()?;
        let Some(mut out) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("child stdout was not piped"));
        };
        let reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = (&mut out).take(MAX_CHILD_OUTPUT).read_to_end(&mut buf);
            let _ = io::copy(&mut out, &mut io::sink());
            String::from_utf8_lossy(&buf).into_owned()
        });
        Ok(Self {
            child,
            reader: Some(reader),
            done: false,
        })
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// 1 つの子の実行の失敗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunError {
    Spawn,
    Wait,
    /// 打ち切りを過ぎた。子は止めて wait してある。
    TimedOut,
    /// 終了コードが成功でない。原因の切り分けに、終了コード・止めたシグナル・標準出力の最後の行を持つ。
    Failed {
        /// 終了コード。シグナルで止まったときは `None`。
        code: Option<i32>,
        /// 子を止めたシグナルの番号（unix のみ。それ以外と通常の終了は `None`）。
        signal: Option<i32>,
        /// 標準出力の最後の空でない行（読めなければ `None`）。
        last_stdout_line: Option<String>,
    },
}

/// 出力の最後の空でない行。末尾の空行・空白だけの行は飛ばす。
fn last_nonblank_line(text: &str) -> Option<String> {
    text.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(str::to_owned)
}

/// 終了の状態からシグナルの番号を読む。unix 以外では持たない。
#[cfg(unix)]
fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(status)
}

#[cfg(not(unix))]
fn exit_signal(_status: &std::process::ExitStatus) -> Option<i32> {
    None
}

/// 子を 1 つ起こして終わるまで待ち、標準出力を返す。`limit` を過ぎたら kill して wait してから失敗を返す。
pub(crate) fn run_child(command: Command, limit: Duration) -> Result<String, RunError> {
    let mut guard = ChildGuard::spawn(command).map_err(|_| RunError::Spawn)?;
    let deadline = Instant::now() + limit;
    let status = loop {
        match guard.child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => return Err(RunError::TimedOut),
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(_) => return Err(RunError::Wait),
        }
    };
    guard.done = true;
    // 子は終わっているので読み取りは閉じている。失敗のときも出力を読み、最後の行を原因の材料にする。
    let text = guard.reader.take().and_then(|r| r.join().ok());
    if !status.success() {
        return Err(RunError::Failed {
            code: status.code(),
            signal: exit_signal(&status),
            last_stdout_line: text.as_deref().and_then(last_nonblank_line),
        });
    }
    text.ok_or(RunError::Wait)
}

/// 照らしの失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckError {
    /// 子の出力に頼んだ役の行がちょうど 1 行ない。
    ChildLines,
}

/// 子の出力から、頼んだ役と設定に合う行をちょうど 1 行読んで観察の値を返す。`--nocapture` では試験の枠の
/// 前置きが同じ行の頭に付くので、行の頭の印から読む。
fn child_line_from(text: &str, role: &Role, setting: Setting) -> Result<Observation, CheckError> {
    let mut lines = text
        .lines()
        .filter_map(|l| l.find("broken-child ").map(|at| &l[at..]))
        .filter_map(ChildLine::parse);
    let line = lines.next().ok_or(CheckError::ChildLines)?;
    if lines.next().is_some()
        || line.kind != role.kind
        || line.variant != role.variant
        || line.fail_on_miss != role.fail_on_miss
        || line.validation != setting
    {
        return Err(CheckError::ChildLines);
    }
    Ok(line.result)
}

/// 1 つの子の観察の失敗。
#[derive(Debug, Clone, PartialEq, Eq)]
enum ObserveError {
    Run(RunError),
    Check(CheckError),
}

/// 子の実行の結果から観察の値を決める。検査つきの設定の子が signal で終わったときだけ値にし、
/// ほかの失敗は返す。
fn observe_child(
    ran: Result<String, RunError>,
    role: &Role,
    setting: Setting,
) -> Result<Observation, ObserveError> {
    match ran {
        Err(RunError::Failed {
            signal: Some(signal),
            ..
        }) if setting == Setting::Validation => {
            eprintln!(
                "child ended by signal: setting={} variant={} fail_on_miss={} signal={signal}",
                setting.name(),
                role.variant.name(),
                fail_on_miss_name(role.fail_on_miss),
            );
            Ok(Observation::ChildSignaled)
        }
        Err(e) => Err(ObserveError::Run(e)),
        Ok(text) => child_line_from(&text, role, setting).map_err(ObserveError::Check),
    }
}

/// 1 つの設定で binary archive の 14 通りを 1 つずつ流し、行ができるたびに出す。失敗は文言で返す。
fn observe_archives(
    setting: Setting,
    mut run: impl FnMut(&Role) -> Result<String, RunError>,
) -> Result<Vec<ArchiveRow>, String> {
    let mut rows = Vec::new();
    for variant in Variant::ALL {
        for fail in [true, false] {
            let role = Role {
                kind: ArtifactKind::Archive,
                variant,
                fail_on_miss: Some(fail),
            };
            let result = observe_child(run(&role), &role, setting).map_err(|e| {
                format!(
                    "child observation failed: setting={} variant={} fail_on_miss={fail}: {e:?}",
                    setting.name(),
                    variant.name()
                )
            })?;
            let row = ArchiveRow {
                setting,
                variant,
                fail_on_miss: fail,
                result,
            };
            println!("{}", row.render());
            rows.push(row);
        }
    }
    Ok(rows)
}

/// 1 つの設定で metallib の 6 通りを 1 つずつ流し、行ができるたびに出す。失敗は文言で返す。
fn observe_metallibs(
    setting: Setting,
    mut run: impl FnMut(&Role) -> Result<String, RunError>,
) -> Result<Vec<MetallibRow>, String> {
    let mut rows = Vec::new();
    for variant in METALLIB_VARIANTS {
        let role = Role {
            kind: ArtifactKind::Metallib,
            variant,
            fail_on_miss: None,
        };
        let result = observe_child(run(&role), &role, setting).map_err(|e| {
            format!(
                "child observation failed: setting={} variant={}: {e:?}",
                setting.name(),
                variant.name()
            )
        })?;
        let row = MetallibRow {
            setting,
            variant,
            result,
        };
        println!("{}", row.render());
        rows.push(row);
    }
    Ok(rows)
}

/// 一時ディレクトリ。作ったものだけを `Drop` で消す。
pub(crate) struct ScratchDir {
    path: PathBuf,
}

static SCRATCH_SEQ: AtomicUsize = AtomicUsize::new(0);

impl ScratchDir {
    /// `temp_dir()` の下に PID と連番を含む名前で作る。既にあれば失敗。
    pub(crate) fn new(tag: &str) -> io::Result<Self> {
        let seq = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let name = format!(
            "fandhe-silicon-broken-artifact-{}-{seq}-{tag}",
            std::process::id()
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path)?;
        Ok(Self { path })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// metallib として読み込ませる 6 種（`valid` と 5 つの壊し方）。
const METALLIB_VARIANTS: [Variant; 6] = [
    Variant::Valid,
    Variant::Break(Breakage::FlipSparse),
    Variant::Break(Breakage::FlipHead),
    Variant::Break(Breakage::TruncateHalf),
    Variant::Break(Breakage::ZeroFill),
    Variant::Break(Breakage::Empty),
];

/// 親が書く metallib のファイルの名前。
fn metallib_file_name(variant: Variant) -> String {
    format!("{}.metallib", variant.name())
}

/// `.metal` から `.air` を作る `xcrun` の引数。この後に `.air` と `.metal` を足す。
pub(crate) const METAL_COMPILE_ARGS: [&str; 6] = [
    "-sdk",
    "macosx",
    "metal",
    "-c",
    "-fmetal-math-mode=safe",
    "-o",
];

/// `.air` から metallib を作る `xcrun` の引数。この後に出力先と `.air` を足す。
pub(crate) const METALLIB_LINK_ARGS: [&str; 4] = ["-sdk", "macosx", "metallib", "-o"];

/// 失敗の文言から一時ディレクトリのパスを除く。
pub(crate) fn without_dir(text: &str, dir: &str) -> String {
    if dir.is_empty() {
        return text.to_owned();
    }
    text.replace(dir, "<scratch>")
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn the_metallib_parts_are_fixed() {
        let names: Vec<_> = METALLIB_VARIANTS.iter().map(|v| v.name()).collect();
        assert_eq!(
            names,
            [
                "valid",
                "flip-sparse",
                "flip-head",
                "truncate-half",
                "zero-fill",
                "empty"
            ]
        );
        assert!(!METALLIB_VARIANTS.contains(&Variant::OtherFunction));
        assert_eq!(
            metallib_file_name(Variant::Break(Breakage::ZeroFill)),
            "zero-fill.metallib"
        );
        assert_eq!(
            METAL_COMPILE_ARGS,
            [
                "-sdk",
                "macosx",
                "metal",
                "-c",
                "-fmetal-math-mode=safe",
                "-o"
            ]
        );
        assert_eq!(METALLIB_LINK_ARGS, ["-sdk", "macosx", "metallib", "-o"]);
    }

    #[test]
    fn the_scratch_path_is_removed_from_the_message() {
        assert_eq!(
            without_dir("bad /tmp/x-1/a.metal in /tmp/x-1", "/tmp/x-1"),
            "bad <scratch>/a.metal in <scratch>"
        );
        assert_eq!(without_dir("keep", ""), "keep");
    }

    use Observation::{
        ChildSignaled, Loaded, RejectedAtArchive, RejectedAtPipeline, RejectedOther,
    };

    /// 長さが 4 の倍数でなくても、flip-sparse は 3 箇所を重ならずに壊す。
    #[test]
    fn flip_sparse_flips_three_distinct_positions_for_any_length() {
        for len in 4..=64usize {
            let src = vec![0u8; len];
            let out = break_with(Breakage::FlipSparse, &src).expect("changed");
            let flipped = out.iter().filter(|&&b| b == 0xff).count();
            assert_eq!(flipped, 3, "len={len}");
        }
    }

    fn arow(setting: Setting, variant: Variant, fail: bool, result: Observation) -> ArchiveRow {
        ArchiveRow {
            setting,
            variant,
            fail_on_miss: fail,
            result,
        }
    }

    /// 基準の 2 行と、壊し方ごとの (T, F) から 1 つの設定の全行を組む。
    fn archive_rows(
        setting: Setting,
        valid: (Observation, Observation),
        other: (Observation, Observation),
        breaks: [(Observation, Observation); 5],
    ) -> Vec<ArchiveRow> {
        let mut rows = vec![
            arow(setting, Variant::Valid, true, valid.0),
            arow(setting, Variant::Valid, false, valid.1),
            arow(setting, Variant::OtherFunction, true, other.0),
            arow(setting, Variant::OtherFunction, false, other.1),
        ];
        for (b, (t, f)) in Breakage::ALL.into_iter().zip(breaks) {
            rows.push(arow(setting, Variant::Break(b), true, t));
            rows.push(arow(setting, Variant::Break(b), false, f));
        }
        rows
    }

    fn readings(rows: &[ArchiveRow]) -> Vec<&'static str> {
        read_archive_rows(rows)
            .into_iter()
            .map(|(_, r)| r.name())
            .collect()
    }

    // ART-53
    #[test]
    fn breaking_changes_the_bytes_and_keeps_the_length_where_it_should() {
        let data: Vec<u8> = (1..=64).collect();
        for b in Breakage::ALL {
            let out = break_with(b, &data).expect("breakable input");
            assert_ne!(out, data, "{}", b.name());
            let expected_len = match b {
                Breakage::TruncateHalf => data.len() / 2,
                Breakage::Empty => 0,
                _ => data.len(),
            };
            assert_eq!(out.len(), expected_len, "{}", b.name());
        }
        let sparse = break_with(Breakage::FlipSparse, &data).unwrap();
        let changed: Vec<usize> = (0..data.len()).filter(|&i| sparse[i] != data[i]).collect();
        assert_eq!(changed, vec![16, 32, 48]);
        let head = break_with(Breakage::FlipHead, &data).unwrap();
        assert!((0..16).all(|i| head[i] == data[i] ^ 0xff));
        assert_eq!(head[16..], data[16..]);
        assert_eq!(
            break_with(Breakage::FlipHead, &[7, 8, 9]).unwrap(),
            vec![!7u8, !8, !9]
        );
        assert_eq!(break_with(Breakage::FlipSparse, &[5]).unwrap(), vec![!5u8]);
        assert_eq!(break_with(Breakage::ZeroFill, &data).unwrap(), vec![0; 64]);
        for b in Breakage::ALL {
            assert_eq!(break_with(b, &[]), None, "{}", b.name());
        }
        assert_eq!(break_with(Breakage::ZeroFill, &[0, 0, 0]), None);
        assert_eq!(break_with(Breakage::Empty, &[0]), Some(Vec::new()));
        assert_eq!(break_with(Breakage::TruncateHalf, &[0]), Some(Vec::new()));
    }

    #[test]
    fn observation_names_and_child_lines_round_trip() {
        let names: Vec<&str> = Variant::ALL.iter().map(|v| v.name()).collect();
        assert_eq!(
            names,
            [
                "valid",
                "other-function",
                "flip-sparse",
                "flip-head",
                "truncate-half",
                "zero-fill",
                "empty"
            ]
        );
        for v in Variant::ALL {
            assert_eq!(Variant::from_name(v.name()), Some(v));
        }
        assert_eq!(Variant::from_name("Valid"), None);
        assert_eq!(Setting::Normal.name(), "normal");
        assert_eq!(Setting::Validation.name(), "validation");
        assert_eq!(Setting::Normal.env_value(), None);
        assert_eq!(Setting::Validation.env_value(), Some("1"));
        assert_eq!(Setting::from_env(None), Setting::Normal);
        assert_eq!(
            Setting::from_env(Some(OsStr::new("1"))),
            Setting::Validation
        );
        assert_eq!(Setting::from_env(Some(OsStr::new(""))), Setting::Validation);

        let ok = Ok(PipelineHandle::__backend_new(1, 2));
        let rejected = |kind: &'static str| -> Result<PipelineHandle, ContractError> {
            Err(ContractError::ArtifactRejected {
                kind,
                reason: String::new(),
            })
        };
        assert_eq!(Observation::from_result(&ok), Loaded);
        assert_eq!(
            Observation::from_result(&rejected("binary-archive")),
            RejectedAtArchive
        );
        assert_eq!(
            Observation::from_result(&rejected("compute-pipeline")),
            RejectedAtPipeline
        );
        assert_eq!(Observation::from_result(&rejected("msl")), RejectedOther);
        assert_eq!(
            Observation::from_result(&Err(ContractError::Timeout)),
            RejectedOther
        );
        let all = [Loaded, RejectedAtArchive, RejectedAtPipeline, RejectedOther];
        let archive_names: Vec<&str> = all.iter().map(|o| o.name(ArtifactKind::Archive)).collect();
        assert_eq!(
            archive_names,
            [
                "ok",
                "rejected-binary-archive",
                "rejected-compute-pipeline",
                "rejected-other"
            ]
        );
        for o in all {
            assert_eq!(
                Observation::from_name(ArtifactKind::Archive, o.name(ArtifactKind::Archive)),
                Some(o)
            );
        }
        assert_eq!(RejectedAtPipeline.name(ArtifactKind::Metallib), "rejected");
        assert_eq!(
            Observation::from_name(ArtifactKind::Metallib, "rejected"),
            Some(RejectedOther)
        );
        assert_eq!(
            Observation::from_name(ArtifactKind::Metallib, "rejected-other"),
            None
        );
        assert_eq!(
            Observation::from_name(ArtifactKind::Archive, "rejected"),
            None
        );
        // 子の行は child-signaled を名乗れない。親だけが作る。
        for kind in [ArtifactKind::Archive, ArtifactKind::Metallib] {
            assert_eq!(ChildSignaled.name(kind), "child-signaled");
            assert_eq!(Observation::from_name(kind, "child-signaled"), None);
        }
        assert_eq!(
            ChildLine::parse(
                "broken-child kind=archive validation=on variant=valid fail_on_miss=true result=child-signaled"
            ),
            None
        );
        assert_eq!(
            ChildLine::parse(
                "broken-child kind=metallib validation=on variant=valid fail_on_miss=none result=child-signaled"
            ),
            None
        );

        let line = ChildLine {
            kind: ArtifactKind::Archive,
            validation: Setting::Validation,
            variant: Variant::Break(Breakage::ZeroFill),
            fail_on_miss: Some(false),
            result: RejectedAtPipeline,
        };
        assert_eq!(
            line.render(),
            "broken-child kind=archive validation=on variant=zero-fill fail_on_miss=false result=rejected-compute-pipeline"
        );
        assert_eq!(ChildLine::parse(&line.render()), Some(line));
        let metallib = ChildLine {
            kind: ArtifactKind::Metallib,
            validation: Setting::Normal,
            variant: Variant::Valid,
            fail_on_miss: None,
            result: Loaded,
        };
        assert_eq!(
            metallib.render(),
            "broken-child kind=metallib validation=off variant=valid fail_on_miss=none result=ok"
        );
        assert_eq!(ChildLine::parse(&metallib.render()), Some(metallib));

        let good = metallib.render();
        let bad = [
            good.replace("broken-child", "broken-chile"),
            good.replace("kind=", "type="),
            good.replace(
                "kind=metallib validation=off",
                "validation=off kind=metallib",
            ),
            good.replace("validation=off", "validation=OFF"),
            good.replace("validation=off", "validation=maybe"),
            good.replace("variant=valid", "variant=Valid"),
            good.replace("fail_on_miss=none", "fail_on_miss=true"),
            good.replace("result=ok", "result=OK"),
            good.replace(" result=ok", ""),
            format!("{good} extra=1"),
            format!("{good} "),
            format!("{good}\n"),
            good.replace(' ', "  "),
            line.render()
                .replace("fail_on_miss=false", "fail_on_miss=none"),
            line.render()
                .replace("result=rejected-compute-pipeline", "result=rejected"),
            String::new(),
        ];
        for b in &bad {
            assert_eq!(ChildLine::parse(b), None, "{b}");
        }
    }

    #[test]
    fn archive_readings_follow_the_fixed_table() {
        use Setting::{Normal, Validation};
        let control = (Loaded, Loaded);
        let miss = (RejectedAtPipeline, Loaded);
        let rows = archive_rows(
            Normal,
            control,
            miss,
            [
                (RejectedAtArchive, RejectedAtArchive),
                (RejectedAtPipeline, Loaded),
                (RejectedAtPipeline, RejectedAtPipeline),
                (Loaded, RejectedAtPipeline),
                (RejectedAtArchive, RejectedAtPipeline),
            ],
        );
        assert_eq!(
            readings(&rows),
            [
                "rejected-at-load",
                "ignored",
                "rejected-at-pipeline",
                "used",
                "indeterminate:mixed"
            ]
        );
        let order: Vec<Variant> = read_archive_rows(&rows)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        assert_eq!(order, Variant::ALL[2..]);
        assert_eq!(
            rows[4].render(),
            "broken-archive setting=normal variant=flip-sparse fail_on_miss=true result=rejected-binary-archive"
        );
        assert_eq!(
            reading_line(
                "broken-archive",
                Normal,
                Variant::Break(Breakage::FlipHead),
                Reading::Ignored
            ),
            "broken-archive reading setting=normal variant=flip-head reading=ignored"
        );
        assert_eq!(
            reading_line(
                "broken-archive",
                Validation,
                Variant::Break(Breakage::FlipHead),
                Reading::ValidControlFailed
            ),
            "broken-archive reading setting=validation variant=flip-head reading=indeterminate:valid-control-failed"
        );

        let mixed = [(RejectedOther, RejectedOther); 5];
        let failed = archive_rows(Normal, (RejectedAtArchive, Loaded), miss, mixed);
        assert_eq!(readings(&failed), ["indeterminate:valid-control-failed"; 5]);
        let undetected = archive_rows(Normal, control, (Loaded, Loaded), mixed);
        assert_eq!(
            readings(&undetected),
            ["indeterminate:miss-control-not-detected"; 5]
        );
        let both = archive_rows(Normal, (RejectedOther, Loaded), (Loaded, Loaded), mixed);
        assert_eq!(readings(&both), ["indeterminate:valid-control-failed"; 5]);
        assert_eq!(
            readings(&archive_rows(Normal, control, miss, mixed)),
            ["indeterminate:mixed"; 5]
        );

        // 欠けた行は一致しない側に流れる。
        assert_eq!(readings(&rows[..4]), ["indeterminate:mixed"; 5]);
        assert_eq!(
            readings(&rows[2..]),
            ["indeterminate:valid-control-failed"; 5]
        );

        // 検査つきの設定は Valid の組と同じかどうかだけ。基準が外れていても使わない。
        let same = (RejectedAtPipeline, RejectedAtPipeline);
        let checked = archive_rows(
            Validation,
            same,
            (Loaded, Loaded),
            [
                same,
                (RejectedAtPipeline, Loaded),
                (Loaded, RejectedAtPipeline),
                same,
                (Loaded, Loaded),
            ],
        );
        assert_eq!(
            readings(&checked),
            [
                "same-as-valid-control",
                "differs-from-valid-control",
                "differs-from-valid-control",
                "same-as-valid-control",
                "differs-from-valid-control"
            ]
        );
        assert_eq!(
            reading_line(
                "broken-archive",
                Validation,
                Variant::Break(Breakage::Empty),
                Reading::DiffersFromValidControl
            ),
            "broken-archive reading setting=validation variant=empty reading=differs-from-valid-control"
        );

        // 検査つきの基準の子が signal で終わったら、壊し方の側が signal でも区別しない。
        let signaled = (ChildSignaled, ChildSignaled);
        for valid in [(ChildSignaled, Loaded), (Loaded, ChildSignaled), signaled] {
            for breaks in [[same; 5], [signaled; 5], [valid; 5]] {
                let rows = archive_rows(Validation, valid, (Loaded, Loaded), breaks);
                assert_eq!(readings(&rows), ["indeterminate:valid-control-failed"; 5]);
            }
        }
        // 基準が signal でなく壊し方の側だけが signal なら、組の比べのとおり。
        for broken in [
            (ChildSignaled, RejectedAtPipeline),
            (RejectedAtPipeline, ChildSignaled),
            signaled,
        ] {
            let rows = archive_rows(Validation, same, (Loaded, Loaded), [broken; 5]);
            assert_eq!(readings(&rows), ["differs-from-valid-control"; 5]);
        }
        assert_eq!(
            arow(Validation, Variant::Valid, true, ChildSignaled).render(),
            "broken-archive setting=validation variant=valid fail_on_miss=true result=child-signaled"
        );
    }

    #[test]
    fn metallib_readings_follow_the_fixed_table() {
        use Setting::{Normal, Validation};
        let mrow = |setting, variant, result| MetallibRow {
            setting,
            variant,
            result,
        };
        let rows = |setting, valid, breaks: [Observation; 5]| -> Vec<MetallibRow> {
            let mut rows = vec![mrow(setting, Variant::Valid, valid)];
            for (b, r) in Breakage::ALL.into_iter().zip(breaks) {
                rows.push(mrow(setting, Variant::Break(b), r));
            }
            rows
        };
        let names = |rows: &[MetallibRow]| -> Vec<&'static str> {
            read_metallib_rows(rows)
                .into_iter()
                .map(|(_, r)| r.name())
                .collect()
        };

        let normal = rows(
            Normal,
            Loaded,
            [Loaded, RejectedOther, Loaded, RejectedOther, RejectedOther],
        );
        assert_eq!(
            names(&normal),
            ["loaded", "rejected", "loaded", "rejected", "rejected"]
        );
        let order: Vec<Variant> = read_metallib_rows(&normal)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        assert_eq!(order, Variant::ALL[2..]);
        assert_eq!(
            normal[1].render(),
            "broken-metallib setting=normal variant=flip-sparse result=ok"
        );
        assert_eq!(
            normal[2].render(),
            "broken-metallib setting=normal variant=flip-head result=rejected"
        );
        assert_eq!(
            reading_line(
                "broken-metallib",
                Normal,
                Variant::Break(Breakage::Empty),
                Reading::Rejected
            ),
            "broken-metallib reading setting=normal variant=empty reading=rejected"
        );
        assert_eq!(
            reading_line(
                "broken-metallib",
                Normal,
                Variant::Break(Breakage::Empty),
                Reading::Loaded
            ),
            "broken-metallib reading setting=normal variant=empty reading=loaded"
        );
        assert_eq!(
            reading_line(
                "broken-metallib",
                Validation,
                Variant::Break(Breakage::Empty),
                Reading::ValidControlFailed
            ),
            "broken-metallib reading setting=validation variant=empty reading=indeterminate:valid-control-failed"
        );

        let failed = rows(Normal, RejectedOther, [Loaded; 5]);
        assert_eq!(names(&failed), ["indeterminate:valid-control-failed"; 5]);
        assert_eq!(
            names(&normal[1..]),
            ["indeterminate:valid-control-failed"; 5]
        );
        assert_eq!(names(&normal[..1]), ["indeterminate:mixed"; 5]);

        let checked = rows(
            Validation,
            RejectedOther,
            [RejectedOther, Loaded, RejectedOther, Loaded, Loaded],
        );
        assert_eq!(
            names(&checked),
            [
                "same-as-valid-control",
                "differs-from-valid-control",
                "same-as-valid-control",
                "differs-from-valid-control",
                "differs-from-valid-control"
            ]
        );

        // 検査つきの基準の子が signal で終わったら、壊し方の側が signal でも区別しない。
        for breaks in [[ChildSignaled; 5], [Loaded; 5], [RejectedOther; 5]] {
            let signaled = rows(Validation, ChildSignaled, breaks);
            assert_eq!(names(&signaled), ["indeterminate:valid-control-failed"; 5]);
        }
        // 基準が拒否か読み込めた場合に壊し方の側だけが signal なら、区別できる。
        for valid in [RejectedOther, Loaded] {
            let broken = rows(Validation, valid, [ChildSignaled; 5]);
            assert_eq!(names(&broken), ["differs-from-valid-control"; 5]);
        }
        assert_eq!(
            mrow(Validation, Variant::Valid, ChildSignaled).render(),
            "broken-metallib setting=validation variant=valid result=child-signaled"
        );
    }

    #[test]
    fn missing_rows_never_read_as_same_or_used() {
        // 基準と対象の行がともに欠けても一致にならない。
        let none: Vec<ArchiveRow> = vec![arow(Setting::Validation, Variant::Valid, true, Loaded)];
        assert!(
            read_archive_rows(&none)
                .iter()
                .all(|(_, r)| *r == Reading::Mixed)
        );
        // fail_on_miss=false の行が欠けた Loaded は Used にならない。
        let mut rows = archive_rows(
            Setting::Normal,
            (Loaded, Loaded),
            (RejectedAtPipeline, RejectedAtPipeline),
            [(Loaded, Loaded); 5],
        );
        rows.retain(|r| !(r.variant == Variant::Break(Breakage::ALL[0]) && !r.fail_on_miss));
        let got = read_archive_rows(&rows);
        assert_eq!(got[0].1, Reading::Mixed);
        assert_eq!(got[1].1, Reading::Used);
        // metallib も同様。
        let mrows: Vec<MetallibRow> = vec![MetallibRow {
            setting: Setting::Validation,
            variant: Variant::Valid,
            result: Loaded,
        }];
        assert!(
            read_metallib_rows(&mrows)
                .iter()
                .all(|(_, r)| *r == Reading::Mixed)
        );
    }

    #[test]
    fn metallib_rejection_variants_read_as_rejected() {
        for rejected in [RejectedOther, RejectedAtArchive, RejectedAtPipeline] {
            let mut rows = vec![MetallibRow {
                setting: Setting::Normal,
                variant: Variant::Valid,
                result: Loaded,
            }];
            for b in Breakage::ALL {
                rows.push(MetallibRow {
                    setting: Setting::Normal,
                    variant: Variant::Break(b),
                    result: rejected,
                });
            }
            assert!(
                read_metallib_rows(&rows)
                    .iter()
                    .all(|(_, r)| *r == Reading::Rejected)
            );
        }
        // 検査つきでは、基準が RejectedOther で対象が別の拒否でも拒否同士は一致。
        let mut rows = vec![MetallibRow {
            setting: Setting::Validation,
            variant: Variant::Valid,
            result: RejectedOther,
        }];
        for b in Breakage::ALL {
            rows.push(MetallibRow {
                setting: Setting::Validation,
                variant: Variant::Break(b),
                result: RejectedAtPipeline,
            });
        }
        assert!(
            read_metallib_rows(&rows)
                .iter()
                .all(|(_, r)| *r == Reading::SameAsValidControl)
        );
    }

    /// ダミーの子の試験の名前。
    const DUMMY_TEST_NAME: &str = "metal_broken_artifact_device_tests::pure_tests::dummy_child";
    /// ダミーの子の役を渡す環境変数。
    const DUMMY_ENV: &str = "FANDHE_BROKEN_ARTIFACT_DUMMY";

    fn current_exe() -> PathBuf {
        std::env::current_exe().expect("current exe")
    }

    fn archive_role(variant: Variant, fail: bool) -> Role {
        Role {
            kind: ArtifactKind::Archive,
            variant,
            fail_on_miss: Some(fail),
        }
    }

    fn sample_line(role: &Role, setting: Setting, result: Observation) -> String {
        ChildLine {
            kind: role.kind,
            validation: setting,
            variant: role.variant,
            fail_on_miss: role.fail_on_miss,
            result,
        }
        .render()
    }

    /// ダミーの子の役を演じる。環境変数が無ければ何もしない。
    #[test]
    fn dummy_child() {
        let role = archive_role(Variant::Valid, true);
        match std::env::var(DUMMY_ENV).as_deref() {
            Ok("print-line") => println!("{}", sample_line(&role, Setting::Normal, Loaded)),
            Ok("print-two") => {
                println!("{}", sample_line(&role, Setting::Normal, Loaded));
                println!("{}", sample_line(&role, Setting::Normal, RejectedOther));
            }
            Ok("sleep") => std::thread::sleep(Duration::from_secs(120)),
            Ok("fail") => std::process::exit(3),
            Ok("print-line-validation") => {
                println!("{}", sample_line(&role, Setting::Validation, Loaded));
            }
            Ok("print-two-validation") => {
                println!("{}", sample_line(&role, Setting::Validation, Loaded));
                println!("{}", sample_line(&role, Setting::Validation, RejectedOther));
            }
            Ok("print-signaled-line") => {
                let line = "broken-child kind=archive validation=on variant=valid fail_on_miss=true result=child-signaled";
                println!("{line}");
            }
            Ok("abort") => std::process::abort(),
            _ => {}
        }
    }

    fn dummy(role: &str, setting: Setting) -> Command {
        child_command(
            &current_exe(),
            DUMMY_TEST_NAME,
            false,
            setting,
            &[(DUMMY_ENV, OsStr::new(role))],
        )
    }

    /// `--list` の出力で `name: test` の行の数。
    fn listed_count(name: &str) -> usize {
        let out = Command::new(current_exe())
            .arg("--list")
            .output()
            .expect("list");
        let expected = format!("{name}: test");
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| *l == expected)
            .count()
    }

    #[test]
    fn the_child_test_names_are_listed_as_expected() {
        let child = if cfg!(target_os = "macos") { 1 } else { 0 };
        assert_eq!(listed_count(CHILD_TEST_NAME), child);
        assert_eq!(listed_count(DUMMY_TEST_NAME), 1);
    }

    #[test]
    fn the_constants_are_fixed() {
        assert_eq!(ROLE_ENV, "FANDHE_BROKEN_ARTIFACT_ROLE");
        assert_eq!(PATH_ENV, "FANDHE_BROKEN_ARTIFACT_PATH");
        assert_eq!(SHADER_VALIDATION_ENV, "MTL_SHADER_VALIDATION");
        assert_eq!(CHILD_LIMIT, Duration::from_secs(120));
        assert_eq!(MAX_CHILD_OUTPUT, 1 << 20);
    }

    #[test]
    fn the_role_round_trips_and_rejects_other_values() {
        for variant in Variant::ALL {
            for fail in [true, false] {
                let role = archive_role(variant, fail);
                let text = role_value(&role);
                assert_eq!(parse_role(Some(&text)), Ok(Some(role)), "{text}");
            }
            let role = Role {
                kind: ArtifactKind::Metallib,
                variant,
                fail_on_miss: None,
            };
            let text = role_value(&role);
            assert_eq!(parse_role(Some(&text)), Ok(Some(role)), "{text}");
        }
        assert_eq!(
            role_value(&archive_role(Variant::Break(Breakage::Empty), false)),
            "archive/empty/false"
        );
        assert_eq!(parse_role(None), Ok(None));
        for bad in [
            "archive/valid/none",
            "metallib/valid/true",
            "metallib/valid/false",
            "archive/valid",
            "archive/valid/true/x",
            "Archive/valid/true",
            "archive/Valid/true",
            "archive/valid/TRUE",
            "archive/unknown/true",
            "other/valid/true",
            "",
        ] {
            assert_eq!(parse_role(Some(bad)), Err(RoleError), "{bad}");
        }
    }

    #[test]
    fn the_child_command_passes_the_role_and_sets_or_drops_shader_validation() {
        let role = role_value(&archive_role(Variant::Valid, true));
        for (setting, expected) in [
            (Setting::Normal, None),
            (Setting::Validation, Some(OsStr::new("1"))),
        ] {
            let command = child_command(
                &current_exe(),
                CHILD_TEST_NAME,
                true,
                setting,
                &[
                    (ROLE_ENV, OsStr::new(&role)),
                    (PATH_ENV, OsStr::new("/x/y")),
                ],
            );
            let args: Vec<String> = command
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            assert_eq!(
                args,
                [
                    "--exact",
                    CHILD_TEST_NAME,
                    "--ignored",
                    "--nocapture",
                    "--test-threads=1"
                ]
            );
            let envs: Vec<_> = command.get_envs().collect();
            let value = |name: &str| envs.iter().find(|(n, _)| *n == name).map(|(_, v)| *v);
            assert_eq!(value(ROLE_ENV), Some(Some(OsStr::new(&role))));
            assert_eq!(value(PATH_ENV), Some(Some(OsStr::new("/x/y"))));
            assert_eq!(value(SHADER_VALIDATION_ENV), Some(expected));
            assert_eq!(command.get_program(), current_exe().as_os_str());
        }
    }

    #[test]
    fn a_parent_with_shader_validation_set_fails_with_a_fixed_message() {
        assert_eq!(require_no_shader_validation(None), Ok(()));
        let err = require_no_shader_validation(Some(OsStr::new("secret-value"))).unwrap_err();
        assert!(!err.contains("secret-value"));
        assert!(err.contains(SHADER_VALIDATION_ENV));
    }

    #[test]
    fn the_child_line_is_read_once_even_after_the_harness_prefix() {
        let role = archive_role(Variant::Break(Breakage::ZeroFill), false);
        let line = sample_line(&role, Setting::Validation, RejectedAtPipeline);
        let prefixed = format!("test some::name ... {line}\n");
        assert_eq!(
            child_line_from(&prefixed, &role, Setting::Validation),
            Ok(RejectedAtPipeline)
        );
        assert_eq!(
            child_line_from(&format!("{line}\n"), &role, Setting::Validation),
            Ok(RejectedAtPipeline)
        );
        // 0 行・2 行。
        for text in [
            String::new(),
            "running 0 tests\n".to_string(),
            format!("{line}\n{line}\n"),
        ] {
            assert_eq!(
                child_line_from(&text, &role, Setting::Validation),
                Err(CheckError::ChildLines)
            );
        }
        // 頼んだ値との食い違い。
        let text = format!("{line}\n");
        assert!(child_line_from(&text, &role, Setting::Normal).is_err());
        assert!(
            child_line_from(
                &text,
                &archive_role(Variant::Break(Breakage::ZeroFill), true),
                Setting::Validation
            )
            .is_err()
        );
        assert!(
            child_line_from(
                &text,
                &archive_role(Variant::Break(Breakage::Empty), false),
                Setting::Validation
            )
            .is_err()
        );
        let metallib = Role {
            kind: ArtifactKind::Metallib,
            variant: role.variant,
            fail_on_miss: None,
        };
        assert!(child_line_from(&text, &metallib, Setting::Validation).is_err());
        // 読めない行は数えない。
        assert!(
            child_line_from("broken-child kind=archive\n", &role, Setting::Validation).is_err()
        );
    }

    #[test]
    fn the_last_nonblank_line_skips_trailing_blank_lines() {
        assert_eq!(last_nonblank_line("a\nb\n"), Some("b".to_owned()));
        assert_eq!(last_nonblank_line("a\nb\n\n  \n\t\n"), Some("b".to_owned()));
        assert_eq!(last_nonblank_line("only"), Some("only".to_owned()));
        assert_eq!(last_nonblank_line(""), None);
        assert_eq!(last_nonblank_line("\n \n"), None);
    }

    #[test]
    fn a_dummy_child_line_is_collected_and_a_failing_or_late_child_fails() {
        let role = archive_role(Variant::Valid, true);
        let text = run_child(dummy("print-line", Setting::Normal), CHILD_LIMIT).expect("run");
        assert_eq!(child_line_from(&text, &role, Setting::Normal), Ok(Loaded));
        let text = run_child(dummy("print-two", Setting::Normal), CHILD_LIMIT).expect("run");
        assert!(child_line_from(&text, &role, Setting::Normal).is_err());
        assert!(matches!(
            run_child(dummy("fail", Setting::Normal), CHILD_LIMIT),
            Err(RunError::Failed {
                code: Some(3),
                signal: None,
                ..
            })
        ));
        let started = Instant::now();
        assert_eq!(
            run_child(dummy("sleep", Setting::Normal), Duration::from_millis(200)),
            Err(RunError::TimedOut)
        );
        assert!(started.elapsed() < Duration::from_secs(60));
    }

    /// ダミーの子を起こして `observe_child` に渡す。
    fn observed(
        role_name: &str,
        setting: Setting,
        limit: Duration,
    ) -> Result<Observation, ObserveError> {
        let role = archive_role(Variant::Valid, true);
        observe_child(run_child(dummy(role_name, setting), limit), &role, setting)
    }

    // ART-53
    #[test]
    fn only_a_signaled_child_under_validation_becomes_an_observation() {
        use Setting::{Normal, Validation};
        #[cfg(unix)]
        {
            assert_eq!(
                observed("abort", Validation, CHILD_LIMIT),
                Ok(ChildSignaled)
            );
            assert!(matches!(
                observed("abort", Normal, CHILD_LIMIT),
                Err(ObserveError::Run(RunError::Failed {
                    code: None,
                    signal: Some(_),
                    ..
                }))
            ));
        }
        for setting in [Normal, Validation] {
            assert!(matches!(
                observed("fail", setting, CHILD_LIMIT),
                Err(ObserveError::Run(RunError::Failed {
                    code: Some(3),
                    signal: None,
                    ..
                }))
            ));
            assert_eq!(
                observed("sleep", setting, Duration::from_millis(200)),
                Err(ObserveError::Run(RunError::TimedOut))
            );
            assert_eq!(
                observed("print-signaled-line", setting, CHILD_LIMIT),
                Err(ObserveError::Check(CheckError::ChildLines))
            );
            assert_eq!(
                observed("print-two", setting, CHILD_LIMIT),
                Err(ObserveError::Check(CheckError::ChildLines))
            );
            assert_eq!(
                observed("none", setting, CHILD_LIMIT),
                Err(ObserveError::Check(CheckError::ChildLines))
            );
        }
        // 設定の食い違い。
        assert_eq!(
            observed("print-line", Validation, CHILD_LIMIT),
            Err(ObserveError::Check(CheckError::ChildLines))
        );
        assert_eq!(
            observed("print-line-validation", Validation, CHILD_LIMIT),
            Ok(Loaded)
        );
        assert_eq!(
            observed("print-two-validation", Validation, CHILD_LIMIT),
            Err(ObserveError::Check(CheckError::ChildLines))
        );
    }

    /// signal で終わった子の結果。unix は実際に子を流し、それ以外は同じ形の結果を返す。
    fn signaled_child(setting: Setting) -> Result<String, RunError> {
        #[cfg(unix)]
        {
            run_child(dummy("abort", setting), CHILD_LIMIT)
        }
        #[cfg(not(unix))]
        {
            let _ = setting;
            Err(RunError::Failed {
                code: None,
                signal: Some(6),
                last_stdout_line: None,
            })
        }
    }

    // ART-53
    #[test]
    fn the_remaining_children_run_after_a_signaled_child() {
        use Setting::{Normal, Validation};
        // 最初の役（valid）だけ signal で終わる子を起こし、ほかは自分の行を返す。
        let mut calls = 0;
        let archives = observe_archives(Validation, |role| {
            calls += 1;
            if calls == 1 {
                signaled_child(Validation)
            } else {
                Ok(sample_line(role, Validation, RejectedOther))
            }
        })
        .expect("validation rows");
        assert_eq!(calls, 14);
        assert_eq!(archives.len(), 14);
        assert_eq!(archives[0].result, ChildSignaled);
        assert_eq!(archives[13].result, RejectedOther);
        assert_eq!(
            readings(&archives),
            ["indeterminate:valid-control-failed"; 5]
        );
        let mut calls = 0;
        let metallibs = observe_metallibs(Validation, |role| {
            calls += 1;
            if calls == 1 {
                signaled_child(Validation)
            } else {
                Ok(sample_line(role, Validation, RejectedOther))
            }
        })
        .expect("validation rows");
        assert_eq!(calls, 6);
        assert_eq!(metallibs.len(), 6);
        assert_eq!(metallibs[0].result, ChildSignaled);
        assert_eq!(metallibs[5].result, RejectedOther);
        assert!(
            read_metallib_rows(&metallibs)
                .iter()
                .all(|(_, r)| *r == Reading::ValidControlFailed)
        );
        // 通常の設定の分と足して 28 と 12。
        let normal_archives =
            observe_archives(Normal, |role| Ok(sample_line(role, Normal, Loaded)))
                .expect("normal rows");
        let normal_metallibs =
            observe_metallibs(Normal, |role| Ok(sample_line(role, Normal, Loaded)))
                .expect("normal rows");
        assert_eq!(normal_archives.len() + archives.len(), 28);
        assert_eq!(normal_metallibs.len() + metallibs.len(), 12);
        // 通常の設定の signal は失敗になり、そこで止まる。
        let mut calls = 0;
        let failed = observe_archives(Normal, |_| {
            calls += 1;
            signaled_child(Normal)
        });
        assert!(failed.is_err());
        assert_eq!(calls, 1);
    }

    #[test]
    fn scratch_directories_are_distinct_and_removed_on_drop() {
        let a = ScratchDir::new("t").expect("a");
        let b = ScratchDir::new("t").expect("b");
        assert_ne!(a.path(), b.path());
        let name = a.path().file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.contains(&std::process::id().to_string()));
        assert!(a.path().is_dir());
        let kept = a.path().to_path_buf();
        drop(a);
        assert!(!kept.exists());
        assert!(b.path().is_dir());
    }
}

/// device に触る部分と、それを使う `#[ignore]` 付きの試験。
#[cfg(target_os = "macos")]
mod device {
    use std::ffi::OsStr;
    use std::fs;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::execution::MslMathMode;

    use super::{
        ArchiveRow, ArtifactKind, Breakage, CHILD_LIMIT, CHILD_TEST_NAME, ChildLine, Observation,
        PATH_ENV, ROLE_ENV, Reading, Role, SHADER_VALIDATION_ENV, ScratchDir, Setting, Variant,
        break_with, child_command, observe_archives, parse_role, read_archive_rows, reading_line,
        require_no_shader_validation, role_value, run_child,
    };
    use super::{
        METAL_COMPILE_ARGS, METALLIB_LINK_ARGS, MetallibRow, metallib_file_name, observe_metallibs,
        read_metallib_rows, without_dir,
    };
    use crate::backend_metal::MetalDeviceProvider;
    use crate::metal_options_parity_device_tests::Kernel;
    use crate::metal_options_parity_device_tests::plan;
    use fandhe_silicon_core::parity::case_inputs::{CaseId, CaseInput};
    use std::process::Command;

    fn request_device() -> Box<dyn Device> {
        MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .unwrap_or_else(|_| panic!("device request failed"))
    }

    /// 子の役。環境変数の役に応じて binary archive または metallib を読み込ませ、観察の行を 1 つ出す。
    // ART-53
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn broken_artifact_child() {
        // 非 UTF-8 は未設定と区別して拒否する。
        let value = std::env::var_os(ROLE_ENV);
        let text = value
            .as_deref()
            .map(|v| v.to_str().expect("unsupported role value"));
        let role = match parse_role(text) {
            Ok(Some(role)) => role,
            Ok(None) => return,
            Err(_) => panic!("unsupported role value"),
        };
        if (role.kind, role.fail_on_miss) == (ArtifactKind::Metallib, None) {
            metallib_child(role);
            return;
        }
        let fail_on_miss = match (role.kind, role.fail_on_miss) {
            (ArtifactKind::Archive, Some(fail)) => fail,
            _ => panic!("unsupported role kind"),
        };
        let path = std::path::PathBuf::from(std::env::var_os(PATH_ENV).expect("path variable"));
        assert!(path.is_absolute(), "path must be absolute");
        let device = request_device();
        let hooks = device.artifact_hooks().expect("artifact hooks");
        let kernel = Kernel::Relu;
        let result = hooks.create_pipeline_from_archive_path(
            kernel.source(),
            kernel.entry(),
            MslMathMode::Safe,
            &path,
            fail_on_miss,
        );
        let line = ChildLine {
            kind: role.kind,
            validation: Setting::from_env(std::env::var_os(SHADER_VALIDATION_ENV).as_deref()),
            variant: role.variant,
            fail_on_miss: role.fail_on_miss,
            result: Observation::from_result(&result),
        };
        println!("{}", line.render());
    }

    /// metallib の役の子。relu の入口と宣言で読み込ませ、観察の行を 1 つ出す。
    fn metallib_child(role: Role) {
        let path = std::path::PathBuf::from(std::env::var_os(PATH_ENV).expect("path variable"));
        assert!(path.is_absolute(), "path must be absolute");
        let input = match CaseId::E2.input() {
            Ok(CaseInput::Relu(values)) => CaseInput::Relu(values),
            _ => panic!("the relu case input is unavailable"),
        };
        let plan = plan(&input).unwrap_or_else(|_| panic!("the relu plan cannot be built"));
        let specs = plan.specs();
        let device = request_device();
        let hooks = device.artifact_hooks().expect("artifact hooks");
        let result =
            hooks.create_pipeline_checked_from_metallib(&path, Kernel::Relu.entry(), &specs);
        let line = ChildLine {
            kind: role.kind,
            validation: Setting::from_env(std::env::var_os(SHADER_VALIDATION_ENV).as_deref()),
            variant: role.variant,
            fail_on_miss: None,
            result: Observation::from_result(&result),
        };
        println!("{}", line.render());
    }

    /// 親が作る 7 つのファイルの名前。
    fn file_name(variant: Variant) -> String {
        format!("{}.archive", variant.name())
    }

    /// relu の archive（`valid`）と gemm の archive（`other-function`）と、5 つの壊し方のファイルを書く。
    fn write_archives(dir: &ScratchDir) {
        let device = request_device();
        let hooks = device.artifact_hooks().expect("artifact hooks");
        let write = |kernel: Kernel, variant: Variant| {
            hooks
                .compile_and_write_binary_archive(
                    kernel.source(),
                    kernel.entry(),
                    MslMathMode::Safe,
                    &dir.path().join(file_name(variant)),
                )
                .unwrap_or_else(|_| panic!("archive write failed"))
        };
        let valid = write(Kernel::Relu, Variant::Valid);
        write(Kernel::Gemm, Variant::OtherFunction);
        for b in Breakage::ALL {
            let broken = break_with(b, &valid).unwrap_or_else(|| panic!("breaking failed"));
            fs::write(dir.path().join(file_name(Variant::Break(b))), broken)
                .unwrap_or_else(|_| panic!("write failed"));
        }
    }

    /// 壊した binary archive を、2 つの設定と 2 通りの `fail_on_archive_miss` で別プロセスに読み込ませる。
    // ART-53
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn broken_binary_archives_are_observed_under_both_settings() {
        if let Err(message) =
            require_no_shader_validation(std::env::var_os(SHADER_VALIDATION_ENV).as_deref())
        {
            panic!("{message}");
        }
        let exe = std::env::current_exe().expect("current exe");
        let dir = ScratchDir::new("archives").expect("scratch directory");
        let kept = dir.path().to_path_buf();
        write_archives(&dir);
        let mut per_setting: Vec<(Setting, Vec<ArchiveRow>)> = Vec::new();
        for setting in [Setting::Normal, Setting::Validation] {
            let rows = observe_archives(setting, |role| {
                let value = role_value(role);
                let path = dir.path().join(file_name(role.variant));
                let command = child_command(
                    &exe,
                    CHILD_TEST_NAME,
                    true,
                    setting,
                    &[(ROLE_ENV, OsStr::new(&value)), (PATH_ENV, path.as_os_str())],
                );
                run_child(command, CHILD_LIMIT)
            })
            .unwrap_or_else(|message| panic!("{message}"));
            per_setting.push((setting, rows));
        }
        for (_, rows) in &per_setting {
            assert_eq!(rows.len(), 14);
        }
        assert_eq!(per_setting.iter().map(|(_, r)| r.len()).sum::<usize>(), 28);
        // 読みの行は全部先に出し、後片付けを済ませてから、基準の子が成り立たない回を失敗にする。
        let mut failed_controls: Vec<String> = Vec::new();
        for (setting, rows) in &per_setting {
            for (variant, reading) in read_archive_rows(rows) {
                println!(
                    "{}",
                    reading_line("broken-archive", *setting, variant, reading)
                );
                if reading == Reading::ValidControlFailed {
                    failed_controls.push(format!(
                        "setting={} variant={}",
                        setting.name(),
                        variant.name()
                    ));
                }
            }
        }
        drop(dir);
        assert!(!kept.exists());
        assert!(
            failed_controls.is_empty(),
            "valid control child failed: {}",
            failed_controls.join(", ")
        );
    }

    /// 標準エラーからパスを除いて、成功を確かめる。
    fn expect_success(out: &std::process::Output, what: &str, dir: &ScratchDir) {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let dir_text = dir.path().to_string_lossy();
        assert!(
            out.status.success(),
            "{what} failed: {}",
            without_dir(&stderr, &dir_text)
        );
    }

    /// relu の MSL から `valid.metallib` を作り、5 つの壊し方のファイルを書く。
    fn write_metallibs(dir: &ScratchDir) {
        let metal = dir.path().join("relu.metal");
        let air = dir.path().join("relu.air");
        let valid_path = dir.path().join(metallib_file_name(Variant::Valid));
        fs::write(&metal, Kernel::Relu.source()).expect("write metal source");
        let compiled = Command::new("/usr/bin/xcrun")
            .args(METAL_COMPILE_ARGS)
            .arg(&air)
            .arg(&metal)
            .output()
            .expect("run xcrun metal");
        expect_success(&compiled, "metal", dir);
        let linked = Command::new("/usr/bin/xcrun")
            .args(METALLIB_LINK_ARGS)
            .arg(&valid_path)
            .arg(&air)
            .output()
            .expect("run xcrun metallib");
        expect_success(&linked, "metallib", dir);
        let valid = fs::read(&valid_path).expect("read metallib");
        for b in Breakage::ALL {
            let broken = break_with(b, &valid).unwrap_or_else(|| panic!("breaking failed"));
            fs::write(
                dir.path().join(metallib_file_name(Variant::Break(b))),
                broken,
            )
            .unwrap_or_else(|_| panic!("write failed"));
        }
    }

    /// 壊した metallib を、2 つの設定で別プロセスに読み込ませる。
    // ART-53
    #[test]
    #[ignore = "requires the Metal toolchain; run only in a dedicated device session"]
    fn broken_metallibs_are_observed_under_both_settings() {
        if let Err(message) =
            require_no_shader_validation(std::env::var_os(SHADER_VALIDATION_ENV).as_deref())
        {
            panic!("{message}");
        }
        let exe = std::env::current_exe().expect("current exe");
        let dir = ScratchDir::new("metallibs").expect("scratch directory");
        let kept = dir.path().to_path_buf();
        write_metallibs(&dir);
        let mut per_setting: Vec<(Setting, Vec<MetallibRow>)> = Vec::new();
        for setting in [Setting::Normal, Setting::Validation] {
            let rows = observe_metallibs(setting, |role| {
                let value = role_value(role);
                let path = dir.path().join(metallib_file_name(role.variant));
                let command = child_command(
                    &exe,
                    CHILD_TEST_NAME,
                    true,
                    setting,
                    &[(ROLE_ENV, OsStr::new(&value)), (PATH_ENV, path.as_os_str())],
                );
                run_child(command, CHILD_LIMIT)
            })
            .unwrap_or_else(|message| panic!("{message}"));
            per_setting.push((setting, rows));
        }
        for (_, rows) in &per_setting {
            assert_eq!(rows.len(), 6);
        }
        assert_eq!(per_setting.iter().map(|(_, r)| r.len()).sum::<usize>(), 12);
        // 読みの行は全部先に出し、後片付けを済ませてから、基準の子が成り立たない回を失敗にする。
        let mut failed_controls: Vec<String> = Vec::new();
        for (setting, rows) in &per_setting {
            for (variant, reading) in read_metallib_rows(rows) {
                println!(
                    "{}",
                    reading_line("broken-metallib", *setting, variant, reading)
                );
                if reading == Reading::ValidControlFailed {
                    failed_controls.push(format!(
                        "setting={} variant={}",
                        setting.name(),
                        variant.name()
                    ));
                }
            }
        }
        drop(dir);
        assert!(!kept.exists());
        assert!(
            failed_controls.is_empty(),
            "valid control child failed: {}",
            failed_controls.join(", ")
        );
    }
}
