//! CPU の時計の分解能の 1 行を、合成の回の中で `scripts/perf-record-check.sh --session ... --clock` に通す試験
//! （TASK-2950・Issue #8489 のポインタ）。device に触れない。
//!
//! 1 行は bin と同じ書き出しの関数 `write_summary_json` で作り（読みは 100 万回分）、回の記録・probe の記録は
//! 明らかなダミーの値で作業ディレクトリに置く。bash と python3 が無い環境では失敗にする（飛ばさない）。
//! 作業ディレクトリは一時ディレクトリの実パスの下に、既存の名前を避けて自分で新しく作る。作る前に、親とその祖先がすべて
//! 自分と root 以外に名前を差し替えられない場所であること（持ち主が自分か root、group・other の書き込みのビットが無いか
//! sticky、macOS では拡張の ACL が無い）を、bin の試験の一時ディレクトリ（`test_dir`）と同じ規則でルートから順に確かめ、
//! 満たさなければ失敗にする。これで、作ったディレクトリやその祖先を他人が改名して別のものを置くことはできない。作業
//! ディレクトリは、中に作った名前と `dev`・`ino` を控えておき、検査を流した後にその名前だけを作った順の逆に 1 つずつ消す
//! （再帰に消さない。python3 で作業ディレクトリの記述子に相対に開いて照らしてから消すので、途中のディレクトリが差し替えられても
//! 外は消さない。既に無いものは消えたものとし、消せないものがあっても残りを続ける。片づけの失敗は試験の失敗にする。試験が途中で
//! 失敗したときも、落ちるときに同じ片づけを試みる）。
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

/// 片づけの本体（`python3 -I -c` で流す）。引数は親のパス・作業ディレクトリの名前・その `dev`・`ino`。標準入力の各行は
/// 作った順の逆の `種類（d か f）\tdev\tino\t相対のパス`。
///
/// 親を開き、作業ディレクトリと途中のディレクトリを `O_NOFOLLOW|O_DIRECTORY` で記述子に相対に開いて、作ったときに控えた
/// `dev`・`ino` と照らす。最後の要素も `lstat` で照らしてから、その記述子に相対に `unlink`・`rmdir` で消す。途中の要素が
/// リンクや別のディレクトリに差し替えられても、パスをたどり直さないので作業ディレクトリの外は消さない。既に無いものは
/// 消えたものとして扱い、照らしの食い違いや失敗は残りを続けたうえで最初の 1 つを標準エラーに出して終了コード 1 にする。
const CLEANUP_PY: &str = r#"
import os, sys
D = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | getattr(os, "O_CLOEXEC", 0)
parent, name = sys.argv[1], sys.argv[2]
root = (int(sys.argv[3]), int(sys.argv[4]))
entries = [l.split("\t", 3) for l in sys.stdin.read().splitlines()]
ids = {rel: (int(dev), int(ino)) for _, dev, ino, rel in entries}
first = []
def note(msg):
    if not first:
        first.append(msg)
def ident(st):
    return (st.st_dev, st.st_ino)
pfd = os.open(parent, D)
try:
    wfd = os.open(name, D, dir_fd=pfd)
except FileNotFoundError:
    sys.exit(0)
if ident(os.fstat(wfd)) != root:
    sys.exit("the work directory was replaced")
for kind, _, _, rel in entries:
    parts = rel.split("/")
    dfd, opened = wfd, []
    try:
        for i, comp in enumerate(parts[:-1]):
            dfd = os.open(comp, D, dir_fd=dfd)
            opened.append(dfd)
            if ident(os.fstat(dfd)) != ids.get("/".join(parts[: i + 1])):
                raise OSError("a directory on the way was replaced: " + rel)
        st = os.stat(parts[-1], dir_fd=dfd, follow_symlinks=False)
        if ident(st) != ids[rel]:
            raise OSError("an entry was replaced: " + rel)
        if kind == "d":
            os.rmdir(parts[-1], dir_fd=dfd)
        else:
            os.unlink(parts[-1], dir_fd=dfd)
    except FileNotFoundError:
        pass
    except OSError as e:
        note(str(e))
    finally:
        for fd in opened:
            os.close(fd)
