//! 検証の変数を付けた子プロセスの枠（TASK-1571 のポインタ）: 起動・期限・結果の 1 行。
//!
//! device の要る試験は `imp` の下にあり、親の試験が `child_command` と `run` で自分自身を子として起こす。
//! この module は device に触らないので、OS に依らず試験する。
//!
//! 子を残さない守りは 3 つある。
//! - 親の期限: `run` が過ぎた子を止めて回収する。親の試験の panic でも、`Running` の `Drop` が止める
//! - 親の消滅: 子の標準入力は親だけが持つ管で、子の `watch_parent` は閉じたのを見て終わる
//! - 子の期限: `watch_parent` は、親の期限より長い自分の期限でも終わる

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Read};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use fandhe_silicon_core::error::ContractError;

use super::validation_report::report_of_log;

/// 親が子を待つ上限。子の中の待ちの合計より長い。
pub(super) const CHILD_LIMIT: Duration = Duration::from_secs(180);

/// 子が自分で終わるまでの上限。生きている親は `CHILD_LIMIT` で先に止める。
pub(super) const SELF_LIMIT: Duration = Duration::from_secs(240);

/// 止めた子の回収を待つ上限。
const REAP_LIMIT: Duration = Duration::from_secs(5);

/// 子が終わった後に、管 1 本の残りを待つ上限。
const READ_LIMIT: Duration = Duration::from_secs(5);

const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// 管 1 本から取り込む上限。超えた分は読み捨て、子を塞がない。
const MAX_OUTPUT: usize = 1 << 20;

/// 親が消えたときと、自分の期限が過ぎたときの、子の終了コード。
const PARENT_GONE: i32 = 97;
const SELF_EXPIRED: i32 = 98;

/// 不正なカーネルを投入する試験を流してよいことを、流す人が示す変数。Metal の変数ではないので、子にもそのまま渡る。
pub(super) const KINDS_REQUEST: &str = "FS_TEST_VALIDATION_KINDS";

/// `KINDS_REQUEST` の値が `1` のときだけ `Ok`。それ以外は、流し方を示す文を返す。
///
/// 名前を絞らずに `--ignored` を付けた実行で、不正なカーネルがほかの device の試験と並んで走らないようにする。
pub(super) fn check_kinds_request(value: Option<&OsStr>) -> Result<(), String> {
    if value == Some(OsStr::new("1")) {
        return Ok(());
    }
    Err(format!(
        "this test submits an invalid kernel and was not started; run one kind at a time with \
        {KINDS_REQUEST}=1 cargo test -p fandhe-silicon-contract --features \
        backend-metal,native-blocking-wait,shader-validation,graphics --lib -- \
        --ignored --test-threads=1 --nocapture <test name>"
    ))
}

/// 子に付ける検証の変数。
const VALIDATION_VARIABLES: [(&str, &str); 2] = [
    ("MTL_SHADER_VALIDATION", "1"),
    ("MTL_SHADER_VALIDATION_DEFAULT_STATE", "none"),
];

/// 子に渡す Metal の変数。ここに無い Metal の変数は、どちらでも渡さない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ChildVariables {
    /// 1 つも渡さない。
    Empty,
    /// 検証の変数（`VALIDATION_VARIABLES`）だけを渡す。
    Validation,
}

impl ChildVariables {
    fn list(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Empty => &[],
            Self::Validation => &VALIDATION_VARIABLES,
        }
    }
}

fn is_metal_variable(name: &str) -> bool {
    name.starts_with("MTL_") || name.starts_with("METAL_")
}

/// `inherited` のうち Metal の変数を子から外し、`variables` だけを付ける。このプロセスの環境は変えない。
fn set_environment(
    command: &mut Command,
    variables: ChildVariables,
    inherited: impl Iterator<Item = OsString>,
) {
    for name in inherited {
        if is_metal_variable(&name.to_string_lossy()) {
            command.env_remove(name);
        }
    }
    command.envs(variables.list().iter().copied());
}

/// 子が受けた環境の Metal の変数が、検証の変数とちょうど同じか。
pub(super) fn has_only_the_validation_environment(
    received: impl Iterator<Item = (OsString, OsString)>,
) -> bool {
    has_only_the_variables(ChildVariables::Validation, received)
}

/// 子が受けた環境の Metal の変数が、`variables` とちょうど同じか。
pub(super) fn has_only_the_variables(
    variables: ChildVariables,
    received: impl Iterator<Item = (OsString, OsString)>,
) -> bool {
    let mut found: Vec<(String, String)> = received
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .filter(|(name, _)| is_metal_variable(name))
        .collect();
    found.sort();
    let mut expected: Vec<(String, String)> = variables
        .list()
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    expected.sort();
    found == expected
}

