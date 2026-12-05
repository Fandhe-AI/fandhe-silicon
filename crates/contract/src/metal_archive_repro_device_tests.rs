//! Metal の binary archive の書き出しが別プロセスで直列に 2 回書いても同じバイト列になるかを確かめる
//! device の要る試験と、その純粋な部品（TASK-497 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。3 つのカーネルは `metal_options_parity_device_tests` のものを使う。
//! 子は試験のバイナリ自身で、専用の試験が環境変数の役に従って archive を 1 つ書き、1 行を出す。
//! 親は行とファイルのバイト列の両方を照らす。
//! 子の起こし方・待ち・打ち切り・行の読み取り・バイトの差などの部品はどこでも流れ、device に触る部分は
//! macOS の `device` module にあり `#[ignore]` 付き。
//! エラーは固定の英語で、パス・PID・環境変数の中身を含めない。

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use fandhe_silicon_core::execution::MslMathMode;
use fandhe_silicon_core::hash::sha256_bytes;

use crate::metal_options_parity_device_tests::{Kernel, hex};

/// 子の役を渡す環境変数。値は `role_value` の形だけを受け付ける。
const ROLE_ENV: &str = "FANDHE_ARCHIVE_REPRO_ROLE";
/// 子の書き出し先（絶対パス）を渡す環境変数。
const OUT_ENV: &str = "FANDHE_ARCHIVE_REPRO_OUT";
/// 通常の設定で動かすために、親で検査し子から外す環境変数。
const SHADER_VALIDATION_ENV: &str = "MTL_SHADER_VALIDATION";
/// 子として起こす試験の名前（`--list` の表記）。
const CHILD_TEST_NAME: &str =
    "metal_archive_repro_device_tests::device::archive_child_writes_one_archive_for_its_role";

/// 同時に生きる子の数の上限。
const WIDTH: usize = 4;
/// 直列に書き出す回数。
const SERIAL_RUNS: usize = 2;
/// 子 1 つの打ち切り。
const CHILD_LIMIT: Duration = Duration::from_secs(120);
/// 子の待ちの確認の間隔。
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// 開始の合図を待つ上限。
const GATE_LIMIT: Duration = Duration::from_secs(30);
/// 開始の合図の確認の間隔。
const GATE_INTERVAL: Duration = Duration::from_millis(10);
/// 子の標準出力を取り込む上限（超えた分は読み捨てる）。
const MAX_CHILD_OUTPUT: u64 = 1 << 20;

/// 演算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Gemm,
    Relu,
    Topk,
}

/// 3 演算（この順に流す）。
const OPS: [Op; 3] = [Op::Gemm, Op::Relu, Op::Topk];

impl Op {
    fn name(self) -> &'static str {
        match self {
            Self::Gemm => "gemm",
            Self::Relu => "relu",
            Self::Topk => "topk",
        }
    }

    fn from_name(s: &str) -> Option<Self> {
        OPS.into_iter().find(|op| op.name() == s)
    }

    fn kernel(self) -> Kernel {
        match self {
            Self::Gemm => Kernel::Gemm,
            Self::Relu => Kernel::Relu,
            Self::Topk => Kernel::Topk,
        }
    }
}

/// 数学モード。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Safe,
    Fast,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Fast => "fast",
        }
    }

    fn from_name(s: &str) -> Option<Self> {
        [Self::Safe, Self::Fast].into_iter().find(|m| m.name() == s)
    }

    fn math(self) -> MslMathMode {
        match self {
            Self::Safe => MslMathMode::Safe,
            Self::Fast => MslMathMode::Fast,
        }
    }
}

/// 子へ渡す役の値。`<演算>-<数学モード>`。
fn role_value(op: Op, mode: Mode) -> String {
    format!("{}-{}", op.name(), mode.name())
}

/// 役の環境変数の値の照合の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RoleError;

/// 環境変数の値（無ければ `None`）を子の役に照合する。無ければ親（`Ok(None)`）。
/// 値があって 6 通りのどれでもなければ失敗にし、親として動き直して子をさらに起こす連鎖を作らない。
fn parse_role(value: Option<&str>) -> Result<Option<(Op, Mode)>, RoleError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let (op, mode) = value.split_once('-').ok_or(RoleError)?;
    match (Op::from_name(op), Mode::from_name(mode)) {
        (Some(op), Some(mode)) => Ok(Some((op, mode))),
        _ => Err(RoleError),
    }
}

