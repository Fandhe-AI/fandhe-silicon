//! CPU の時計の分解能の 1 行を、合成の回の中で `scripts/perf-record-check.sh --session ... --clock` に通す試験
//! （TASK-2950・Issue #8489 のポインタ）。device に触れない。
//!
//! 1 行は bin と同じ書き出しの関数 `write_summary_json` で作り（読みは 100 万回分）、回の記録・probe の記録は
//! 明らかなダミーの値で作業ディレクトリに置く。bash と python3 が無い環境では失敗にする（飛ばさない）。
//! 作業ディレクトリは一時ディレクトリの実パスの下に、既存の名前を避けて自分で新しく作る。作る前に、親とその祖先がすべて
//! 自分と root 以外に名前を差し替えられない場所であること（持ち主が自分か root、group・other の書き込みのビットが無いか
//! sticky、macOS では拡張の ACL が無い）を、bin の試験の一時ディレクトリ（`test_dir`）と同じ規則でルートから順に確かめ、
//! 満たさなければ失敗にする。これで、作ったディレクトリやその祖先を他人が改名して別のものを置くことはできない。作業
//! ディレクトリは名前で消さない。検査を流した後に、書いたファイルを、書いたときに開いた記述子で長さ 0 に切り詰める（名前を
//! たどらないので、名前が差し替えられてもほかのファイルには触れない。空の名前は一時ディレクトリの掃除に任せる。切り詰めの失敗は
//! 試験の失敗にする。試験が途中で失敗したときも、落ちるときに同じ片づけを試みる）。
#![cfg(unix)]

use measure_clock_resolution::{
    CLOCK_CPU, CPU_READINGS, Config, cpu_resolution, write_summary_json,
};
use measure_perf::record::{CommitSha, Id, SessionRef, UtcTime};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

const SESSION: &str = "example-session";
const PROBE_BEFORE: &str = "{\"utc\":\"2000-01-01T00:02:00Z\",\"power_source\":\"ac\",\"low_power_mode\":false,\"thermal_warning\":false,\"loadavg\":[1.5,0.25,12.0],\"reference\":{\"sleep_minutes\":1,\"display_sleep_minutes\":2,\"disk_sleep_minutes\":3},\"unavailable\":[],\"not_probed\":[\"resident_process_stopped\",\"gui_login_state\"]}\n";
const PROBE_AFTER: &str = "{\"utc\":\"2000-01-01T00:02:30Z\",\"power_source\":\"ac\",\"low_power_mode\":false,\"thermal_warning\":false,\"loadavg\":[1.5,0.25,12.0],\"reference\":{\"sleep_minutes\":1,\"display_sleep_minutes\":2,\"disk_sleep_minutes\":3},\"unavailable\":[],\"not_probed\":[\"resident_process_stopped\",\"gui_login_state\"]}\n";

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// 固定のパスのコマンドを流し、成功したときの標準出力を返す。
fn run_fixed(program: &str, args: &[&std::ffi::OsStr]) -> String {
    let out = Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("cannot run {program}: {e}"));
    assert!(out.status.success(), "{program} failed");
    String::from_utf8(out.stdout).expect("output is not UTF-8")
}

/// `ls -ldeq` の出力に拡張の ACL が表れているか（1 行目の最初の項目が `+` で終わる、または ACL の項目の行がある）。
#[cfg(target_os = "macos")]
fn ls_output_has_acl(output: &str) -> bool {
    let mut lines = output.lines();
    let first_has_plus = lines
        .next()
        .and_then(|l| l.split_whitespace().next())
        .is_some_and(|t| t.ends_with('+'));
    first_has_plus
        || lines.any(|l| {
            let t = l.trim_start();
            let digits = t.chars().take_while(char::is_ascii_digit).count();
            digits > 0 && t[digits..].starts_with(':')
        })
}