/// 検証の変数を付けて、`child_command_with` と同じ子を組み立てる。
pub(super) fn child_command(test: &str, role: &str, value: &str) -> io::Result<Command> {
    child_command_with(ChildVariables::Validation, test, role, value)
}

/// この試験のバイナリを、`#[ignore]` 付きの試験 `test` だけを流す子として組み立てる。
///
/// `test` は crate の名前を除いた全体の名前。子の役は変数 `role` に `value` で渡す。
pub(super) fn child_command_with(
    variables: ChildVariables,
    test: &str,
    role: &str,
    value: &str,
) -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args([
        "--ignored",
        "--exact",
        test,
        "--test-threads=1",
        "--nocapture",
    ]);
    set_environment(
        &mut command,
        variables,
        std::env::vars_os().map(|(name, _)| name),
    );
    command.env(role, value);
    Ok(command)
}

/// 子の終わり方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ended {
    Succeeded,
    /// 成功でない終了。シグナルで止まったときの `code` は `None`。
    Failed {
        code: Option<i32>,
    },
    /// 期限を過ぎたので止めて、回収した。
    TimedOut,
    /// 期限を過ぎたので止めたが、回収できなかった。子が残っていることがある。
    Stuck,
}

/// 子の終わり方と、そこまでに読めた出力。`stderr` は、呼び出し側が標準エラーを管にしたときだけ入る。
#[derive(Debug)]
pub(super) struct Finished {
    pub(super) ended: Ended,
    pub(super) stdout: String,
    pub(super) stderr: String,
}

/// 別のスレッドが読み続ける管と、そこまでに取り込んだ分。
struct Captured {
    kept: Arc<Mutex<Vec<u8>>>,
    ended: mpsc::Receiver<()>,
}

impl Captured {
    fn start(mut pipe: impl Read + Send + 'static) -> io::Result<Self> {
        let (sender, ended) = mpsc::channel();
        let kept = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&kept);
        std::thread::Builder::new().spawn(move || {
            let mut chunk = [0; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(count) => {
                        let mut kept = shared.lock().unwrap_or_else(PoisonError::into_inner);
                        let room = MAX_OUTPUT.saturating_sub(kept.len());
                        kept.extend_from_slice(&chunk[..count.min(room)]);
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = sender.send(());
        })?;
        Ok(Self { kept, ended })
    }

    /// 読み終わりを待って、取り込んだ文を返す。孫が管を握っていても戻れるように、待ちには上限がある。
    fn text(&self) -> String {
        let _ = self.ended.recv_timeout(READ_LIMIT);
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&kept).into_owned()
    }
}

/// 動いている子。落とすと、回収していなければ止める。
struct Running {
    child: Child,
    /// 子の `watch_parent` が読む管の、親の側。このプロセスが消えると閉じる。
    _alive: Option<ChildStdin>,
    stdout: Option<Captured>,
    stderr: Option<Captured>,
    reaped: bool,
}

impl Running {
    fn start(mut command: Command) -> io::Result<Self> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        // 管の読み手を起こせなくても `Drop` が子を止めるように、先に組み立てる。
        let mut running = Self {
            _alive: child.stdin.take(),
            child,
            stdout: None,
            stderr: None,
            reaped: false,
        };
        let stdout = running.child.stdout.take();
        running.stdout = stdout.map(Captured::start).transpose()?;
        let stderr = running.child.stderr.take();
        running.stderr = stderr.map(Captured::start).transpose()?;
        Ok(running)
    }

    /// `limit` まで終わりを待つ。過ぎたら `None`。
    fn wait(&mut self, limit: Duration) -> io::Result<Option<Ended>> {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait()? {
                self.reaped = true;
                return Ok(Some(if status.success() {
                    Ended::Succeeded
                } else {
                    Ended::Failed {
                        code: status.code(),
                    }
                }));
            }
            if started.elapsed() >= limit {
                return Ok(None);
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }

    /// 子を止め、回収できたかを返す。待ちには上限がある。
    fn stop(&mut self) -> bool {
        let _ = self.child.kill();
        matches!(self.wait(REAP_LIMIT), Ok(Some(_)))
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.reaped {
            self.stop();
        }
    }
}

