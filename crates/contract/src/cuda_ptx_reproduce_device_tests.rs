//! NVRTC を直接呼ぶ経路で、CUDA C の 3 つのカーネルの PTX が作るたびに同じになるかを測る device の要る試験と、
//! その純粋な部品（TASK-536 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。カーネルのソースと NVRTC のオプションは `cuda_ptx_device_tests` の
//! ものを使い、safe な `cudarc::nvrtc::compile_ptx_with_opts` だけで PTX のテキストを作る。GPU には何も投入せず、
//! 契約の `create_pipeline` も通らない。
//!
//! 並行の腕は、試験のバイナリ自身を子のプロセスとして起こす。子は親と同じ試験を環境変数 `ROLE_ENV` つきで流したもので、
//! 子の役の試験は別に無い。親は子の標準出力の行（`format_line` の書式）を読み取って照らす。
//! 子の数・打ち切り・行の読み取り・環境変数の照合はどこでも流れる純粋な部分で、NVRTC を呼ぶ部分は `device` module にあり、
//! `#[ignore]` 付き。エラーは固定の文言で、パス・環境変数の中身・PID を含めない。

use std::collections::BTreeSet;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::cuda_ptx_device_tests::{
    GEMM_ENTRY, GEMM_SOURCE, RELU_ENTRY, RELU_SOURCE, TOPK_ENTRY, TOPK_SOURCE,
};

/// 3 演算の入口名とソース。
const OPS: [(&str, &str); 3] = [
    (GEMM_ENTRY, GEMM_SOURCE),
    (RELU_ENTRY, RELU_SOURCE),
    (TOPK_ENTRY, TOPK_SOURCE),
];

/// 演算ごとの直列の回数。
const SERIAL_RUNS: usize = 2;
/// 同時に生きる子の数の上限であり、1 ラウンドで起こす子の数。
const WIDTH: usize = 4;
/// 並行のラウンドの数。
const ROUNDS: usize = 5;
/// 演算ごとの標本の数（直列 + 並行）。
const PER_OP: usize = SERIAL_RUNS + WIDTH * ROUNDS;
/// 3 演算の標本の数。
const TOTAL: usize = PER_OP * OPS.len();
const _: () = assert!(PER_OP == 22 && TOTAL == 66 && WIDTH == 4);

/// PTX の見出しの版の行から読んだ版の、照らす値。
const EXPECTED_RELEASE: &str = "13.0";

/// 子の役を渡す環境変数の名前。値は `role_value` の形だけを受け付ける。
const ROLE_ENV: &str = "FANDHE_PTX_REPRODUCE_ROLE";
/// 子として起こす試験の名前（`--list` の表記）。親の試験と同じ。
const CHILD_TEST_NAME: &str = "cuda_ptx_reproduce_device_tests::device::ptx_is_identical_across_serial_and_parallel_runs_with_a_seed";

/// 子 1 つの打ち切り。NVRTC の読み込みと 3 つのコンパイルに十分で、同時に 4 つが CPU を取り合っても足りる値。
const CHILD_LIMIT: Duration = Duration::from_secs(60);
/// 子の待ちの確認の間隔。
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// 子の標準出力を取り込む上限（これを超えた分は読み捨てる）。
const MAX_CHILD_OUTPUT: u64 = 1 << 20;

/// 腕。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arm {
    Serial,
    Parallel,
}

impl Arm {
    fn as_str(self) -> &'static str {
        match self {
            Self::Serial => "serial",
            Self::Parallel => "parallel",
        }
    }
}

/// PTX 1 つの記録。標準出力の 1 行に対応する。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    entry: &'static str,
    release: String,
    sha256: String,
    arm: Arm,
    seed: bool,
    round: usize,
    child: Option<usize>,
}

/// 1 行の書式。既存の `ptx entry=… release=… sha256=…` の後ろに腕・seed の有無・ラウンド・子の番号を足す。
fn format_line(line: &Line) -> String {
    let child = line
        .child
        .map_or_else(|| "-".to_string(), |c| c.to_string());
    format!(
        "ptx entry={} release={} sha256={} arm={} seed={} round={} child={child}",
        line.entry,
        line.release,
        line.sha256,
        line.arm.as_str(),
        if line.seed { "on" } else { "off" },
        line.round,
    )
}