fn is_sha256_text(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 子が出す 1 行の内容。
#[derive(Debug, Clone, PartialEq, Eq)]
struct ChildLine {
    op: Op,
    mode: Mode,
    len: usize,
    sha256: String,
}

fn child_line(op: Op, mode: Mode, len: usize, sha256: &str) -> String {
    format!(
        "repro child op={} mode={} len={len} sha256={sha256}",
        op.name(),
        mode.name()
    )
}

fn serial_line(op: Op, sha256: &str, same: bool) -> String {
    format!("repro serial op={} sha256={sha256} same={same}", op.name())
}

/// `text` の 1 行から `child_line` の書式の内容を読む。行の途中に `repro child ` があればそこから読む
/// （単独で流した試験の枠は行頭に試験の名前を出すため）。形が違えば `None`。
fn parse_child_line(text: &str) -> Option<ChildLine> {
    let rest = &text[text.find("repro child ")?..];
    let mut tokens = rest.split_whitespace();
    if tokens.next()? != "repro" || tokens.next()? != "child" {
        return None;
    }
    let mut value =
        |key: &str| -> Option<&str> { tokens.next()?.strip_prefix(key)?.strip_prefix('=') };
    let op = Op::from_name(value("op")?)?;
    let mode = Mode::from_name(value("mode")?)?;
    let len_text = value("len")?;
    if len_text.is_empty() || !len_text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let len = len_text.parse::<usize>().ok()?;
    let sha256 = value("sha256")?;
    if tokens.next().is_some() || !is_sha256_text(sha256) {
        return None;
    }
    Some(ChildLine {
        op,
        mode,
        len,
        sha256: sha256.to_string(),
    })
}

/// 照らしの失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckError {
    /// 子の出力に頼んだ役の行がちょうど 1 行ない。
    ChildLines,
    /// 行の値と書き出したファイルが合わない。
    Written(&'static str),
    /// archive のファイルを読めない。
    Archive(&'static str),
}

/// 子の出力から、頼んだ役の行をちょうど 1 行読む。`--exact` が何にも当たらないと試験の枠は 0 件で
/// 正常に終わるので、行が無いことで気づく。
fn child_line_from(text: &str, op: Op, mode: Mode) -> Result<ChildLine, CheckError> {
    let mut lines = text.lines().filter_map(parse_child_line);
    let line = lines.next().ok_or(CheckError::ChildLines)?;
    if lines.next().is_some() || line.op != op || line.mode != mode {
        return Err(CheckError::ChildLines);
    }
    Ok(line)
}

/// 行の長さと SHA-256 が、書き出したバイト列と一致するか。空の archive は失敗。
fn check_written(line: &ChildLine, bytes: &[u8]) -> Result<(), CheckError> {
    if bytes.is_empty() {
        return Err(CheckError::Written("empty"));
    }
    if line.len != bytes.len() {
        return Err(CheckError::Written("length"));
    }
    if line.sha256 != hex(&sha256_bytes(bytes)) {
        return Err(CheckError::Written("sha256"));
    }
    Ok(())
}

/// 親の環境の `MTL_SHADER_VALIDATION`（無ければ `None`）を検査する。あれば固定の文言で失敗（値は含めない）。
fn require_no_shader_validation(value: Option<&OsStr>) -> Result<(), &'static str> {
    match value {
        None => Ok(()),
        Some(_) => Err("MTL_SHADER_VALIDATION must not be set for this test"),
    }
}

/// 2 つのバイト列の差。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ByteDiff {
    /// 最初に違う位置。同じなら `None`。共通の範囲が同じで長さだけ違えば短い方の長さ。
    first_diff_at: Option<usize>,
    /// 違うバイトの数。長さの差の分も数える。
    diff_bytes: usize,
    len: usize,
    base_len: usize,
}