/// 子を起こし、終わるか `limit` を過ぎるまで待つ。過ぎた子は止める。
///
/// 標準入力と標準出力はこの関数が管にする。標準エラーは呼び出し側が決め、
/// 管にしたときは取り込んで返す。
pub(super) fn run(command: Command, limit: Duration) -> io::Result<Finished> {
    let mut running = Running::start(command)?;
    let ended = match running.wait(limit)? {
        Some(ended) => ended,
        None if running.stop() => Ended::TimedOut,
        None => Ended::Stuck,
    };
    let text = |captured: &Option<Captured>| captured.as_ref().map(Captured::text);
    Ok(Finished {
        ended,
        stdout: text(&running.stdout).unwrap_or_default(),
        stderr: text(&running.stderr).unwrap_or_default(),
    })
}

/// 子の側の見張りを始める。`run` が起こした子の試験の最初に呼ぶ。
///
/// 標準入力が閉じたか `limit` を過ぎたら、このプロセスを終わらせる。
pub(super) fn watch_parent(limit: Duration) {
    let (sender, closed) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        let mut byte = [0; 1];
        loop {
            match io::stdin().read(&mut byte) {
                Ok(1..) => {}
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Ok(0) | Err(_) => break,
            }
        }
        drop(sender);
    });
    std::thread::spawn(move || {
        let code = match closed.recv_timeout(limit) {
            Err(mpsc::RecvTimeoutError::Timeout) => SELF_EXPIRED,
            _ => PARENT_GONE,
        };
        // 終了の後始末が戻らないときのための控え。
        std::thread::spawn(|| {
            std::thread::sleep(REAP_LIMIT);
            std::process::abort();
        });
        std::process::exit(code);
    });
}

/// 投入の結果にある、検証の報告。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Report {
    Absent,
    /// 検証の失敗だが、件数を読めない。報告が出たとは数えない。
    Unreadable,
    Counted(u64),
}

const REPORT_PREFIX: &str = "shader validation reported ";
const REPORT_MIDDLE: &str = " error(s): ";

/// `compile_reason` の長さの上限（バイト）。
const REASON_LIMIT: usize = 300;

/// `validation_report::report_of_log` の説明から、件数を読む。
pub(super) fn report_of(result: &Result<(), ContractError>) -> Report {
    let Err(ContractError::ValidationFailed(message)) = result else {
        return Report::Absent;
    };
    message
        .strip_prefix(REPORT_PREFIX)
        .and_then(|rest| rest.split_once(REPORT_MIDDLE))
        .and_then(|(count, _)| count.parse().ok())
        .filter(|count| *count > 0)
        .map_or(Report::Unreadable, Report::Counted)
}

/// エラーの種類の名前。中の文は出さない（伏せていない文があるため）。
pub(super) fn error_name(error: &ContractError) -> &'static str {
    match error {
        ContractError::ValidationFailed(_) => "ValidationFailed",
        ContractError::DeviceLost { .. } => "DeviceLost",
        ContractError::Timeout => "Timeout",
        ContractError::BackendFailure { .. } => "BackendFailure",
        ContractError::ArtifactRejected { .. } => "ArtifactRejected",
        ContractError::Unsupported { .. } => "Unsupported",
        ContractError::InvalidArgument(_) => "InvalidArgument",
        _ => "Other",
    }
}

/// コンパイルの失敗の文から、最初の誤りの行だけを、報告の説明と同じ伏せる処理に通して返す。
///
/// ヘッダーのパスで始まる行は、伏せる処理が全部を落とすので、`error:` から後ろだけを通す。
pub(super) fn compile_reason(reason: &str) -> String {
    let line = reason.lines().find_map(|line| {
        let at = line.find("error:")?;
        Some(if line[..at].contains('/') {
            &line[at..]
        } else {
            line
        })
    });
    report_of_log(Some((1, vec![line.map(str::to_owned)])), REASON_LIMIT)
        .and_then(|message| {
            let (_, sentence) = message.split_once(REPORT_MIDDLE)?;
            Some(sentence.to_owned())
        })
        .unwrap_or_else(|| "-".to_owned())
}

/// 子が 1 つの種類について出す結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Observation {
    /// パイプラインを作れず、投入していない。`reason` は伏せる処理を通した文。
    NotCompiled { reason: String },
    /// 正しい形の対照が通らなかったので、不正な形を投入していない。値は対照の結果で、`Ok` は書いた値の違い。
    ControlFailed(Result<(), ContractError>),
    /// 不正な形を投入して返った値。`controlled` は、先に対照が通ったか。対照の無い種類では偽。
    Submitted {
        controlled: bool,
        result: Result<(), ContractError>,
    },
}