/// 作業ディレクトリの親（一時ディレクトリの実パス）。その祖先のすべてが、持ち主が自分か root で、group・other の
/// 書き込みのビットが無いか sticky で、macOS では拡張の ACL が無いことを確かめる（満たさなければ panic）。
/// 確かめるのはプロセスで 1 回だけ。
fn safe_parent() -> PathBuf {
    use std::os::unix::fs::MetadataExt;
    static PARENT: OnceLock<PathBuf> = OnceLock::new();
    PARENT
        .get_or_init(|| {
            let parent = std::fs::canonicalize(std::env::temp_dir())
                .expect("cannot resolve the temporary directory");
            let uid: u32 = run_fixed("/usr/bin/id", &["-u".as_ref()])
                .trim()
                .parse()
                .expect("cannot read the own uid");
            // ルートから順に確かめる。確かめ終えた祖先はほかの人が差し替えられないので、次の要素の lstat も同じ実体を見る。
            let mut chain: Vec<&std::path::Path> = parent.ancestors().collect();
            chain.reverse();
            for dir in chain {
                let meta =
                    std::fs::symlink_metadata(dir).expect("cannot inspect the temporary directory");
                assert!(
                    meta.is_dir(),
                    "an ancestor of the temporary directory is not a directory"
                );
                assert!(
                    meta.uid() == uid || meta.uid() == 0,
                    "an ancestor of the temporary directory has another owner"
                );
                assert!(
                    meta.mode() & 0o022 == 0 || meta.mode() & 0o1000 != 0,
                    "an ancestor of the temporary directory is writable by others"
                );
                #[cfg(target_os = "macos")]
                assert!(
                    !ls_output_has_acl(&run_fixed(
                        "/bin/ls",
                        &["-ldeq".as_ref(), "--".as_ref(), dir.as_os_str()]
                    )),
                    "an ancestor of the temporary directory has an extended ACL"
                );
            }
            parent
        })
        .clone()
}

/// 試験ごとの作業ディレクトリ（[`safe_parent`] の下）と、その中に書いたファイルの開いたままの記述子。
///
/// 片づけは名前で消さない。名前を照らしてから消すまでの間に、同じ uid の別のプロセスが名前を差し替えると、照らした実体と
/// 違うものを消しうるためである（`unlinkat` も名前で消す）。代わりに、書いたときに開いたファイルの記述子で長さを 0 に
/// 切り詰める。記述子は作った実体だけを指すので、名前が差し替えられても、ほかのファイルには触れない。大きくなりうる時計の
/// 1 行の中身はこれで残らず、空のファイルとディレクトリの名前は一時ディレクトリの掃除に任せる（bin の試験の一時
/// ディレクトリと同じ扱い）。
struct WorkDir {
    path: PathBuf,
    /// 書いたファイルの (作業ディレクトリからの相対のパス, 開いたままの記述子)。
    files: Vec<(String, std::fs::File)>,
    cleaned: bool,
}

impl WorkDir {
    /// 作業ディレクトリの直下などに、mode `0o700` のディレクトリを新しく作る。
    fn mkdir(&mut self, rel: &str) {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(self.path.join(rel))
            .unwrap();
    }

    /// mode `0o600` のファイルを新しく作り（既にある名前は使わない）、記述子を控えてから中身を書く。検査は記録のファイルを
    /// 自分と root 以外が書き換えられると止めるので、作った後に権限を変えない。
    fn write(&mut self, rel: &str, contents: &[u8]) -> PathBuf {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let p = self.path.join(rel);
        let f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&p)
            .unwrap();
        // 書く前に記述子を控える（途中まで書いて落ちたときも、片づけが切り詰められるように）。
        self.files.push((rel.to_owned(), f));
        let (_, f) = self.files.last_mut().expect("just pushed");
        f.write_all(contents).unwrap();
        p
    }

    /// 書いたファイルを、持っておいた記述子で長さ 0 に切り詰める。切り詰められないものがあっても残りを続け、最初の失敗を返す。
    fn cleanup(&mut self) -> Result<(), String> {
        let mut first = None;
        for (rel, f) in &self.files {
            if let Err(e) = f.set_len(0) {
                first.get_or_insert_with(|| format!("cannot truncate {rel}: {e}"));
            }
        }
        self.cleaned = true;
        first.map_or(Ok(()), Err)
    }
}