fn byte_diff(base: &[u8], other: &[u8]) -> ByteDiff {
    let common = base.len().min(other.len());
    let mut first = base[..common]
        .iter()
        .zip(&other[..common])
        .position(|(a, b)| a != b);
    let mut diff_bytes = base[..common]
        .iter()
        .zip(&other[..common])
        .filter(|(a, b)| a != b)
        .count();
    let tail = base.len().abs_diff(other.len());
    if tail > 0 {
        diff_bytes += tail;
        first.get_or_insert(common);
    }
    ByteDiff {
        first_diff_at: first,
        diff_bytes,
        len: other.len(),
        base_len: base.len(),
    }
}

/// 一時ディレクトリ。作ったものだけを `Drop` で消す。
struct ScratchDir {
    path: PathBuf,
}

static SCRATCH_SEQ: AtomicUsize = AtomicUsize::new(0);

impl ScratchDir {
    /// `temp_dir()` の下に PID と連番を含む名前で作る。既にあれば失敗。
    fn new(tag: &str) -> io::Result<Self> {
        let seq = SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed);
        let name = format!(
            "fandhe-silicon-archive-repro-{}-{seq}-{tag}",
            std::process::id()
        );
        let path = std::env::temp_dir().join(name);
        Self::create(&path)?;
        Ok(Self { path })
    }

    fn create(path: &Path) -> io::Result<()> {
        fs::create_dir(path)
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// 通常のファイルだけを上限つきで読む。
fn read_archive(path: &Path, limit: u64) -> Result<Vec<u8>, CheckError> {
    let meta = fs::symlink_metadata(path).map_err(|_| CheckError::Archive("metadata"))?;
    if !meta.is_file() {
        return Err(CheckError::Archive("not a regular file"));
    }
    let file = fs::File::open(path).map_err(|_| CheckError::Archive("open"))?;
    let mut buf = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|_| CheckError::Archive("read"))?;
    if buf.len() as u64 > limit {
        return Err(CheckError::Archive("too large"));
    }
    Ok(buf)
}

/// 合図の待ちの失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GateError;

/// `path` のファイルが現れるまで `interval` ごとに見て、`limit` を過ぎたら失敗する。
fn wait_for_gate(path: &Path, interval: Duration, limit: Duration) -> Result<(), GateError> {
    let start = Instant::now();
    loop {
        if fs::symlink_metadata(path).is_ok() {
            return Ok(());
        }
        if start.elapsed() >= limit {
            return Err(GateError);
        }
        std::thread::sleep(interval);
    }
}

/// 子のプロセスの入れ物。落とすと、終わっていなければ kill して wait し、読み取りを閉じる。
struct ChildGuard {
    child: Child,
    reader: Option<JoinHandle<String>>,
    deadline: Instant,
    status: Option<ExitStatus>,
}

impl ChildGuard {
    /// 標準入力なし・標準出力は読み取り・標準エラーは親のものを引き継いで起こす。
    fn spawn(mut command: Command, limit: Duration) -> io::Result<Self> {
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
            deadline: Instant::now() + limit,
            status: None,
        })
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.status.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// 1 ラウンドの失敗。数字は子の番号。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RoundError {
    /// 同時に生きる子の上限を超える数を頼まれた（何も起こさない）。
    TooWide,
    Spawn(usize),
    Wait(usize),
    /// 打ち切りを過ぎた。起こした子はすべて止めて wait してある。
    TimedOut(usize),
    /// 終了コードが成功でない。
    Failed(usize),
}