impl Observation {
    /// 投入が期限までに終わらなかったか。
    pub(super) fn timed_out(&self) -> bool {
        matches!(
            self,
            Self::ControlFailed(Err(ContractError::Timeout))
                | Self::Submitted {
                    result: Err(ContractError::Timeout),
                    ..
                }
        )
    }
}

const RESULT_MARK: &str = "validation-kind: ";
const DONE_LINE: &str = "validation-child: done";

/// 結果の 1 行。
pub(super) struct ResultLine<'a> {
    pub(super) kind: &'a str,
    /// カーネルが読んだ `__METAL_VERSION__`。
    pub(super) msl: u32,
    pub(super) observation: &'a Observation,
}

impl fmt::Display for ResultLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{RESULT_MARK}kind={} msl={} ", self.kind, self.msl)?;
        let returned = |result: &Result<(), ContractError>, matched| {
            result.as_ref().err().map_or(matched, error_name)
        };
        let message = |result: &Result<(), ContractError>| match (report_of(result), result) {
            (Report::Counted(_), Err(ContractError::ValidationFailed(message))) => message.clone(),
            _ => "-".to_owned(),
        };
        match self.observation {
            Observation::NotCompiled { reason } => write!(
                f,
                "compiled=no control=- returned=- report=- count=- message={reason}"
            ),
            Observation::ControlFailed(result) => write!(
                f,
                "compiled=yes control={} returned=- report=- count=- message={}",
                returned(result, "mismatch"),
                message(result),
            ),
            Observation::Submitted { controlled, result } => {
                let control = if *controlled { "ok" } else { "-" };
                let (report, count) = match report_of(result) {
                    Report::Counted(count) => ("yes", count.to_string()),
                    Report::Absent => ("no", "0".to_owned()),
                    Report::Unreadable => ("unreadable", "-".to_owned()),
                };
                write!(
                    f,
                    "compiled=yes control={control} returned={} report={report} count={count} message={}",
                    returned(result, "Ok"),
                    message(result),
                )
            }
        }
    }
}

/// 守りを全部通ったことを親へ伝える。子の最後に呼ぶ。
pub(super) fn print_done() {
    println!("{DONE_LINE}");
}

/// 子の出力の、枠の印の付いた行。試験の名前の行に続くことがあるので、印の位置から切り出す。
fn marked_lines<'a>(stdout: &'a str, mark: &'a str) -> impl Iterator<Item = &'a str> {
    stdout
        .lines()
        .filter_map(move |line| line.find(mark).map(|at| &line[at..]))
}

/// 子が守りを全部通ったなら、結果の 1 行を返す。種類の結果の中身では決めない。
///
/// 通っていなければ、終わり方・段の行・結果の行だけの説明を返す。
pub(super) fn judge(finished: &Finished) -> Result<&str, String> {
    judge_line(finished, RESULT_MARK)
}

/// `judge` と同じ判定を、印 `mark` の付いた結果の行で行う。
pub(super) fn judge_line<'a>(
    finished: &'a Finished,
    mark: &'static str,
) -> Result<&'a str, String> {
    let results: Vec<&str> = marked_lines(&finished.stdout, mark).collect();
    let done = marked_lines(&finished.stdout, DONE_LINE).count();
    match (finished.ended, results.as_slice(), done) {
        (Ended::Succeeded, [line], 1) => Ok(line),
        _ => Err(format!(
            "the child did not pass its guards: ended={:?} results={results:?} done={done} steps={:?}",
            finished.ended,
            marked_lines(&finished.stdout, STEP_MARK).collect::<Vec<_>>(),
        )),
    }
}

/// 種類 `kind` の報告の文にある、要の語。報告を期待に持つ種類だけが値を返す。
///
/// 書きと常駐していない資源の読みは、バッファの先頭からの位置（書きは 64 バイトの終わりから 16 バイト後ろ）も含む。
pub(super) fn expected_words(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "write-past-end" => &["Invalid store", "address space", "at offset 80"],
        "null-buffer" => &["Invalid load", "address space"],
        "null-texture" => &["Null texture access"],
        "texture-type" => &[
            "Invalid texture type",
            "MTLTextureType3D",
            "MTLTextureType2D",
        ],
        "non-resident" => &["Invalid load", "address space", "at offset 0"],
        _ => return None,
    })
}