fn is_release_text(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 16
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

fn is_sha256_text(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `text` の 1 行から `format_line` の書式の記録を読む。行の途中に `ptx entry=` があればそこから読む
/// （単独で流した試験の枠は行頭に試験の名前を出すので、出力の行がその後ろに続く）。形が違えば `None`。
fn parse_line(text: &str) -> Option<Line> {
    let rest = &text[text.find("ptx entry=")?..];
    let mut tokens = rest.split_whitespace();
    if tokens.next()? != "ptx" {
        return None;
    }
    let mut value =
        |key: &str| -> Option<&str> { tokens.next()?.strip_prefix(key)?.strip_prefix('=') };
    let entry_text = value("entry")?;
    let entry = OPS.iter().map(|op| op.0).find(|e| *e == entry_text)?;
    let release = value("release")?;
    let sha256 = value("sha256")?;
    let arm = match value("arm")? {
        "serial" => Arm::Serial,
        "parallel" => Arm::Parallel,
        _ => return None,
    };
    let seed = match value("seed")? {
        "on" => true,
        "off" => false,
        _ => return None,
    };
    let round = value("round")?.parse::<usize>().ok()?;
    let child = match value("child")? {
        "-" => None,
        n => Some(n.parse::<usize>().ok()?),
    };
    if tokens.next().is_some() || !is_release_text(release) || !is_sha256_text(sha256) {
        return None;
    }
    Some(Line {
        entry,
        release: release.to_string(),
        sha256: sha256.to_string(),
        arm,
        seed,
        round,
        child,
    })
}

/// 子へ渡す役の値。`<ラウンド>-<子の番号>`。
fn role_value(round: usize, child: usize) -> String {
    format!("{round}-{child}")
}

/// 役の環境変数の値の照合の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RoleError;

/// 環境変数の値（無ければ `None`）を子の役 `(ラウンド, 子の番号)` に照合する。無ければ親（`Ok(None)`）。
/// 値があって `role_value` の範囲の形でなければ失敗にし、親として動き直して子をさらに起こす連鎖を作らない。
fn parse_role(value: Option<&str>) -> Result<Option<(usize, usize)>, RoleError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let (round, child) = value.split_once('-').ok_or(RoleError)?;
    let digits = |s: &str| !s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(round) || !digits(child) {
        return Err(RoleError);
    }
    let round: usize = round.parse().map_err(|_| RoleError)?;
    let child: usize = child.parse().map_err(|_| RoleError)?;
    if round >= ROUNDS || child >= WIDTH {
        return Err(RoleError);
    }
    Ok(Some((round, child)))
}

/// 子の出力のテキストから、頼んだ役の 3 演算の記録を読む。演算の並び・腕・seed・ラウンド・子の番号が頼んだ値と
/// 合わなければ失敗（`--exact` が何にも当たらないと試験の枠は 0 件で正常に終わるので、行が無いことで気づく）。
fn lines_from_child(text: &str, round: usize, child: usize) -> Result<Vec<Line>, CheckError> {
    let lines: Vec<Line> = text.lines().filter_map(parse_line).collect();
    if lines.len() != OPS.len() {
        return Err(CheckError::ChildLines);
    }
    for (line, (entry, _)) in lines.iter().zip(OPS) {
        let expected = (entry, Arm::Parallel, true, round, Some(child));
        if (line.entry, line.arm, line.seed, line.round, line.child) != expected {
            return Err(CheckError::ChildLines);
        }
    }
    Ok(lines)
}

/// 標本の照らしの失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CheckError {
    /// 子の出力の行が頼んだ役と合わない。
    ChildLines,
    /// 標本の数・腕ごとの数・番号の重なりが計画と違う。
    Plan(&'static str),
    /// 演算の sha256 が 1 つに揃わない。
    ShaDiffers(&'static str),
    /// 演算の版が期待と違う。
    Release(&'static str),
}

/// seed 付きの 66 個の標本が計画どおり（演算ごとに直列 2・並行 20 で番号が重ならない）で、演算ごとに sha256 が
/// 1 つに揃い、版が `EXPECTED_RELEASE` であることを照らす。期待の sha256 の値は持たず、標本どうしを比べる。
fn check_samples(lines: &[Line]) -> Result<(), CheckError> {
    if lines.len() != TOTAL {
        return Err(CheckError::Plan("total"));
    }
    for (entry, _) in OPS {
        let mine: Vec<&Line> = lines.iter().filter(|l| l.entry == entry).collect();
        if mine.len() != PER_OP || mine.iter().any(|l| !l.seed) {
            return Err(CheckError::Plan(entry));
        }
        let keys: BTreeSet<(bool, usize, Option<usize>)> = mine
            .iter()
            .map(|l| (l.arm == Arm::Parallel, l.round, l.child))
            .collect();
        let serial = mine.iter().filter(|l| l.arm == Arm::Serial).count();
        if keys.len() != PER_OP || serial != SERIAL_RUNS {
            return Err(CheckError::Plan(entry));
        }
        let shas: BTreeSet<&str> = mine.iter().map(|l| l.sha256.as_str()).collect();
        if shas.len() != 1 {
            return Err(CheckError::ShaDiffers(entry));
        }
        if mine.iter().any(|l| l.release != EXPECTED_RELEASE) {
            return Err(CheckError::Release(entry));
        }
    }
    Ok(())
}

/// seed なしの参考の腕の、演算ごとの「直列 2 回の sha256 が同じだったか」。合否には使わない。
fn reference_identical(lines: &[Line]) -> Vec<(&'static str, bool)> {
    OPS.iter()
        .map(|(entry, _)| {
            let shas: BTreeSet<&str> = lines
                .iter()
                .filter(|l| l.entry == *entry)
                .map(|l| l.sha256.as_str())
                .collect();
            (*entry, shas.len() == 1)
        })
        .collect()
}

/// 子のプロセスの入れ物。落とすと、まだ終わっていなければ kill して wait し、標準出力の読み取りを閉じる。
struct ChildGuard {
    child: Child,
    reader: Option<JoinHandle<String>>,
    deadline: Instant,
    status: Option<ExitStatus>,
}

impl ChildGuard {
    /// `command` を標準入力なし・標準出力は読み取り・標準エラーは親のものを引き継いで起こす。
    /// 標準出力は専用のスレッドが読み続けるので、子の出力が詰まって子が止まることはない。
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
            // 上限を超えた分は読み捨てて、子の書き込みを止めない。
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
            // 起こした子だけを止める。止めた後に wait まで行って、子を残さない。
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
pub(super) enum RoundError {
    /// 同時に生きる子の上限 `WIDTH` を超える数を頼まれた（何も起こさない）。
    TooWide,
    Spawn(usize),
    Wait(usize),
    /// 打ち切りを過ぎた。起こした子はすべて止めて wait してある。
    TimedOut(usize),
    /// 終了コードが成功でない。
    Failed(usize),
}

/// `commands` の子をすべて起こし、すべてが終わるまで待って、子ごとの標準出力を返す。起こす数は `WIDTH` まで。
/// 子ごとに起こした時点から `limit` までを上限とし、過ぎたら起こした子をすべて kill して wait してから失敗を返す。
/// 途中で panic しても `ChildGuard` の `Drop` が子を止める。
pub(super) fn run_round(
    commands: Vec<Command>,
    limit: Duration,
) -> Result<Vec<String>, RoundError> {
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

/// 試験のバイナリ自身を、名前が `test_name` の試験だけを流す子として組み立てる。`ignored` が真なら `--ignored` を付ける
/// （`#[ignore]` 付きの試験を流すとき）。`env_value` は `env_name` にだけ渡し、環境は引き継ぐ（NVRTC のライブラリの探索に要る）。
pub(super) fn child_command(
    exe: &Path,
    test_name: &str,
    ignored: bool,
    env_name: &str,
    env_value: &str,
) -> Command {
    let mut command = Command::new(exe);
    command.args(["--exact", test_name]);
    if ignored {
        command.arg("--ignored");
    }
    command
        .args(["--nocapture", "--test-threads=1"])
        .env(env_name, env_value);
    command
}

#[cfg(test)]
mod pure_tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::time::Duration;

    use super::{
        Arm, CHILD_LIMIT, CHILD_TEST_NAME, CheckError, ChildGuard, Line, OPS, PER_OP, ROLE_ENV,
        ROUNDS, RoleError, RoundError, SERIAL_RUNS, TOTAL, WIDTH, check_samples, child_command,
        format_line, lines_from_child, parse_line, parse_role, reference_identical, role_value,
        run_round,
    };

    /// 単独で流すと何もしない、子の役を演じる試験の名前。
    const DUMMY_TEST_NAME: &str = "cuda_ptx_reproduce_device_tests::pure_tests::dummy_child";
    /// ダミーの子の役を渡す環境変数。
    const DUMMY_ENV: &str = "FANDHE_PTX_REPRODUCE_DUMMY";
    /// ダミーの子が寝る長さ。打ち切りの試験が失敗しても、これを過ぎれば子は終わる。
    const DUMMY_SLEEP: std::time::Duration = std::time::Duration::from_secs(120);

    fn sha(c: char) -> String {
        c.to_string().repeat(64)
    }

    fn line(entry_index: usize, sha: String, arm: Arm, round: usize, child: Option<usize>) -> Line {
        Line {
            entry: OPS[entry_index].0,
            release: "13.0".to_string(),
            sha256: sha,
            arm,
            seed: true,
            round,
            child,
        }
    }

    /// 計画どおりの 66 個。演算ごとに `shas[演算]` で揃える。
    fn plan_lines(shas: [String; 3]) -> Vec<Line> {
        let mut lines = Vec::new();
        for (i, s) in shas.iter().enumerate() {
            for r in 0..SERIAL_RUNS {
                lines.push(line(i, s.clone(), Arm::Serial, r, None));
            }
            for r in 0..ROUNDS {
                for c in 0..WIDTH {
                    lines.push(line(i, s.clone(), Arm::Parallel, r, Some(c)));
                }
            }
        }
        lines
    }

    fn current_exe() -> std::path::PathBuf {
        std::env::current_exe().expect("current exe")
    }

    /// ダミーの子の役を演じる。環境変数が無ければ何もしない（子として起こされたときだけ意味がある）。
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
        child_command(&current_exe(), DUMMY_TEST_NAME, false, DUMMY_ENV, role)
    }

    /// `--list` の出力で、`name: test` の行がちょうど 1 件あること。
    fn listed_once(name: &str) -> bool {
        let out = std::process::Command::new(current_exe())
            .arg("--list")
            .output()
            .expect("list");
        let expected = format!("{name}: test");
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| *l == expected)
            .count()
            == 1
    }

    #[test]
    fn the_plan_is_22_samples_per_operation_and_66_in_all_with_at_most_4_children() {
        assert_eq!((SERIAL_RUNS, WIDTH, ROUNDS), (2, 4, 5));
        assert_eq!((PER_OP, TOTAL, OPS.len()), (22, 66, 3));
        assert_eq!(WIDTH * ROUNDS, 20);
        assert_eq!(plan_lines([sha('a'), sha('b'), sha('c')]).len(), TOTAL);
    }

    #[test]
    fn the_test_names_used_to_start_children_are_listed_exactly_once() {
        assert!(listed_once(CHILD_TEST_NAME));
        assert!(listed_once(DUMMY_TEST_NAME));
    }

    #[test]
    fn a_line_round_trips_and_is_read_after_a_test_name_prefix() {
        let l = line(1, sha('0'), Arm::Parallel, 3, Some(2));
        let text = format_line(&l);
        assert_eq!(
            text,
            format!(
                "ptx entry=elementwise_relu_main release=13.0 sha256={} arm=parallel seed=on round=3 child=2",
                sha('0')
            )
        );
        assert_eq!(parse_line(&text), Some(l.clone()));
        let glued = format!("test cuda_ptx_reproduce_device_tests::device::x ... {text}");
        assert_eq!(parse_line(&glued), Some(l));
        let serial = Line {
            seed: false,
            ..line(0, sha('f'), Arm::Serial, 1, None)
        };
        assert_eq!(parse_line(&format_line(&serial)), Some(serial));
    }

    #[test]
    fn malformed_lines_are_not_read() {
        let good = format_line(&line(0, sha('a'), Arm::Serial, 0, None));
        assert!(parse_line(&good).is_some());
        for bad in [
            "",
            "running 1 test",
            "test result: ok. 1 passed",
            &good.replace("gemm_main", "other_main"),
            &good.replace("arm=serial", "arm=other"),
            &good.replace("seed=on", "seed=maybe"),
            &good.replace("round=0", "round=x"),
            &good.replace(&sha('a'), &sha('A')),
            &good.replace(&sha('a'), &sha('a')[..63]),
            &good.replace("release=13.0", "release="),
            &format!("{good} extra=1"),
            "ptx entry=gemm_main release=13.0",
        ] {
            assert_eq!(parse_line(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_role_accepts_only_a_round_and_a_child_inside_the_plan() {
        assert_eq!(parse_role(None), Ok(None));
        assert_eq!(parse_role(Some("0-0")), Ok(Some((0, 0))));
        assert_eq!(parse_role(Some("4-3")), Ok(Some((4, 3))));
        assert_eq!(parse_role(Some(&role_value(2, 1))), Ok(Some((2, 1))));
        for bad in [
            "", "-", "5-0", "0-4", "0", "a-b", "0-1-2", " 0-1", "00-1x", "1--1", "+1-0", "gemm",
            "../x", "0-1;ls",
        ] {
            assert_eq!(parse_role(Some(bad)), Err(RoleError), "{bad}");
        }
    }

    #[test]
    fn child_output_must_hold_the_three_lines_of_the_requested_role() {
        let lines: Vec<String> = (0..OPS.len())
            .map(|i| format_line(&line(i, sha('1'), Arm::Parallel, 2, Some(3))))
            .collect();
        let text = format!(
            "running 1 test\ntest x ... {}\n{}\n{}\nok\n",
            lines[0], lines[1], lines[2]
        );
        let got = lines_from_child(&text, 2, 3).expect("lines");
        assert_eq!(got.len(), 3);
        assert_eq!(lines_from_child(&text, 2, 2), Err(CheckError::ChildLines));
        assert_eq!(lines_from_child(&text, 1, 3), Err(CheckError::ChildLines));
        // 試験の名前が何にも当たらないときの出力は行が 0 件で、通さない。
        assert_eq!(
            lines_from_child("running 0 tests\n\ntest result: ok. 0 passed\n", 2, 3),
            Err(CheckError::ChildLines)
        );
        let reversed = format!("{}\n{}\n{}\n", lines[1], lines[0], lines[2]);
        assert_eq!(
            lines_from_child(&reversed, 2, 3),
            Err(CheckError::ChildLines)
        );
        let four = format!("{text}{}\n", lines[0]);
        assert_eq!(lines_from_child(&four, 2, 3), Err(CheckError::ChildLines));
    }

    #[test]
    fn the_samples_must_match_the_plan_and_agree_per_operation() {
        let ok = plan_lines([sha('a'), sha('b'), sha('c')]);
        assert_eq!(check_samples(&ok), Ok(()));

        let mut short = ok.clone();
        short.pop();
        assert_eq!(check_samples(&short), Err(CheckError::Plan("total")));

        let mut differs = ok.clone();
        differs[10].sha256 = sha('d');
        assert_eq!(
            check_samples(&differs),
            Err(CheckError::ShaDiffers(OPS[0].0))
        );

        let mut last = ok.clone();
        let n = last.len() - 1;
        last[n].sha256 = sha('e');
        assert_eq!(check_samples(&last), Err(CheckError::ShaDiffers(OPS[2].0)));

        let mut release = ok.clone();
        release[30].release = "12.9".to_string();
        assert_eq!(check_samples(&release), Err(CheckError::Release(OPS[1].0)));

        // 番号が重なる（同じ子の記録が 2 つ）と、数が合っていても通さない。
        let mut dup = ok.clone();
        dup[5] = dup[4].clone();
        assert_eq!(check_samples(&dup), Err(CheckError::Plan(OPS[0].0)));

        // seed なしの標本は seed 付きの 66 個に数えない。
        let mut unseeded = ok;
        unseeded[0].seed = false;
        assert_eq!(check_samples(&unseeded), Err(CheckError::Plan(OPS[0].0)));
    }

    #[test]
    fn the_reference_arm_reports_whether_two_runs_were_identical_per_operation() {
        let mut lines = Vec::new();
        for (i, (a, b)) in [('a', 'a'), ('b', 'c'), ('d', 'd')].into_iter().enumerate() {
            lines.push(line(i, sha(a), Arm::Serial, 0, None));
            lines.push(line(i, sha(b), Arm::Serial, 1, None));
        }
        let got = reference_identical(&lines);
        assert_eq!(
            got,
            vec![(OPS[0].0, true), (OPS[1].0, false), (OPS[2].0, true)]
        );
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
        let started = std::time::Instant::now();
        // 2 つとも上限より長く寝るので、起動の速さによらず、先に起こした子が先に上限を過ぎる。
        let commands = vec![dummy("sleep"), dummy("sleep")];
        let result = run_round(commands, std::time::Duration::from_millis(1500));
        assert_eq!(result, Err(RoundError::TimedOut(0)));
        // 読み取りの終わりまで待って戻るので、早く戻れば 2 つとも止まっている。
        assert!(started.elapsed() < DUMMY_SLEEP / 2);
    }

    #[test]
    fn a_panic_while_a_guard_is_alive_still_stops_the_child() {
        let mut guard = ChildGuard::spawn(dummy("sleep"), CHILD_LIMIT).expect("spawn");
        // 読み取りのスレッドは先に取り出しておく。子が止まれば標準出力が閉じて、読み取りが終わる。
        let reader = guard.reader.take().expect("reader");
        let panicked = catch_unwind(AssertUnwindSafe(move || {
            let _guard = guard;
            panic!("test panic");
        }));
        assert!(panicked.is_err());
        let started = std::time::Instant::now();
        let text = reader.join().expect("reader");
        assert!(started.elapsed() < DUMMY_SLEEP / 2);
        assert!(!text.contains("dummy-line"));
    }

    #[test]
    fn the_child_command_starts_only_the_named_test_and_passes_the_role_by_environment() {
        let command = child_command(&current_exe(), CHILD_TEST_NAME, true, ROLE_ENV, "1-2");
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
        assert_eq!(envs.len(), 1);
        assert_eq!(envs[0].0, ROLE_ENV);
        assert_eq!(
            envs[0].1.map(|v| v.to_string_lossy().into_owned()),
            Some("1-2".to_string())
        );
        assert_eq!(command.get_program(), current_exe().as_os_str());
    }

    #[test]
    fn the_limits_leave_the_childrens_own_deadlines_to_fire_first() {
        // 並行の部分は試験のスレッドで流し、子ごとの打ち切りだけで終わる。最悪でもラウンドごとの上限の和。
        assert!(CHILD_LIMIT * (ROUNDS as u32) <= Duration::from_secs(300));
    }
}

/// NVRTC を呼ぶ部分と、それを使う `#[ignore]` 付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use cudarc::nvrtc::{CompileOptions, compile_ptx_with_opts};
    use fandhe_silicon_core::hash::sha256_bytes;

    use super::{
        Arm, CHILD_LIMIT, CHILD_TEST_NAME, Line, OPS, ROLE_ENV, ROUNDS, TOTAL, WIDTH,
        check_samples, child_command, format_line, lines_from_child, parse_role,
        reference_identical, role_value, run_round,
    };
    use crate::cuda_ptx_device_tests::{NVRTC_OPTIONS, hex, nvrtc_release};

    /// 直列の NVRTC の呼び出し（演算ごとに 2 回、計 6 回）をまとめて待つ上限。殺せない呼び出しだけに使う。
    const SERIAL_LIMIT: Duration = Duration::from_secs(60);

    /// `body` を別のスレッドで流し、`SERIAL_LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
    /// 子のプロセスを持つ部分には使わない（切り離された本体のスレッドの `Drop` は走らないため）。
    fn within<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> T {
        let (sender, receiver) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _ = sender.send(body());
        });
        match receiver.recv_timeout(SERIAL_LIMIT) {
            Ok(value) => {
                let _ = handle.join();
                value
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = handle.join() {
                    std::panic::resume_unwind(payload);
                }
                panic!("the test body ended without reporting");
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("the test body did not end within {SERIAL_LIMIT:?}")
            }
        }
    }

    /// `source` を NVRTC で PTX のテキストにする。`seed` が真なら `NVRTC_OPTIONS`（arch と seed）、偽なら arch だけを渡す。
    /// device の NVRTC の呼び出し口を通らず、GPU には何も投入しない。
    fn nvrtc_ptx(source: &str, seed: bool) -> String {
        let used: &[&str] = if seed {
            &NVRTC_OPTIONS
        } else {
            &NVRTC_OPTIONS[..1]
        };
        let options = CompileOptions {
            options: used.iter().map(|o| (*o).to_string()).collect(),
            ..CompileOptions::default()
        };
        compile_ptx_with_opts(source, options)
            .expect("NVRTC")
            .to_src()
    }

    /// 3 演算を `rounds` 回ずつ、この場で直列に作った記録（演算ごとにまとめた順）。
    fn serial_lines(seed: bool, rounds: usize) -> Vec<Line> {
        let mut lines = Vec::new();
        for (entry, source) in OPS {
            for round in 0..rounds {
                lines.push(record(entry, source, seed, Arm::Serial, round, None));
            }
        }
        lines
    }

    fn record(
        entry: &'static str,
        source: &str,
        seed: bool,
        arm: Arm,
        round: usize,
        child: Option<usize>,
    ) -> Line {
        let ptx = nvrtc_ptx(source, seed);
        Line {
            entry,
            release: nvrtc_release(&ptx).unwrap_or("none").to_string(),
            sha256: hex(&sha256_bytes(ptx.as_bytes())),
            arm,
            seed,
            round,
            child,
        }
    }

    /// 子の役。3 演算を seed 付きで作って 1 行ずつ出す。
    fn child_main(round: usize, child: usize) {
        for (entry, source) in OPS {
            let line = record(entry, source, true, Arm::Parallel, round, Some(child));
            println!("{}", format_line(&line));
        }
    }

    /// 4 つずつ `ROUNDS` ラウンドの子を起こして、子ごとの記録を集める。1 ラウンドの子がすべて終わってから次へ進む。
    fn parallel_lines() -> Vec<Line> {
        let exe = std::env::current_exe().expect("current exe");
        let mut lines = Vec::new();
        for round in 0..ROUNDS {
            let commands = (0..WIDTH)
                .map(|child| {
                    child_command(
                        &exe,
                        CHILD_TEST_NAME,
                        true,
                        ROLE_ENV,
                        &role_value(round, child),
                    )
                })
                .collect();
            let outputs = run_round(commands, CHILD_LIMIT)
                .unwrap_or_else(|e| panic!("parallel round {round} failed: {e:?}"));
            for (child, text) in outputs.iter().enumerate() {
                let got = lines_from_child(text, round, child)
                    .unwrap_or_else(|e| panic!("child {child} of round {round}: {e:?}"));
                lines.extend(got);
            }
        }
        lines
    }

    // ART-34
    /// seed 付きで、演算ごとに直列 2 回と 4 プロセス並行 × 5 ラウンド（20 個）の PTX を作り、66 個の sha256 が演算ごとに
    /// すべて同じ。環境変数 `ROLE_ENV` つきで起こされたときは子の役で、3 演算を 1 回ずつ作って 1 行ずつ出すだけ。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_is_identical_across_serial_and_parallel_runs_with_a_seed() {
        let value = std::env::var(ROLE_ENV).ok();
        match parse_role(value.as_deref()) {
            Ok(Some((round, child))) => return child_main(round, child),
            Ok(None) => {}
            Err(_) => panic!("unsupported role value"),
        }
        let mut lines = within(|| serial_lines(true, super::SERIAL_RUNS));
        for line in &lines {
            println!("{}", format_line(line));
        }
        let parallel = parallel_lines();
        for line in &parallel {
            println!("{}", format_line(line));
        }
        lines.extend(parallel);
        println!("ptx samples total={}", lines.len());
        assert_eq!(lines.len(), TOTAL);
        check_samples(&lines).unwrap_or_else(|e| panic!("reproduction check failed: {e:?}"));
    }

    // ART-34
    /// seed なしの参考の腕。演算ごとに直列 2 回作って、sha256 が同じだったかを出す。一致は合否にせず、
    /// 作れたことと標本の数（演算ごとに 2 個）だけを照らす。
    #[test]
    #[ignore = "requires a CUDA device"]
    fn ptx_without_a_seed_is_printed_for_two_serial_runs() {
        let lines = within(|| serial_lines(false, 2));
        for line in &lines {
            println!("{}", format_line(line));
        }
        assert_eq!(lines.len(), OPS.len() * 2);
        for (entry, identical) in reference_identical(&lines) {
            println!("ptx-reference entry={entry} seed=off identical={identical}");
        }
    }
}