impl Drop for WorkDir {
    /// 試験が途中で失敗したときだけ、片づけを試みる（ここでは panic しない。失敗は標準エラーに出す。正常の経路は呼び出し側が
    /// [`WorkDir::cleanup`] の結果を確かめる）。
    fn drop(&mut self) {
        if !self.cleaned
            && let Err(e) = self.cleanup()
        {
            eprintln!("cannot clean up {}: {e}", self.path.display());
        }
    }
}

/// [`WorkDir`] を作る。名前が既にあれば通し番号を変えてやり直し、既存のものは使わず・消さない。作るときから mode `0o700`。
fn work_dir(tag: &str) -> WorkDir {
    use std::os::unix::fs::DirBuilderExt;
    let parent = safe_parent();
    for n in 0..1000u32 {
        let d = parent.join(format!(
            "measure-clock-session-{tag}-{}-{n}",
            std::process::id()
        ));
        match std::fs::DirBuilder::new().mode(0o700).create(&d) {
            Ok(()) => {
                return WorkDir {
                    path: d,
                    files: Vec::new(),
                    cleaned: false,
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => panic!("cannot create a work directory: {e}"),
        }
    }
    panic!("no free work directory name");
}

/// 差が 0 の大半と 41 の 9 回になる 100 万回の読み。
fn few_differences() -> Vec<u64> {
    (0..CPU_READINGS as u64)
        .map(|i| (i / 100_000) * 41)
        .collect()
}

/// 差が 1 から 999,999 まで 1 回ずつで、すべて異なる 100 万回の読み（書き出しの 1 行が最も長くなる形の 1 つ）。
fn distinct_differences() -> Vec<u64> {
    (0..CPU_READINGS as u64).map(|i| i * (i + 1) / 2).collect()
}

/// 100 万回の読みから、書き出しの関数が出す 1 行のバイト列を作る。
fn summary_line(readings: &[u64]) -> Vec<u8> {
    let resolution = cpu_resolution(readings).unwrap();
    let config = Config {
        run_id: Id::parse("example-clock-a").unwrap(),
        session_ref: SessionRef::Session(Id::parse(SESSION).unwrap()),
        repo_commit: Some(CommitSha::parse("0000000000000000000000000000000000000000").unwrap()),
    };
    let started = UtcTime::parse("2000-01-01T00:02:10Z").unwrap();
    let ended = UtcTime::parse("2000-01-01T00:02:20Z").unwrap();
    let mut out = Vec::new();
    write_summary_json(&mut out, &config, &started, &ended, CLOCK_CPU, &resolution).unwrap();
    out.push(b'\n');
    out
}

/// 合成の回（`session.json`・`runs/`・`clock/`・`logs/`）を作り、`--clock` つきで検査を流して終了コードと標準出力を返す。
fn verdict(tag: &str, readings: &[u64], probe_after: &str) -> (Option<i32>, String) {
    // 検査は記録を置くディレクトリと記録のファイルを自分と root 以外が書き換えられると止めるので、umask によらず
    // ディレクトリは作るときから `0o700`、ファイルは `0o600`（[`WorkDir::mkdir`]・[`WorkDir::write`]）。
    let mut work = work_dir(tag);
    for sub in ["runs", "clock", "logs"] {
        work.mkdir(sub);
    }
    let session = work.write(
        "session.json",
        format!(
            "{{\"schema_version\":\"1\",\"session\":\"{SESSION}\",\"machine\":\"mac-mini\",\
\"asked_utc\":\"2000-01-01T00:00:00Z\",\"answered_utc\":\"2000-01-01T00:01:00Z\",\
\"started_utc\":\"2000-01-01T00:02:00Z\",\"ended_utc\":\"2000-01-01T00:03:00Z\",\"owner_answer\":1,\
\"run_ids\":[\"example-run-a\"],\"interrupted\":false,\"low_power_mode\":false,\
\"resident_process_stopped\":\"not-stopped\",\"gui_login_state\":\"logged-out\"}}\n"
        )
        .as_bytes(),
    );
    // run_ids の実在の検査は中身を読まない。
    work.write("runs/example-run-a.json", b"{}\n");
    let line = work.write("clock/clock-resolution.json", &summary_line(readings));
    work.write("logs/probe-before.json", PROBE_BEFORE.as_bytes());
    work.write("logs/probe-after.json", probe_after.as_bytes());
    let output = Command::new("bash")
        .arg(repo_root().join("scripts/perf-record-check.sh"))
        .arg("--session")
        .arg(&session)
        .arg("--clock")
        .arg(&line)
        .output()
        .expect("bash and python3 are required");
    // 大きくなりうる時計の 1 行の中身を残さないよう、切り詰めの失敗は試験の失敗にする。
    if let Err(e) = work.cleanup() {
        panic!("cannot clean up the work directory: {e}");
    }
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn the_written_line_is_eligible_in_a_synthetic_session() {
    let (code, stdout) = verdict("eligible", &few_differences(), PROBE_AFTER);
    assert_eq!(code, Some(0), "stdout: {stdout}");
    assert_eq!(stdout, "session: eligible\nclock 1: eligible\n");
}

#[test]
fn the_written_line_is_excluded_when_the_after_probe_ends_before_the_run() {
    let early = PROBE_AFTER.replace("00:02:30Z", "00:02:15Z");
    let (code, stdout) = verdict("early-probe", &few_differences(), &early);
    assert_eq!(code, Some(1), "stdout: {stdout}");
    assert_eq!(
        stdout,
        "session: eligible\nclock 1: excluded: outside-probe-window\n"
    );
}

#[test]
fn the_written_line_with_every_difference_distinct_is_eligible() {
    // run の記録の上限（8 MiB）を超える長さの 1 行でも、書き出しの形に合えば検査は形を見て採る。
    let readings = distinct_differences();
    assert!(summary_line(&readings).len() > 8 * 1024 * 1024);
    let (code, stdout) = verdict("distinct", &readings, PROBE_AFTER);
    assert_eq!(code, Some(0), "stdout: {stdout}");
    assert_eq!(stdout, "session: eligible\nclock 1: eligible\n");
}

#[test]
fn cleanup_truncates_every_written_file_without_touching_names() {
    // 片づけは名前を操作しない（消さず・改名せず）。書いたファイルは名前が残ったまま 0 バイトになる。
    // 控えた記述子で切り詰めることを確かめるため、書いた後に記述子から mode を 0 にする。
    // パスで開き直す片づけはここで書き込みの許可が無く失敗する（名前の改名・上書き・削除はしない）。
    use std::os::unix::fs::PermissionsExt;
    let mut work = work_dir("truncate");
    work.mkdir("logs");
    let small = work.write("logs/a.json", b"written\n");
    let large = work.write("logs/b.json", &vec![b'x'; 1 << 20]);
    for (_, f) in &work.files {
        f.set_permissions(std::fs::Permissions::from_mode(0o000))
            .unwrap();
    }
    for p in [&small, &large] {
        let reopened = std::fs::OpenOptions::new().write(true).open(p);
        assert_eq!(
            reopened.map(|_| ()).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::PermissionDenied),
            "the check needs a user that cannot open a mode 0 file: {}",
            p.display()
        );
    }
    if let Err(e) = work.cleanup() {
        panic!("cannot clean up the work directory: {e}");
    }
    for (_, f) in &work.files {
        assert_eq!(f.metadata().unwrap().len(), 0);
        f.set_permissions(std::fs::Permissions::from_mode(0o600))
            .unwrap();
    }
    for p in [&small, &large] {
        assert_eq!(std::fs::symlink_metadata(p).unwrap().len(), 0);
    }
}