/// 結果の行 `line` が、種類の期待（`ValidationFailed`・報告 1 件・要の語）に合うこと。期待の無い種類は通す。
pub(super) fn check_expectation(kind: &str, line: &str) -> Result<(), String> {
    let Some(words) = expected_words(kind) else {
        return Ok(());
    };
    let message = line
        .split_once(" returned=ValidationFailed report=yes count=1 message=")
        .map(|(_, message)| message);
    match message {
        Some(message) if words.iter().all(|word| message.contains(word)) => Ok(()),
        _ => Err(format!(
            "{kind}: expected ValidationFailed with one report containing {words:?}, got: {line}"
        )),
    }
}

const STEP_MARK: &str = "validation-step: ";

/// 子が 1 つの段に入ることを、その段の前に出す。止まった段を親が読めるようにする。
pub(super) fn print_step(step: &str) {
    println!("{STEP_MARK}{step}");
}

#[cfg(test)]
mod tests {
    use super::super::validation_report::tests::REPORTED_SENTENCES;
    use super::*;
    use std::io::{BufRead, BufReader};

    const ROLE: &str = "FS_TEST_VALIDATION_CHILD_FRAME";
    const CHILD: &str = "backend_metal::validation_child::tests::child";

    fn command(role: &str) -> Command {
        let mut command = child_command(CHILD, ROLE, role).expect("current_exe");
        command.stderr(Stdio::null());
        command
    }

    /// 壊れた見張りでも試験の後に残り続けないための、寝る長さの上限。
    const LONG: Duration = Duration::from_secs(90);

    #[test]
    #[ignore = "started by the other tests of this module"]
    fn child() {
        let Some(role) = std::env::var_os(ROLE) else {
            return;
        };
        match role.to_str().expect("role") {
            "finish" => {
                watch_parent(LONG);
                assert!(has_only_the_validation_environment(std::env::vars_os()));
                print_step("one");
                println!("{RESULT_MARK}kind=x");
                print_done();
            }
            "fail" => {
                print_step("before");
                eprintln!("the reason");
                std::process::exit(7);
            }
            "flood" => {
                for _ in 0..(2 * MAX_OUTPUT / 64) {
                    println!("{}", "x".repeat(63));
                    eprintln!("{}", "x".repeat(63));
                }
            }
            "hang" => {
                print_step("hanging");
                std::thread::sleep(LONG);
            }
            "expire" => {
                watch_parent(Duration::from_millis(100));
                std::thread::sleep(LONG);
            }
            // 親の役: 孫を起こして待つ。標準エラーは孫へ引き継ぐ。
            "middle" => {
                let mut command = child_command(CHILD, ROLE, "orphan").expect("current_exe");
                command.stderr(Stdio::inherit());
                let _ = run(command, LONG);
            }
            "orphan" => {
                watch_parent(LONG);
                eprintln!("orphan: watching");
                std::thread::sleep(LONG);
            }
            other => panic!("unknown role {other}"),
        }
    }

    #[test]
    fn a_finished_child_returns_its_result_line() {
        let finished = run(command("finish"), LONG).expect("run");
        assert_eq!(finished.ended, Ended::Succeeded, "{finished:?}");
        assert_eq!(judge(&finished), Ok("validation-kind: kind=x"));
    }

    #[test]
    fn a_failed_child_keeps_its_code_and_output() {
        let finished = run(command("fail"), LONG).expect("run");
        assert_eq!(finished.ended, Ended::Failed { code: Some(7) });
        let reason = judge(&finished).expect_err("failed child");
        assert!(reason.contains("validation-step: before"), "{reason}");
        assert_eq!(finished.stderr, "", "stderr is not a pipe");
    }

    #[test]
    fn a_piped_stderr_is_returned_and_stays_out_of_the_judgement() {
        let mut command = command("fail");
        command.stderr(Stdio::piped());
        let finished = run(command, LONG).expect("run");
        assert!(finished.stderr.contains("the reason"), "{finished:?}");
        assert!(!finished.stdout.contains("the reason"), "{finished:?}");
        let reason = judge(&finished).expect_err("failed child");
        assert!(!reason.contains("the reason"), "{reason}");
    }

    #[test]
    fn a_child_that_writes_more_than_the_kept_output_still_finishes() {
        let mut command = command("flood");
        command.stderr(Stdio::piped());
        let finished = run(command, LONG).expect("run");
        assert_eq!(finished.ended, Ended::Succeeded);
        assert_eq!(finished.stdout.len(), MAX_OUTPUT);
        assert_eq!(finished.stderr.len(), MAX_OUTPUT);
    }