if not first:
    try:
        os.rmdir(name, dir_fd=pfd)
    except FileNotFoundError:
        pass
    except OSError as e:
        note(str(e))
if first:
    sys.exit(first[0])
"#;

/// 試験ごとの空の作業ディレクトリ（[`safe_parent`] の下）と、その中に作った名前の控え。
///
/// 片づけは再帰に消さず、控えた名前だけを作った順の逆に [`CLEANUP_PY`] で消す（作業ディレクトリの記述子に相対に、作ったときの
/// `dev`・`ino` と照らしてから消す）。消す間に同じ uid の別のプロセスが途中のディレクトリを差し替えても、作業ディレクトリの
/// 外は消さず、知らない中身を再帰に消すこともない。
struct WorkDir {
    path: PathBuf,
    /// 作業ディレクトリの `(dev, ino)`。
    id: (u64, u64),
    /// 作った順の (作業ディレクトリからの相対のパス, ディレクトリか, `(dev, ino)`)。
    made: Vec<(String, bool, (u64, u64))>,
    cleaned: bool,
}

/// パスの `(dev, ino)`（リンクをたどらない）。
fn ident(p: &Path) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(p).unwrap();
    (meta.dev(), meta.ino())
}

impl WorkDir {
    /// 作業ディレクトリの直下などに、mode `0o700` のディレクトリを新しく作って控える。
    fn mkdir(&mut self, rel: &str) {
        use std::os::unix::fs::DirBuilderExt;
        let p = self.path.join(rel);
        std::fs::DirBuilder::new().mode(0o700).create(&p).unwrap();
        self.made.push((rel.to_owned(), true, ident(&p)));
    }

    /// mode `0o600` のファイルを新しく作って（既にある名前は使わない）中身を書き、控える。検査は記録のファイルを自分と
    /// root 以外が書き換えられると止めるので、作った後に権限を変えない。
    fn write(&mut self, rel: &str, contents: &[u8]) -> PathBuf {
        use std::io::Write;
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let p = self.path.join(rel);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&p)
            .unwrap();
        let meta = f.metadata().unwrap();
        self.made
            .push((rel.to_owned(), false, (meta.dev(), meta.ino())));
        f.write_all(contents).unwrap();
        p
    }

    /// 控えた名前を作った順の逆に消し、最後に作業ディレクトリを消す（[`CLEANUP_PY`]）。消せないものがあっても残りを
    /// 続け、最初の失敗を返す。
    fn cleanup(&mut self) -> Result<(), String> {
        use std::io::Write;
        let parent = self.path.parent().expect("the work directory has a parent");
        let name = self
            .path
            .file_name()
            .expect("the work directory has a name");
        let mut input = String::new();
        for (rel, is_dir, (dev, ino)) in self.made.iter().rev() {
            let kind = if *is_dir { 'd' } else { 'f' };
            input.push_str(&format!("{kind}\t{dev}\t{ino}\t{rel}\n"));
        }
        let mut child = Command::new("python3")
            .args(["-I", "-c", CLEANUP_PY])
            .arg(parent)
            .arg(name)
            .arg(self.id.0.to_string())
            .arg(self.id.1.to_string())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run python3: {e}"))?;
        let written = child
            .stdin
            .take()
            .expect("stdin is piped")
            .write_all(input.as_bytes());
        let out = child
            .wait_with_output()
            .map_err(|e| format!("cannot wait for python3: {e}"))?;
        written.map_err(|e| format!("cannot pass the entries: {e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
        }
        self.made.clear();
        self.cleaned = true;
        Ok(())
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
                let id = ident(&d);
                return WorkDir {
                    path: d,
                    id,
                    made: Vec::new(),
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
    // 大きくなりうる時計の 1 行を残さないよう、片づけの失敗は試験の失敗にする。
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