/// `commands` の子をすべて起こし、すべてが終わるまで待って、子ごとの標準出力を返す。起こす数は `WIDTH` まで。
/// 子ごとに起こした時点から `limit` を上限とし、過ぎたら全員を kill して wait してから失敗を返す。
fn run_round(commands: Vec<Command>, limit: Duration) -> Result<Vec<String>, RoundError> {
    if commands.len() > WIDTH {
        return Err(RoundError::TooWide);
    }
    let mut guards: Vec<ChildGuard> = Vec::with_capacity(commands.len());
    for (i, command) in commands.into_iter().enumerate() {
        guards.push(ChildGuard::spawn(command, limit).map_err(|_| RoundError::Spawn(i))?);
    }
    loop {
        let mut pending = false;
        for (i, g) in guards.iter_mut().enumerate() {
            if g.status.is_some() {
                continue;
            }
            match g.child.try_wait() {
                Ok(Some(status)) => g.status = Some(status),
                Ok(None) if Instant::now() >= g.deadline => return Err(RoundError::TimedOut(i)),
                Ok(None) => pending = true,
                Err(_) => return Err(RoundError::Wait(i)),
            }
        }
        if !pending {
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
    let mut outputs = Vec::with_capacity(guards.len());
    for (i, g) in guards.iter_mut().enumerate() {
        if !g.status.is_some_and(|s| s.success()) {
            return Err(RoundError::Failed(i));
        }
        let text = g
            .reader
            .take()
            .and_then(|r| r.join().ok())
            .ok_or(RoundError::Wait(i))?;
        outputs.push(text);
    }
    Ok(outputs)
}

/// 試験のバイナリ自身を、名前が `test_name` の試験だけを流す子として組み立てる。環境は引き継ぎ、
/// `envs` を足し、`MTL_SHADER_VALIDATION` は常に外す。
fn child_command(exe: &Path, test_name: &str, ignored: bool, envs: &[(&str, &OsStr)]) -> Command {
    let mut command = Command::new(exe);
    command.args(["--exact", test_name]);
    if ignored {
        command.arg("--ignored");
    }
    command.args(["--nocapture", "--test-threads=1"]);
    for (name, value) in envs {
        command.env(name, value);
    }
    command.env_remove(SHADER_VALIDATION_ENV);
    command
}

#[cfg(test)]
mod pure_tests {
    use std::ffi::OsStr;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::time::{Duration, Instant};

    use super::{
        CHILD_LIMIT, CHILD_TEST_NAME, CheckError, ChildGuard, ChildLine, GATE_INTERVAL, GATE_LIMIT,
        GateError, Mode, OPS, OUT_ENV, Op, ROLE_ENV, RoleError, RoundError, SERIAL_RUNS,
        SHADER_VALIDATION_ENV, ScratchDir, WIDTH, byte_diff, check_written, child_command,
        child_line, child_line_from, parse_child_line, parse_role, read_archive,
        require_no_shader_validation, role_value, run_round, serial_line, wait_for_gate,
    };
    use crate::metal_options_parity_device_tests::hex;
    use fandhe_silicon_core::hash::sha256_bytes;

    /// 単独で流すと何もしない、子の役を演じる試験の名前。
    const DUMMY_TEST_NAME: &str = "metal_archive_repro_device_tests::pure_tests::dummy_child";
    /// ダミーの子の役を渡す環境変数。
    const DUMMY_ENV: &str = "FANDHE_ARCHIVE_REPRO_DUMMY";
    /// ダミーの子が寝る長さ。
    const DUMMY_SLEEP: Duration = Duration::from_secs(120);

    fn sha(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn current_exe() -> std::path::PathBuf {
        std::env::current_exe().expect("current exe")
    }

    /// ダミーの子の役を演じる。環境変数が無ければ何もしない。
    #[test]
    fn dummy_child() {
        match std::env::var(DUMMY_ENV).as_deref() {
            Ok("print") => println!("dummy-line"),
            Ok("sleep") => std::thread::sleep(DUMMY_SLEEP),
            Ok("fail") => std::process::exit(3),
            _ => {}
        }
    }

    fn dummy(role: &str) -> std::process::Command {
        child_command(
            &current_exe(),
            DUMMY_TEST_NAME,
            false,
            &[(DUMMY_ENV, OsStr::new(role))],
        )
    }

    /// `--list` の出力で `name: test` の行の数。
    fn listed_count(name: &str) -> usize {
        let out = std::process::Command::new(current_exe())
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
    fn the_constants_and_operation_order_are_fixed() {
        assert_eq!((WIDTH, SERIAL_RUNS), (4, 2));
        assert_eq!(CHILD_LIMIT, Duration::from_secs(120));
        assert_eq!(GATE_LIMIT, Duration::from_secs(30));
        assert_eq!(GATE_INTERVAL, Duration::from_millis(10));
        assert_eq!(OPS, [Op::Gemm, Op::Relu, Op::Topk]);
        let entries: Vec<&str> = OPS.iter().map(|op| op.kernel().entry()).collect();
        assert_eq!(entries, ["gemm_f32", "relu_f32", "topk_f32"]);
        assert_eq!(Mode::Safe.math(), super::MslMathMode::Safe);
        assert_eq!(Mode::Fast.math(), super::MslMathMode::Fast);
    }

    #[test]
    fn the_test_names_used_to_start_children_are_listed_as_expected() {
        let child = if cfg!(target_os = "macos") { 1 } else { 0 };
        assert_eq!(listed_count(CHILD_TEST_NAME), child);
        assert_eq!(listed_count(DUMMY_TEST_NAME), 1);
    }

    #[test]
    fn the_role_accepts_only_the_six_operation_and_mode_pairs() {
        assert_eq!(parse_role(None), Ok(None));
        for op in OPS {
            for mode in [Mode::Safe, Mode::Fast] {
                let value = role_value(op, mode);
                assert_eq!(parse_role(Some(&value)), Ok(Some((op, mode))));
            }
        }
        for bad in [
            "",
            "gemm",
            "gemm-",
            "-safe",
            "GEMM-safe",
            "gemm-safe-x",
            " gemm-safe",
            "gemm -safe",
            "../x",
            "gemm-safe;ls",
            "gemm-Safe",
        ] {
            assert_eq!(parse_role(Some(bad)), Err(RoleError), "{bad}");
        }
    }

    #[test]
    fn child_and_serial_lines_have_fixed_shapes() {
        let text = child_line(Op::Relu, Mode::Safe, 12, &sha('a'));
        assert_eq!(
            text,
            format!("repro child op=relu mode=safe len=12 sha256={}", sha('a'))
        );
        let expected = ChildLine {
            op: Op::Relu,
            mode: Mode::Safe,
            len: 12,
            sha256: sha('a'),
        };
        assert_eq!(parse_child_line(&text), Some(expected.clone()));
        let glued = format!("test metal_archive_repro_device_tests::device::x ... {text}");
        assert_eq!(parse_child_line(&glued), Some(expected));
        assert_eq!(
            serial_line(Op::Topk, &sha('b'), true),
            format!("repro serial op=topk sha256={} same=true", sha('b'))
        );
        assert_eq!(
            serial_line(Op::Gemm, &sha('b'), false),
            format!("repro serial op=gemm sha256={} same=false", sha('b'))
        );
    }

    #[test]
    fn malformed_child_lines_are_not_read() {
        let good = child_line(Op::Gemm, Mode::Fast, 3, &sha('1'));
        assert!(parse_child_line(&good).is_some());
        for bad in [
            "",
            "running 1 test",
            "test result: ok. 1 passed",
            &good.replace("op=gemm", "op=other"),
            &good.replace("mode=fast", "mode=slow"),
            &good.replace("len=3", "len=x"),
            &good.replace("len=3", "len="),
            &good.replace(&sha('1'), &sha('A')),
            &good.replace(&sha('1'), &sha('1')[..63]),
            &format!("{good} extra=1"),
            "repro child op=gemm mode=safe",
        ] {
            assert_eq!(parse_child_line(bad), None, "{bad}");
        }
    }

    #[test]
    fn child_output_must_hold_exactly_one_line_of_the_requested_role() {
        let line = child_line(Op::Gemm, Mode::Safe, 5, &sha('2'));
        let text = format!("running 1 test\ntest x ... {line}\nok\n");
        let got = child_line_from(&text, Op::Gemm, Mode::Safe).expect("line");
        assert_eq!(got.len, 5);
        assert_eq!(
            child_line_from(&text, Op::Relu, Mode::Safe),
            Err(CheckError::ChildLines)
        );
        assert_eq!(
            child_line_from(&text, Op::Gemm, Mode::Fast),
            Err(CheckError::ChildLines)
        );
        assert_eq!(
            child_line_from(
                "running 0 tests\n\ntest result: ok. 0 passed\n",
                Op::Gemm,
                Mode::Safe
            ),
            Err(CheckError::ChildLines)
        );
        let twice = format!("{line}\n{line}\n");
        assert_eq!(
            child_line_from(&twice, Op::Gemm, Mode::Safe),
            Err(CheckError::ChildLines)
        );
    }

    #[test]
    fn the_written_bytes_must_match_the_line() {
        let bytes = b"archive bytes".to_vec();
        let line = ChildLine {
            op: Op::Gemm,
            mode: Mode::Safe,
            len: bytes.len(),
            sha256: hex(&sha256_bytes(&bytes)),
        };
        assert_eq!(check_written(&line, &bytes), Ok(()));
        let longer = ChildLine {
            len: bytes.len() + 1,
            ..line.clone()
        };
        assert_eq!(
            check_written(&longer, &bytes),
            Err(CheckError::Written("length"))
        );
        let other = ChildLine {
            sha256: sha('0'),
            ..line.clone()
        };
        assert_eq!(
            check_written(&other, &bytes),
            Err(CheckError::Written("sha256"))
        );
        let empty = ChildLine {
            len: 0,
            sha256: hex(&sha256_bytes(&[])),
            ..line
        };
        assert_eq!(
            check_written(&empty, &[]),
            Err(CheckError::Written("empty"))
        );
    }

    #[test]
    fn a_parent_with_shader_validation_set_fails_with_a_fixed_message() {
        assert_eq!(require_no_shader_validation(None), Ok(()));
        let err = require_no_shader_validation(Some(OsStr::new("secret-value"))).unwrap_err();
        assert!(!err.contains("secret-value"));
        assert!(err.contains(SHADER_VALIDATION_ENV));
    }

    #[test]
    fn byte_diff_reports_the_first_position_and_the_count() {
        let same = byte_diff(b"abcd", b"abcd");
        assert_eq!(
            (same.first_diff_at, same.diff_bytes, same.len, same.base_len),
            (None, 0, 4, 4)
        );
        let one = byte_diff(b"abcd", b"abXd");
        assert_eq!((one.first_diff_at, one.diff_bytes), (Some(2), 1));
        let many = byte_diff(b"abcd", b"Xbcy");
        assert_eq!((many.first_diff_at, many.diff_bytes), (Some(0), 2));
        let prefix = byte_diff(b"abcd", b"ab");
        assert_eq!(
            (
                prefix.first_diff_at,
                prefix.diff_bytes,
                prefix.len,
                prefix.base_len
            ),
            (Some(2), 2, 2, 4)
        );
        let mixed = byte_diff(b"abcd", b"aXcdef");
        assert_eq!((mixed.first_diff_at, mixed.diff_bytes), (Some(1), 3));
        let empty = byte_diff(b"", b"");
        assert_eq!((empty.first_diff_at, empty.diff_bytes), (None, 0));
        let from_empty = byte_diff(b"", b"xy");
        assert_eq!(
            (from_empty.first_diff_at, from_empty.diff_bytes),
            (Some(0), 2)
        );
    }

    #[test]
    fn scratch_directories_are_distinct_removed_on_drop_and_never_reused() {
        let a = ScratchDir::new("t").expect("a");
        let b = ScratchDir::new("t").expect("b");
        assert_ne!(a.path(), b.path());
        let name = a.path().file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.contains(&std::process::id().to_string()));
        assert!(a.path().is_dir());
        assert!(ScratchDir::create(a.path()).is_err());
        let kept = a.path().to_path_buf();
        drop(a);
        assert!(!kept.exists());
        assert!(b.path().is_dir());
    }

    #[test]
    fn an_archive_is_read_only_as_a_regular_file_within_the_limit() {
        let dir = ScratchDir::new("read").expect("dir");
        let file = dir.path().join("a.archive");
        std::fs::write(&file, b"12345").expect("write");
        assert_eq!(read_archive(&file, 5), Ok(b"12345".to_vec()));
        assert_eq!(
            read_archive(&file, 4),
            Err(CheckError::Archive("too large"))
        );
        assert_eq!(
            read_archive(dir.path(), 5),
            Err(CheckError::Archive("not a regular file"))
        );
        assert_eq!(
            read_archive(&dir.path().join("none"), 5),
            Err(CheckError::Archive("metadata"))
        );
    }

    #[test]
    fn the_gate_wait_returns_at_once_when_present_and_gives_up_at_the_limit() {
        let dir = ScratchDir::new("gate").expect("dir");
        let gate = dir.path().join("go");
        let missing = Instant::now();
        assert_eq!(
            wait_for_gate(&gate, Duration::from_millis(5), Duration::from_millis(100)),
            Err(GateError)
        );
        let waited = missing.elapsed();
        assert!(waited >= Duration::from_millis(100));
        assert!(waited < Duration::from_secs(10));
        std::fs::write(&gate, b"").expect("gate");
        assert_eq!(wait_for_gate(&gate, GATE_INTERVAL, GATE_LIMIT), Ok(()));
    }

    #[test]
    fn a_round_wider_than_four_starts_no_child() {
        let commands = (0..=WIDTH).map(|_| dummy("print")).collect();
        assert_eq!(run_round(commands, CHILD_LIMIT), Err(RoundError::TooWide));
    }

    #[test]
    fn a_round_of_four_collects_each_childs_standard_output() {
        let commands = (0..WIDTH).map(|_| dummy("print")).collect();
        let outputs = run_round(commands, CHILD_LIMIT).expect("round");
        assert_eq!(outputs.len(), WIDTH);
        for text in outputs {
            assert_eq!(
                text.lines().filter(|l| l.ends_with("dummy-line")).count(),
                1
            );
        }
    }

    #[test]
    fn a_child_that_exits_with_failure_fails_the_round() {
        let commands = vec![dummy("print"), dummy("fail")];
        assert_eq!(run_round(commands, CHILD_LIMIT), Err(RoundError::Failed(1)));
    }

    #[test]
    fn a_child_past_its_limit_is_killed_and_the_round_fails_without_waiting_for_it() {
        let started = Instant::now();
        let commands = vec![dummy("sleep"), dummy("sleep")];
        let result = run_round(commands, Duration::from_millis(1500));
        assert_eq!(result, Err(RoundError::TimedOut(0)));
        assert!(started.elapsed() < DUMMY_SLEEP / 2);
    }

    #[test]
    fn a_panic_while_a_guard_is_alive_still_stops_the_child() {
        let mut guard = ChildGuard::spawn(dummy("sleep"), CHILD_LIMIT).expect("spawn");
        let reader = guard.reader.take().expect("reader");
        let panicked = catch_unwind(AssertUnwindSafe(move || {
            let _guard = guard;
            panic!("test panic");
        }));
        assert!(panicked.is_err());
        let started = Instant::now();
        let text = reader.join().expect("reader");
        assert!(started.elapsed() < DUMMY_SLEEP / 2);
        assert!(!text.contains("dummy-line"));
    }

    #[test]
    fn the_child_command_names_one_test_passes_the_role_and_drops_shader_validation() {
        let command = child_command(
            &current_exe(),
            CHILD_TEST_NAME,
            true,
            &[
                (ROLE_ENV, OsStr::new("gemm-safe")),
                (OUT_ENV, OsStr::new("/x/y")),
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
        assert_eq!(value(ROLE_ENV), Some(Some(OsStr::new("gemm-safe"))));
        assert_eq!(value(OUT_ENV), Some(Some(OsStr::new("/x/y"))));
        assert_eq!(value(SHADER_VALIDATION_ENV), Some(None));
        assert_eq!(command.get_program(), current_exe().as_os_str());
    }
}

/// device に触る部分と、それを使う `#[ignore]` 付きの試験。
#[cfg(target_os = "macos")]
mod device {
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{DeviceOwnership, DeviceProvider, DeviceRequest, Profile};

    use super::{
        CHILD_LIMIT, CHILD_TEST_NAME, GATE_INTERVAL, GATE_LIMIT, Mode, OPS, OUT_ENV, Op, ROLE_ENV,
        SERIAL_RUNS, SHADER_VALIDATION_ENV, ScratchDir, check_written, child_command, child_line,
        child_line_from, hex, parse_role, read_archive, require_no_shader_validation, role_value,
        run_round, serial_line, sha256_bytes, wait_for_gate,
    };
    use crate::backend_metal::MetalDeviceProvider;

    /// 子の開始の合図のファイルのパスを渡す環境変数。
    const GATE_ENV: &str = "FANDHE_ARCHIVE_REPRO_GATE";
    /// archive として読むファイルの大きさの上限。
    const MAX_ARCHIVE_BYTES: u64 = 1 << 28;

    /// 子の役。環境変数の役の演算を数学モードつきで書き出し、行を 1 つ出す。
    // ART-31・ART-32
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn archive_child_writes_one_archive_for_its_role() {
        let value = std::env::var(ROLE_ENV).ok();
        let (op, mode) = match parse_role(value.as_deref()) {
            Ok(Some(role)) => role,
            Ok(None) => return,
            Err(_) => panic!("unsupported role value"),
        };
        let out = PathBuf::from(std::env::var_os(OUT_ENV).expect("output path variable"));
        assert!(out.is_absolute(), "output path must be absolute");
        if let Some(gate) = std::env::var_os(GATE_ENV)
            && wait_for_gate(Path::new(&gate), GATE_INTERVAL, GATE_LIMIT).is_err()
        {
            panic!("the start gate did not appear in time");
        }
        let device = MetalDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Metal,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .unwrap_or_else(|_| panic!("device request failed"));
        let hooks = device.artifact_hooks().expect("artifact hooks");
        let kernel = op.kernel();
        let bytes = hooks
            .compile_and_write_binary_archive(kernel.source(), kernel.entry(), mode.math(), &out)
            .unwrap_or_else(|_| panic!("archive write failed"));
        println!(
            "{}",
            child_line(op, mode, bytes.len(), &hex(&sha256_bytes(&bytes)))
        );
    }

    /// 別プロセス・別の一時ディレクトリで archive を 1 つ書かせ、行とファイルの両方で照らして、バイト列を返す。
    fn write_in_child(exe: &Path, op: Op, mode: Mode) -> Vec<u8> {
        let dir = ScratchDir::new(&role_value(op, mode)).expect("scratch directory");
        let out = dir.path().join(format!("{}.archive", role_value(op, mode)));
        let role = role_value(op, mode);
        let command = child_command(
            exe,
            CHILD_TEST_NAME,
            true,
            &[(ROLE_ENV, OsStr::new(&role)), (OUT_ENV, out.as_os_str())],
        );
        let outputs = run_round(vec![command], CHILD_LIMIT)
            .unwrap_or_else(|e| panic!("child round failed: {e:?}"));
        let line = child_line_from(&outputs[0], op, mode)
            .unwrap_or_else(|e| panic!("child output check failed: {e:?}"));
        let bytes = read_archive(&out, MAX_ARCHIVE_BYTES)
            .unwrap_or_else(|e| panic!("archive read failed: {e:?}"));
        check_written(&line, &bytes).unwrap_or_else(|e| panic!("archive check failed: {e:?}"));
        bytes
    }

    /// 3 演算を Safe で別プロセスに 2 回ずつ書かせ、2 つのバイト列が演算ごとに一致する。
    // ART-31・ART-32
    #[test]
    #[ignore = "touches the Metal device; run only in a dedicated device session"]
    fn serial_archives_of_the_three_kernels_are_identical() {
        if let Err(message) =
            require_no_shader_validation(std::env::var_os(SHADER_VALIDATION_ENV).as_deref())
        {
            panic!("{message}");
        }
        let exe = std::env::current_exe().expect("current exe");
        let mut results = Vec::new();
        for op in OPS {
            let runs: Vec<Vec<u8>> = (0..SERIAL_RUNS)
                .map(|_| write_in_child(&exe, op, Mode::Safe))
                .collect();
            let a = hex(&sha256_bytes(&runs[0]));
            let b = hex(&sha256_bytes(&runs[1]));
            println!("{}", serial_line(op, &a, runs[0] == runs[1]));
            results.push((op, a, b));
        }
        for (op, a, b) in results {
            assert_eq!(
                a,
                b,
                "serial archives differ: op={} sha256_a={a} sha256_b={b}",
                op.name()
            );
        }
    }
}