    #[test]
    fn a_child_over_its_limit_is_stopped_and_keeps_its_output() {
        // 遅い計算機では起動だけで短い期限を過ぎるので、出力が読めるまで期限を延ばす。
        for seconds in [1, 5, 25] {
            let limit = Duration::from_secs(seconds);
            let started = Instant::now();
            let finished = run(command("hang"), limit).expect("run");
            let elapsed = started.elapsed();
            assert_eq!(finished.ended, Ended::TimedOut);
            let slack = Duration::from_secs(30);
            assert!(elapsed >= limit && elapsed < limit + slack, "{elapsed:?}");
            let reason = judge(&finished).expect_err("timed out child");
            assert!(reason.contains("TimedOut"), "{reason}");
            if reason.contains("validation-step: hanging") {
                return;
            }
        }
        panic!("the child wrote nothing before any limit");
    }

    #[test]
    fn dropping_a_running_child_stops_it() {
        let mut running = Running::start(command("hang")).expect("start");
        assert_eq!(
            running.wait(Duration::ZERO).expect("wait"),
            None,
            "still running"
        );
        let ended = running.stdout.take().expect("stdout is a pipe").ended;
        drop(running);
        // 子が終わると標準出力が閉じる。
        assert_eq!(ended.recv_timeout(Duration::from_secs(30)), Ok(()));
    }

    #[test]
    fn a_child_ends_at_its_own_limit() {
        let finished = run(command("expire"), LONG).expect("run");
        assert_eq!(
            finished.ended,
            Ended::Failed {
                code: Some(SELF_EXPIRED)
            }
        );
    }

    /// 親が片付けの機会なしに止められても、その子は残らない。
    #[test]
    fn a_child_leaves_when_its_parent_is_killed() {
        let mut middle = command("middle")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn");
        let mut lines = BufReader::new(middle.stderr.take().expect("stderr"));
        let mut line = String::new();
        while !line.contains("orphan: watching") {
            line.clear();
            assert_ne!(
                lines.read_line(&mut line).expect("read"),
                0,
                "no grandchild"
            );
        }
        middle.kill().expect("kill");
        middle.wait().expect("wait");
        // 標準エラーを握るのは孫だけなので、閉じれば孫は終わっている。
        let (sender, closed) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = io::copy(&mut lines, &mut io::sink());
            let _ = sender.send(());
        });
        assert_eq!(closed.recv_timeout(Duration::from_secs(30)), Ok(()));
    }

    #[test]
    fn the_kinds_run_only_on_request() {
        let check = |value: Option<&str>| check_kinds_request(value.map(OsStr::new));
        assert_eq!(check(Some("1")), Ok(()));
        for value in [None, Some(""), Some("0"), Some("true"), Some("1 ")] {
            let reason = check(value).expect_err("not requested");
            for part in ["FS_TEST_VALIDATION_KINDS=1 cargo test", "--test-threads=1"] {
                assert!(reason.contains(part), "{value:?}: {reason}");
            }
        }
    }

    #[test]
    fn only_the_two_validation_variables_reach_the_child() {
        let inherited = [
            "MTL_SHADER_VALIDATION",
            "MTL_SHADER_VALIDATION_ABORT_ON_FAULT",
            "MTL_SHADER_VALIDATION_FAIL_MODE",
            "MTL_DEBUG_LAYER",
            "METAL_DEVICE_WRAPPER_TYPE",
            KINDS_REQUEST,
            "PATH",
        ];
        let environment = |variables| {
            let mut command = Command::new("unused");
            set_environment(
                &mut command,
                variables,
                inherited.into_iter().map(OsString::from),
            );
            let mut envs: Vec<_> = command
                .get_envs()
                .map(|(name, value)| {
                    let text = |s: &OsStr| s.to_str().expect("UTF-8").to_owned();
                    (text(name), value.map(text))
                })
                .collect();
            envs.sort();
            envs
        };
        let removed = |name: &str| (name.to_owned(), None);
        let set = |name: &str, value: &str| (name.to_owned(), Some(value.to_owned()));
        assert_eq!(
            environment(ChildVariables::Validation),
            [
                removed("METAL_DEVICE_WRAPPER_TYPE"),
                removed("MTL_DEBUG_LAYER"),
                set("MTL_SHADER_VALIDATION", "1"),
                removed("MTL_SHADER_VALIDATION_ABORT_ON_FAULT"),
                set("MTL_SHADER_VALIDATION_DEFAULT_STATE", "none"),
                removed("MTL_SHADER_VALIDATION_FAIL_MODE"),
            ]
        );
        assert_eq!(
            environment(ChildVariables::Empty),
            [
                removed("METAL_DEVICE_WRAPPER_TYPE"),
                removed("MTL_DEBUG_LAYER"),
                removed("MTL_SHADER_VALIDATION"),
                removed("MTL_SHADER_VALIDATION_ABORT_ON_FAULT"),
                removed("MTL_SHADER_VALIDATION_FAIL_MODE"),
            ]
        );
    }

    #[test]
    fn the_child_refuses_any_other_metal_variable() {
        let check = |variables: &[(&str, &str)]| {
            has_only_the_validation_environment(
                variables
                    .iter()
                    .map(|(n, v)| (OsString::from(n), OsString::from(v))),
            )
        };
        let on = ("MTL_SHADER_VALIDATION", "1");
        let none = ("MTL_SHADER_VALIDATION_DEFAULT_STATE", "none");
        assert!(check(&[none, ("PATH", "x"), on, (KINDS_REQUEST, "1")]));
        assert!(!check(&[]));
        assert!(!check(&[on]));
        assert!(!check(&[("MTL_SHADER_VALIDATION", "0"), none]));
        for extra in [
            "MTL_SHADER_VALIDATION_ABORT_ON_FAULT",
            "MTL_SHADER_VALIDATION_FAIL_MODE",
            "METAL_DEVICE_WRAPPER_TYPE",
        ] {
            assert!(!check(&[on, none, (extra, "allow")]), "{extra}");
        }
        let empty = |variables: &[(&str, &str)]| {
            has_only_the_variables(
                ChildVariables::Empty,
                variables
                    .iter()
                    .map(|(n, v)| (OsString::from(n), OsString::from(v))),
            )
        };
        assert!(empty(&[("PATH", "x")]));
        assert!(!empty(&[none]));
        assert!(!empty(&[("MTL_DEBUG_LAYER", "0")]));
    }

    fn failed(message: &str) -> Result<(), ContractError> {
        Err(ContractError::ValidationFailed(message.to_owned()))
    }

    #[test]
    fn only_a_counted_message_is_a_report() {
        use super::super::validation_report::UNREADABLE_REPORT;

        let message = report_of_log(Some((3, vec![Some("a kind".into())])), 1000).expect("report");
        assert_eq!(report_of(&failed(&message)), Report::Counted(3));
        for text in [
            UNREADABLE_REPORT,
            "",
            "shader validation reported x error(s): a",
            "shader validation reported 0 error(s): a",
        ] {
            assert_eq!(report_of(&failed(text)), Report::Unreadable, "{text}");
        }
        assert_eq!(report_of(&Ok(())), Report::Absent);
        assert_eq!(report_of(&Err(ContractError::Timeout)), Report::Absent);
    }

    #[test]
    fn the_result_line_has_one_form_and_hides_unprocessed_texts() {
        let line = |observation: Observation| {
            let line = ResultLine {
                kind: "k",
                msl: 400,
                observation: &observation,
            };
            let line = line.to_string();
            let rest = line.strip_prefix("validation-kind: kind=k msl=400 ");
            rest.expect("prefix").to_owned()
        };
        let submitted = |controlled, result| line(Observation::Submitted { controlled, result });
        let message = "shader validation reported 2 error(s): a; b";
        assert_eq!(
            submitted(true, failed(message)),
            format!(
                "compiled=yes control=ok returned=ValidationFailed report=yes count=2 message={message}"
            )
        );
        assert_eq!(
            submitted(false, Ok(())),
            "compiled=yes control=- returned=Ok report=no count=0 message=-"
        );
        assert_eq!(
            submitted(false, failed("secret")),
            "compiled=yes control=- returned=ValidationFailed report=unreadable count=- message=-"
        );
        let refused = || Err(ContractError::InvalidArgument("secret".into()));
        assert_eq!(
            submitted(true, refused()),
            "compiled=yes control=ok returned=InvalidArgument report=no count=0 message=-"
        );
        for (control, name, shown) in [
            (Ok(()), "mismatch", "-"),
            (failed(message), "ValidationFailed", message),
            (failed("secret"), "ValidationFailed", "-"),
            (refused(), "InvalidArgument", "-"),
        ] {
            assert_eq!(
                line(Observation::ControlFailed(control)),
                format!("compiled=yes control={name} returned=- report=- count=- message={shown}")
            );
        }
        assert_eq!(
            line(Observation::NotCompiled { reason: "r".into() }),
            "compiled=no control=- returned=- report=- count=- message=r"
        );
    }

    /// 種類 `kind` の投入の結果 `result` の行。
    fn submitted_line(kind: &str, result: Result<(), ContractError>) -> String {
        let observation = Observation::Submitted {
            controlled: true,
            result,
        };
        ResultLine {
            kind,
            msl: 400,
            observation: &observation,
        }
        .to_string()
    }

    #[test]
    fn a_reported_kind_needs_one_report_with_its_words() {
        for (kind, given, kept) in REPORTED_SENTENCES {
            let report = |sentences: &[&str]| {
                let entries = sentences.iter().map(|s| Some((*s).to_owned())).collect();
                let message = report_of_log(Some((sentences.len(), entries)), 1000);
                submitted_line(kind, failed(&message.expect("report")))
            };
            let line = report(&[given]);
            assert_eq!(check_expectation(kind, &line), Ok(()));
            assert!(line.ends_with(&format!(
                " count=1 message=shader validation reported 1 error(s): {kept}"
            )));
            for word in expected_words(kind).expect("words") {
                let line = report(&[&given.replace(word, "other")]);
                assert!(check_expectation(kind, &line).is_err(), "{kind}: {word}");
            }
            for line in [
                report(&[given, given]),
                submitted_line(kind, Ok(())),
                submitted_line(kind, failed("secret")),
                submitted_line(kind, Err(ContractError::Timeout)),
            ] {
                let reason = check_expectation(kind, &line).expect_err(kind);
                assert!(!reason.contains("secret"), "{reason}");
            }
            for observation in [
                Observation::NotCompiled {
                    reason: given.into(),
                },
                Observation::ControlFailed(failed(&format!(
                    "shader validation reported 1 error(s): {given}"
                ))),
            ] {
                let line = ResultLine {
                    kind,
                    msl: 400,
                    observation: &observation,
                };
                assert!(check_expectation(kind, &line.to_string()).is_err());
            }
        }
    }

    #[test]
    fn a_kind_without_an_expectation_passes_with_any_result() {
        for kind in ["mpp/row-stride", "cast/this", "other"] {
            assert_eq!(expected_words(kind), None);
            for result in [Ok(()), failed("a"), Err(ContractError::Timeout)] {
                let line = submitted_line(kind, result);
                assert_eq!(check_expectation(kind, &line), Ok(()));
            }
        }
    }

    #[test]
    fn only_an_expired_submission_is_a_timeout() {
        let timeout = || Err(ContractError::Timeout);
        let submitted = |result| Observation::Submitted {
            controlled: false,
            result,
        };
        assert!(submitted(timeout()).timed_out());
        assert!(Observation::ControlFailed(timeout()).timed_out());
        assert!(!submitted(Ok(())).timed_out());
        assert!(!submitted(failed("x")).timed_out());
        assert!(!Observation::ControlFailed(Ok(())).timed_out());
        assert!(!Observation::NotCompiled { reason: "x".into() }.timed_out());
    }

    #[test]
    fn a_compile_reason_is_one_line_without_names_and_paths() {
        let text = "MSL compilation failed: Compilation failed: \n\n\
            program_source:3:5: warning: unused variable 'secret'\n\
            program_source:4:9: error: unknown type name 'secret'\nsecret line\n";
        assert_eq!(
            compile_reason(text),
            "program_source:4:9: error: unknown type name"
        );
        assert_eq!(
            compile_reason("/secret/a.h:1:2: error: no member named 'secret'"),
            "error: no member named"
        );
        assert_eq!(compile_reason("secret/a.h: error: /secret/b.h"), "error");
        for text in ["", "no such entry `secret`"] {
            assert_eq!(compile_reason(text), "unreadable entry", "{text}");
        }
    }

    #[test]
    fn the_guards_need_one_result_and_the_done_line() {
        let judged = |ended, stdout: &str| {
            judge(&Finished {
                ended,
                stdout: stdout.to_owned(),
                stderr: String::new(),
            })
            .map(str::to_owned)
        };
        let passed = "test a ... validation-kind: kind=k returned=Ok\nvalidation-child: done\nok\n";
        assert_eq!(
            judged(Ended::Succeeded, passed).as_deref(),
            Ok("validation-kind: kind=k returned=Ok")
        );
        for ended in [Ended::Failed { code: None }, Ended::TimedOut, Ended::Stuck] {
            assert!(judged(ended, passed).is_err(), "{ended:?}");
        }
        // 名前の違いで試験が 1 つも流れなかった子は、成功で終わるが出力が無い。
        assert!(judged(Ended::Succeeded, "running 0 tests\n").is_err());
        assert!(judged(Ended::Succeeded, "validation-kind: kind=k\n").is_err());
        assert!(judged(Ended::Succeeded, "validation-child: done\n").is_err());
        assert!(judged(Ended::Succeeded, &passed.repeat(2)).is_err());
    }
}
