//! 外部のコマンドを、時間と出力の上限つきで起動して標準出力を集める部品（TASK-2950・Issue #8400 のポインタ）。
//!
//! `gpu` module が probe と機種の確認の起動に使う。`unsafe` も新しい依存も使わない。
//! bin `gpu-resolution` の中だけにあり、**1 回の実行で終わる CLI のプロセスの中だけ**で使う。同じプロセスにほかの子の
//! 回収処理は無い。失敗するとプロセスが終わるので、切り離した読み取りスレッドと開いたままの FD はそこで解放される。
//! Unix だけで子を起動し、Unix 以外では何も起動せず [`RunFailure`] を返す（`/bin/kill`・`ps` に届かない）。
//! 子は独立したプロセスグループで起動し、標準出力の読み取りは別スレッドで行って `recv_timeout` で待つ。
//! 子は `/bin/sh` の包みの下で動く。親が `SIGINT`・`SIGTERM`・`SIGKILL` で終わっても（子のグループには端末の
//! `SIGINT` が届かない）、包みの見張りが標準入力のパイプの EOF で親の死を知り、グループを止める
//! （詳細は `WATCHER_WRAPPER` のコメント）。
//!
//! # 前提
//!
//! 入口で、`/usr/bin/true` を起動して上限つきで回収できることを確かめる。回収が `ECHILD` で失敗する
//! （`SIGCHLD` が無視されて子が自動で回収される）か時間切れなら、子を起動せずに失敗にする。これで
//! 「未回収の子の pid（とグループの ID）は再利用されない」が、以降の全経路の前提になる。
//! 前提は、実行中にこのプロセスの `SIGCHLD` の扱いを変えないことで成り立つ。
//!
//! # 子の終了の待ち
//!
//! 全部の経路が「回収せずに観測 → グループへのシグナル → 回収 → 終了コードで分類」の順を通る。
//! この順を状態機械 [`drive`] に閉じ、観測・シグナル・回収・時刻・待ちを [`Ops`] で注入する（実行では
//! `/bin/ps`・`/bin/kill`・[`unix::reap_bounded`]・`Instant::now`）。グループへのシグナルは回収の前に限る。
//!
//! - 観測が `Z`（終了して未回収）で期限内: グループへ `KILL` を送り（終了コードは見ない）、`ps -A` で
//!   そのグループに `Z` 以外が居ないことを 2 秒を上限に確かめ、確かめられたら回収して分類する。確かめられない・
//!   `ps` の失敗は失敗（止める段へ進む）。期限の判定は `Z` を見た時点に一本化し、後始末で期限を超えても成功のまま（後始末は補助の上限 2 秒が `KILL`・停止の確認・回収の 3 つで、停止と回収に最大約 6 秒。その後の標準出力の受け取りの固定の 2 秒を含めると最大約 8 秒）。
//! - 観測が遷移の途中（`ps` の状態が `?` で始まる。macOS が `exec`・終了の途中の瞬間に出す）: `Running` と同じに待って観測し直す。
//!   期限は同じく効くので、落ち着かなければ期限切れの経路へ進む。
//! - 期限切れ・`Z` を見たときに期限が過ぎていた・観測できない（`ps` の失敗・空・読めない形）: 未回収のまま
//!   `TERM`、猶予、`KILL`、回収（`ps` に依存しない）、失敗。
//!
//! 回収は [`unix::reap_bounded`] の 1 つで、`try_wait` を期限まで繰り返し、超えたら `Child` を切り離したスレッドへ渡して
//! `wait` させ、呼び手は止まらずに返る。ブロックする `wait` を呼び手の経路に残さない。
//! `ps`・`/bin/kill` の起動も時間の上限つきで、観測は `min(2 秒, 残り時間)`、そのほかは 2 秒。
//! 読み取りスレッドは `join` しない（孫が標準出力を持ち続けても詰まらない）。
//! 失敗は落ちた段 [`FailureStage`] と、止める段の後始末で確かめられなかったこと [`CleanupFault`]（あれば）を持つ
//! [`RunFailure`] で、出力の中身・パスは外へ出さない。

use std::path::Path;
use std::time::{Duration, Instant};

/// `TERM` を送ってから `KILL` を送るまでの猶予。
pub(crate) const TERM_GRACE: Duration = Duration::from_secs(1);

/// 子の状態を見る間隔の最長。
pub(crate) const POLL_STEP: Duration = Duration::from_millis(20);

/// `ps`・`/bin/kill`・回収 1 回に許す時間の上限。
pub(crate) const HELPER_TIMEOUT: Duration = Duration::from_secs(2);

/// 失敗した段。固定の種類だけで、出力の中身・パスは含まない。
///
/// 試験の失敗と `Debug` で、どの段で落ちたかを読めるようにするためのもの。成否の判定には使わない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FailureStage {
    /// 期限が計算できない・出力の上限が数にならない（引数の段）。
    Arguments,
    /// 入口の確認（子が回収できること）が通らない。
    Precondition,
    /// 子を起動できない・標準出力を取れない・読み取りスレッドを作れない。
    Spawn,
    /// 期限切れ（観測の前・`Running` の後・`Z` を見たとき）。
    Expired,
    /// 観測できない（`ps` の失敗・空・読めない形）。
    Unobservable,
    /// `Z` を見た後に、グループの停止を確かめられない。
    GroupStop,
    /// グループの停止を確かめた後の回収が上限内に終わらない。
    Reap,
    /// 終了コードが 0 でない（シグナル終了を含む）。
    ExitStatus,
    /// 停止の後に、出力を上限の時間内に受け取れない。
    OutputTimeout,
    /// 出力が上限を超えた。
    OutputLimit,
    /// 出力の読み取りが失敗した。
    OutputRead,
    /// Unix 以外で起動しない。
    #[cfg(not(unix))]
    Unsupported,
}

/// 止める段（[`stop`]）の後始末で確かめられなかったこと。固定の種類だけで、出力の中身・パスは含まない。
///
/// 落ちた段（[`FailureStage`]）は元のまま保ち、これは診断のために添えるだけ。成否の判定には使わない。
/// グループへの `KILL` を送れたときは、直下の子を回収する前に（グループの ID を保ったまま）、グループに `Z` 以外が
/// 居なくなったことを [`HELPER_TIMEOUT`] を上限に確かめ、確かめられなければそれも添える。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CleanupFault {
    /// グループへの `KILL` を送れず、直下の子だけを止めた（グループの子孫が残りうる）。直下の子は回収できた。
    GroupKill,
    /// グループへの `KILL` は送れたが、直下の子を上限内に回収できなかった。
    Reap,
    /// グループへの `KILL` を送れず、直下の子も上限内に回収できなかった。
    GroupKillAndReap,
    /// グループへの `KILL` は送れたが、上限内にグループの停止を確かめられなかった。直下の子は回収できた。
    GroupStop,
    /// グループへの `KILL` は送れたが、上限内にグループの停止を確かめられず、直下の子も回収できなかった。
    GroupStopAndReap,
}

/// 起動・待ち・読み取りの失敗（値を含まない）。落ちた段と、止める段の後始末で確かめられなかったこと（あれば）を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunFailure(pub(crate) FailureStage, pub(crate) Option<CleanupFault>);

/// 待ちの 1 回の前に、期限に達していて子を止める段へ進むべきか（残り 0 を含む）。
pub(crate) fn must_terminate_before_poll(now: Instant, deadline: Instant) -> bool {
    now >= deadline
}

/// `ps -o stat=` が返した子の状態（標準出力の中身だけから決まる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChildState {
    /// 終了して未回収（`Z` で始まる）。
    Zombie,
    /// まだ動いている（`Z` 以外の英大文字で始まる）。
    Running,
    /// 状態が遷移の途中（`?` で始まる。macOS の `ps` は `exec`・終了の途中の瞬間に `?NE` のような値を出す）。
    /// 少し後には `Running` か `Zombie` に落ち着くので、観測し直す。
    Transient,
    /// 空・英大文字でも `?` でも始まらない・非 UTF-8（観測できない）。
    Unreadable,
}

/// `ps -o stat=` の標準出力を [`ChildState`] にする。
///
/// 前後の空白を除いた先頭が英大文字なら、`Z` は `Zombie`、ほかは `Running`。`?` なら `Transient`。それ以外は `Unreadable`。
pub(crate) fn parse_ps_stat(output: &[u8]) -> ChildState {
    let Ok(text) = std::str::from_utf8(output) else {
        return ChildState::Unreadable;
    };
    match text.trim().chars().next() {
        Some('Z') => ChildState::Zombie,
        Some(c) if c.is_ascii_uppercase() => ChildState::Running,
        Some('?') => ChildState::Transient,
        _ => ChildState::Unreadable,
    }
}

/// `ps -A -o pgid=,stat=` の標準出力から、グループ `pgid` の `Z` 以外の process の数を数える。
///
/// 各行は空白で区切った「グループの ID・状態」。読めない行が 1 つでもあれば `None`（数えない）。
/// 呼ぶのはリーダーが未回収のとき（`Z`、または止める段で `KILL` を送った直後の、まだ `Z` になっていない状態）だけで、
/// 対象のグループの行が 1 行も無い出力（空・対象の行が無い）は、グループを見られていないとして `None`
/// （確かめたことにしない）。生きた行だけの出力はグループが見えているので、その数を返す（0 にはならない）。
/// 0 を返すのは `Z` の行（未回収のリーダー）が見えて、ほかに生きた行が無いときだけ。
pub(crate) fn count_live_in_group(output: &[u8], pgid: u32) -> Option<usize> {
    let text = std::str::from_utf8(output).ok()?;
    let mut live = 0;
    let mut zombies = 0;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let mut fields = line.split_whitespace();
        let id: u32 = fields.next()?.parse().ok()?;
        let stat = fields.next()?;
        if id == pgid {
            if stat.starts_with('Z') {
                zombies += 1;
            } else {
                live += 1;
            }
        }
    }
    (zombies > 0 || live > 0).then_some(live)
}

/// 回収のない観測の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Observation {
    /// 終了して未回収。
    Zombie,
    /// まだ動いている。
    Running,
    /// 状態が遷移の途中。観測し直す（期限は `Running` と同じく効く）。
    Transient,
    /// 観測できない（`ps` を流せなかった・結果が空・読めない形）。
    Unobservable,
}

/// グループへ送るシグナル。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    /// `TERM`。
    Term,
    /// `KILL`。
    Kill,
}

/// 待ちの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// 期限内に終了し、グループの停止を確かめて、回収した。`success` は終了コードが 0 か。
    Exited {
        /// 終了コードが 0 か（シグナル終了は偽）。
        success: bool,
    },
    /// 失敗。落ちた段と、止める段の後始末で確かめられなかったこと（止める段を通らなかった・全部確かめられたら `None`）。
    Failed(FailureStage, Option<CleanupFault>),
}

/// [`drive`] が外へ出る操作。実行では実物、試験では差し替える。
pub(crate) trait Ops {
    /// 今の時刻。
    fn now(&mut self) -> Instant;
    /// 子を回収せずに観測する。絶対の期限 `deadline` を超えて時間をかけない（補助の中で期限を作り直さない）。
    fn observe(&mut self, deadline: Instant) -> Observation;
    /// グループへシグナルを送る。送れたら `true`。実行に `limit` を超えて時間をかけない。
    fn signal(&mut self, signal: Signal, limit: Duration) -> bool;
    /// グループへ送れなかったときの代わりに、直下の子を直に止める。
    fn kill_leader(&mut self);
    /// グループに `Z` 以外が何個居るか。数えられなければ `None`。絶対の期限 `deadline` を超えて時間をかけない。
    fn group_live(&mut self, deadline: Instant) -> Option<usize>;
    /// 子を `limit` を上限に回収する。終了コードが 0 なら `Some(true)`、0 でない・シグナル終了は `Some(false)`、
    /// 回収できなかった・上限を超えたら `None`。上限を超えても呼び手は止まらない。
    fn reap(&mut self, limit: Duration) -> Option<bool>;
    /// 標準出力が上限を超えたと分かっているか。読み取りの結果が届いていて上限を超えていれば `true`。待たない。
    fn output_over_limit(&mut self) -> bool;
    /// 待つ。
    fn sleep(&mut self, duration: Duration);
}

/// 止める段。未回収のままグループへ `TERM`、猶予、`KILL`（送れなければ直下の子を直に止める）、グループの停止の確認、回収する。
///
/// 全部の失敗の経路がここを通る。シグナルは必ず回収の前で、最後のシグナルの後の回収は `ps` に依存しない。
/// 落ちた段は `stage` のまま返し、グループへの `KILL` を送れなかった・グループの停止を確かめられなかった・直下の子を回収できなかったことは
/// [`CleanupFault`] として添える（[`stop_cleanup`]）。
pub(crate) fn stop<O: Ops>(ops: &mut O, grace: Duration, stage: FailureStage) -> Outcome {
    Outcome::Failed(stage, stop_cleanup(ops, grace))
}

/// 止める段の本体。`TERM`、猶予、`KILL`（送れなければ直下の子を直に止める）、グループの停止の確認（`KILL` を送れたとき
/// だけ）、回収の順に行い、確かめられなかったことを返す。
///
/// グループの停止は、直下の子を回収する前（未回収の直下の子がグループの ID を保つ間）に [`group_stopped`] で確かめる。
/// 回収の結果は、終了コードによらず回収できたか（`Some`）だけを見る（止めた子の終了コードは失敗の分類に使わない）。
fn stop_cleanup<O: Ops>(ops: &mut O, grace: Duration) -> Option<CleanupFault> {
    if ops.signal(Signal::Term, HELPER_TIMEOUT) {
        ops.sleep(grace);
    }
    let group_killed = ops.signal(Signal::Kill, HELPER_TIMEOUT);
    let group_stopped = if group_killed {
        group_stopped(ops)
    } else {
        ops.kill_leader();
        false
    };
    let reaped = ops.reap(HELPER_TIMEOUT).is_some();
    match (group_killed, group_stopped, reaped) {
        (true, true, true) => None,
        (true, true, false) => Some(CleanupFault::Reap),
        (true, false, true) => Some(CleanupFault::GroupStop),
        (true, false, false) => Some(CleanupFault::GroupStopAndReap),
        (false, _, true) => Some(CleanupFault::GroupKill),
        (false, _, false) => Some(CleanupFault::GroupKillAndReap),
    }
}

/// グループに `Z` 以外が居なくなったことを、[`HELPER_TIMEOUT`] を上限に確かめる。確かめられなければ `false`。
///
/// `ps -A` の行の状態が `?` で始まる（遷移の途中）process は `Z` 以外として数える（居なくなっていない扱い）。
/// ここは `drive` の観測と違い、遷移の途中を「止めた」とは数えず、`Some(n)` の周回で待って数え直す。
/// 落ち着かなければ 2 秒の上限で `false` になる。
fn group_stopped<O: Ops>(ops: &mut O) -> bool {
    let end = ops.now() + HELPER_TIMEOUT;
    loop {
        let now = ops.now();
        if now >= end {
            return false;
        }
        // 補助には絶対の期限（確認の終わり）を渡す。補助の中で期限を作り直させない。
        match ops.group_live(end) {
            Some(0) => {
                // 居なくなったという結果も、確認の期限内に得たものだけを受け入れる（期限を過ぎた結果は確かめたことにしない）。
                return ops.now() < end;
            }
            Some(_) => {
                // 補助の後に時刻を取り直し、期限を過ぎていれば待たずに返る。待ちの長さは取り直した時刻から計算する。
                let now = ops.now();
                if now >= end {
                    return false;
                }
                ops.sleep(POLL_STEP.min(end - now));
            }
            None => return false,
        }
    }
}

/// 子の終了を、回収せずに観測してから、シグナル、回収、分類の順で待つ。
///
/// 観測の間隔は [`POLL_STEP`]、1 回の観測は `min(`[`HELPER_TIMEOUT`]`, 残り時間)`。残り 0 なら流さず期限切れの
/// 経路（[`stop`]）へ進む。補助の実行の後は時刻を取り直し、次の待ちの長さはその値から計算する。
pub(crate) fn drive<O: Ops>(ops: &mut O, deadline: Instant, grace: Duration) -> Outcome {
    loop {
        let now = ops.now();
        if must_terminate_before_poll(now, deadline) {
            return stop(ops, grace, FailureStage::Expired);
        }
        // 補助には絶対の期限（1 回の観測の上限 2 秒と、全体の期限の早い方）を渡す。
        let observation = ops.observe((now + HELPER_TIMEOUT).min(deadline));
        // 観測の結果を分類する前に、全体の期限を確かめ直す。期限を過ぎていれば、結果が何であっても使わず、
        // 期限切れとして止める（期限切れで観測できなかったものを `Unobservable` にしない）。
        let after = ops.now();
        if must_terminate_before_poll(after, deadline) {
            return stop(ops, grace, FailureStage::Expired);
        }
        match observation {
            // `Transient` は `Running` と同じに待って観測し直す。遷移の途中は一瞬で、止める根拠にならない。
            // 落ち着かないまま続いても、期限の判定（ここと次の周回の先頭）で止まる。
            Observation::Running | Observation::Transient => {
                // 標準出力が上限を超えたと分かれば、失敗は確定しているので、期限を待たずに止める。
                if ops.output_over_limit() {
                    return stop(ops, grace, FailureStage::OutputLimit);
                }
                ops.sleep(POLL_STEP.min(deadline - after));
            }
            Observation::Zombie => {
                // リーダーは終わっているので `TERM` の猶予は要らない。回収の前に残った子孫を `KILL` で止める。
                // 終了コードは見ない（未回収のリーダーだけのグループへの送信は環境によって失敗するため）。
                let _ = ops.signal(Signal::Kill, HELPER_TIMEOUT);
                if !group_stopped(ops) {
                    return stop(ops, grace, FailureStage::GroupStop);
                }
                return match ops.reap(HELPER_TIMEOUT) {
                    Some(success) => Outcome::Exited { success },
                    None => Outcome::Failed(FailureStage::Reap, None),
                };
            }
            Observation::Unobservable => return stop(ops, grace, FailureStage::Unobservable),
        }
    }
}

/// 子を起動する包みの中身（試験が、親の停止を介さずに包みだけを起動するために使う）。
#[cfg(all(unix, test))]
pub(crate) use unix::WATCHER_WRAPPER;

#[cfg(unix)]
mod unix {
    use super::{
        ChildState, FailureStage, HELPER_TIMEOUT, Observation, Ops, Outcome, RunFailure, Signal,
        count_live_in_group, drive, parse_ps_stat, stop_cleanup,
    };
    use std::io::Read;
    use std::path::Path;
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    /// [`reap_bounded`] の結果。
    #[derive(Debug)]
    pub(crate) enum Reap {
        /// 回収した。
        Status(ExitStatus),
        /// 回収できない（`ECHILD`。`SIGCHLD` を無視して子が自動で回収された、など）。
        Unreapable,
        /// 期限までに終わらなかった。子を止めて、`Child` は切り離したスレッドへ渡した。
        TimedOut,
    }

    /// 子を `deadline` までに回収する。回収の部品はこの 1 つだけで、ブロックする `wait` を呼び手の経路に残さない。
    ///
    /// `try_wait` を期限まで繰り返し、超えたら子を `kill` してから `Child` を切り離したスレッドへ渡して `wait` させ、
    /// 呼び手は止まらずに返る。
    pub(crate) fn reap_bounded(mut child: Child, deadline: Instant) -> Reap {
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Reap::Status(status),
                Err(_) => return Reap::Unreapable,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(2)),
                Ok(None) => break,
            }
        }
        // 止めてから、切り離したスレッドが回収する。起動できなければ `Child` は捨てる（未回収のまま残りうる）。
        let _ = child.kill();
        let _ = thread::Builder::new().spawn(move || {
            let _ = child.wait();
        });
        Reap::TimedOut
    }

    /// 短い補助のコマンドの結果。
    struct Helper {
        /// 標準出力（`max_bytes` を超えたら `None` ではなく失敗にする）。
        stdout: Vec<u8>,
        /// 終了コード。回収できなかった・シグナル終了は `None`。
        code: Option<i32>,
    }

    /// 短い補助のコマンド（`ps`・`/bin/kill`）を、呼び手が渡した `deadline` の中で流す。
    ///
    /// 標準出力は別スレッドで `max_bytes` まで読み、超えたら失敗。`Some` を返すのは、期限内に終了を観測できたときだけ。
    /// 起動できない・時間切れは `None`（時間切れでは必ず `kill` してから回収を切り離す）。終了の回収は [`reap_bounded`]。
    /// 期限は 1 本だけで、ここで待ち直さない。
    fn run_helper(
        program: &str,
        args: &[&str],
        deadline: Instant,
        max_bytes: usize,
    ) -> Option<Helper> {
        if Instant::now() >= deadline {
            return None;
        }
        // 起動の前に、読み取りの上限を作れることを確かめる（作れないまま子を起動しない）。
        let limit = u64::try_from(max_bytes).ok()?.checked_add(1)?;
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let Some(out) = child.stdout.take() else {
            reap_bounded(child, deadline);
            return None;
        };
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new().spawn(move || {
            let mut bytes = Vec::new();
            let read = out.take(limit).read_to_end(&mut bytes);
            let _ = tx.send(read.map(|_| bytes));
        });
        if spawned.is_err() {
            reap_bounded(child, deadline);
            return None;
        }
        // 標準出力を読み切るまでの待ちは、期限までの残り時間。
        let remaining = deadline.saturating_duration_since(Instant::now());
        let stdout = match rx.recv_timeout(remaining) {
            Ok(Ok(bytes)) if bytes.len() <= max_bytes => bytes,
            _ => {
                reap_bounded(child, deadline);
                return None;
            }
        };
        let code = match reap_bounded(child, deadline) {
            Reap::Status(status) if Instant::now() <= deadline => status.code(),
            Reap::Status(_) | Reap::Unreapable | Reap::TimedOut => return None,
        };
        Some(Helper { stdout, code })
    }

    /// `ps`・`/bin/kill` の標準出力を読む上限（バイト）。`ps -A` の全行が入る大きさ。
    const HELPER_MAX_BYTES: usize = 1 << 20;

    /// 入口の確認。`/usr/bin/true` を起動して上限つきで回収できなければ `false`。
    ///
    /// 回収が `ECHILD` で失敗する（`SIGCHLD` が無視されて子が自動で回収される）か時間切れなら、子を起動してはいけない。
    /// 未回収の子の pid（とグループの ID）が再利用されない、という以降の全経路の前提がここで確かめられる。
    /// 前提は、実行中にこのプロセスの `SIGCHLD` の扱いを変えないこと。
    pub(crate) fn children_are_reapable(deadline: Instant) -> bool {
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        let reap_deadline = now + HELPER_TIMEOUT.min(deadline - now);
        let Ok(child) = Command::new("/usr/bin/true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        let reaped = reap_bounded(child, reap_deadline);
        reaped_in_time(&reaped, Instant::now(), reap_deadline)
    }

    /// 入口の確認の判定。成功で回収でき、回収を見た時刻 `now` が確認の期限 `reap_deadline` を過ぎていないときだけ `true`。
    ///
    /// [`reap_bounded`] は終了を回収すると期限を見ずに返すので、回収の後の時刻を確認の期限と照らす（[`run_helper`] と同じ）。
    /// 確認が遅れて期限の後に回収したときは、全体の期限の中でも時間切れとして扱い、子を起動しない。
    pub(crate) fn reaped_in_time(reaped: &Reap, now: Instant, reap_deadline: Instant) -> bool {
        status_in_time(reaped, now, reap_deadline) == Some(true)
    }

    /// 回収の結果を、回収を見た時刻 `now` と同じ絶対の期限 `deadline` で照らす。期限の中で回収したときだけ
    /// `Some(成功か)`、期限の後の回収・回収できない・時間切れは `None`（呼び手の回収の段の失敗）。
    ///
    /// [`reap_bounded`] は終了を回収すると期限を見ずに返す（呼び手が止められて期限の後に再開しても `Status` になる）ので、
    /// 回収の後の時刻を期限と照らす。`RealOps::reap` と入口の確認（[`reaped_in_time`]）が使う。
    pub(crate) fn status_in_time(reaped: &Reap, now: Instant, deadline: Instant) -> Option<bool> {
        match reaped {
            Reap::Status(status) if now <= deadline => Some(status.success()),
            Reap::Status(_) | Reap::Unreapable | Reap::TimedOut => None,
        }
    }

    /// 標準出力の読み取りの結果（上限より 1 バイト多く読んだか EOF で届く）。
    type ReadResult = std::io::Result<Vec<u8>>;

    /// 実物の操作。子の pid と、未回収の間だけ持つ `Child` と、標準出力の読み取りの結果を受け取るチャネル。
    struct RealOps {
        pid: u32,
        child: Option<Child>,
        output: Option<mpsc::Receiver<ReadResult>>,
        received: Option<ReadResult>,
        max_bytes: usize,
    }

    impl RealOps {
        /// 読み取りの結果を受け取る。[`Ops::output_over_limit`] で先に届いていればそれを、無ければ `limit` を上限に待つ。
        /// 届かなければ `None`。
        fn take_output(&mut self, limit: Duration) -> Option<ReadResult> {
            if let Some(result) = self.received.take() {
                return Some(result);
            }
            self.output.as_ref()?.recv_timeout(limit).ok()
        }
    }

    impl Ops for RealOps {
        fn now(&mut self) -> Instant {
            Instant::now()
        }

        fn observe(&mut self, deadline: Instant) -> Observation {
            let pid = self.pid.to_string();
            let args = ["-o", "stat=", "-p", &pid];
            match run_helper("/bin/ps", &args, deadline, HELPER_MAX_BYTES) {
                Some(helper) if helper.code == Some(0) => match parse_ps_stat(&helper.stdout) {
                    ChildState::Zombie => Observation::Zombie,
                    ChildState::Running => Observation::Running,
                    ChildState::Transient => Observation::Transient,
                    ChildState::Unreadable => Observation::Unobservable,
                },
                Some(_) | None => Observation::Unobservable,
            }
        }

        fn signal(&mut self, signal: Signal, limit: Duration) -> bool {
            let name = match signal {
                Signal::Term => "TERM",
                Signal::Kill => "KILL",
            };
            let target = format!("-{}", self.pid);
            let deadline = Instant::now() + limit;
            run_helper("/bin/kill", &["-s", name, "--", &target], deadline, 4096)
                .is_some_and(|h| h.code == Some(0))
        }

        fn kill_leader(&mut self) {
            if let Some(child) = self.child.as_mut() {
                let _ = child.kill();
            }
        }

        fn group_live(&mut self, deadline: Instant) -> Option<usize> {
            let helper = run_helper(
                "/bin/ps",
                &["-A", "-o", "pgid=,stat="],
                deadline,
                HELPER_MAX_BYTES,
            )?;
            if helper.code != Some(0) {
                return None;
            }
            count_live_in_group(&helper.stdout, self.pid)
        }

        fn reap(&mut self, limit: Duration) -> Option<bool> {
            let child = self.child.take()?;
            let deadline = Instant::now() + limit;
            let reaped = reap_bounded(child, deadline);
            status_in_time(&reaped, Instant::now(), deadline)
        }

        fn output_over_limit(&mut self) -> bool {
            if self.received.is_none()
                && let Some(Ok(result)) = self.output.as_ref().map(mpsc::Receiver::try_recv)
            {
                self.received = Some(result);
            }
            matches!(&self.received, Some(Ok(bytes)) if bytes.len() > self.max_bytes)
        }

        fn sleep(&mut self, duration: Duration) {
            thread::sleep(duration);
        }
    }

    /// 子として起動する `/bin/sh` の包みの中身（親の死を標準入力の EOF で知る見張り）。
    ///
    /// 子は親と別のプロセスグループ（端末の `SIGINT` が届かない）で動くので、親が `SIGINT`・`SIGTERM`・`SIGKILL` で
    /// 終わると、期限の監視も回収も無いまま子のグループが残る。`unsafe` もシグナルのハンドラも置けない
    /// （`unsafe` を書かない・依存を足さない）ので、親が書き込み端を持つパイプを包みの標準入力にして、親が死んで
    /// 書き込み端が閉じたことを、子の側が EOF で知る形にする（親の死に方に依らない）。
    ///
    /// - 引数は `"$@"`（`program args...`）。シェルの文字列に連結せず、そのまま渡す。包みのプロセスがグループの先頭で、
    ///   その標準出力は本来のコマンドと共有する（出力・終了コードは本来のコマンドのもの）。
    /// - 標準入力は fd 3 に写し、見張り（バックグラウンドの subshell）だけが読む。本来のコマンドは標準入力を `/dev/null`、
    ///   fd 3 を閉じて起動する。非対話のシェルのバックグラウンドは標準入力が `/dev/null` になるので、fd 3 への写しが要る。
    /// - 見張りは EOF が来たら、自分のグループへ `TERM`、1 秒の後（`/bin/sleep`。`PATH` から探さない。`/bin/kill` と同じ
    ///   固定のパス）に `KILL` を送る。無視は、見張りを起動する前に包みで `trap ''` にしておき、見張り（subshell）は
    ///   無視を継いで起動する（見張りの初期化を待たずに本来のコマンドを起動しても、無視の前の隙間が無い）。包みは見張りを
    ///   起動した後に既定へ戻してから本来のコマンドを動かす。`TERM` は自分も受けるので無視にして
    ///   おく（`KILL` まで残るため）。`HUP` も無視にする（親が終わってグループが孤立すると、止まったメンバーの居る
    ///   グループには OS が `HUP` と `CONT` を送る。見張りが `HUP` で先に終わると、`HUP` を無視する子孫が残る）。標準出力は `/dev/null` にして、本来の出力のパイプの書き込み端を持たない。
    /// - 本来のコマンドは包みのフォアグラウンドで動かす（非対話のシェルの `&` は `SIGINT`・`SIGQUIT` の無視を継がせるので、
    ///   直に起動したときのシグナルの扱いを変えないように、見張りだけをバックグラウンドにする）。
    /// - 本来のコマンドが終わったら、包みはその終了コードで終わる。見張りは止めない（直下のコマンドが同じグループに
    ///   子孫を残したまま終わり、親がグループへ停止を送る前に中断されても、見張りが EOF でグループを止められるように）。
    ///   見張りは、親が `drive` の成功の経路でグループへ送る `KILL`（リーダーが終わった後に必ず送り、グループに `Z` 以外が
    ///   居ないことを確かめてから回収する）か、期限切れの `stop` の `KILL` で止まる。
    pub(crate) const WATCHER_WRAPPER: &str = r#"pg=$$
exec 3<&0
trap '' TERM HUP
( while read -r _ <&3; do :; done
    /bin/kill -s TERM -- "-$pg"
    /bin/sleep 1
    /bin/kill -s KILL -- "-$pg" ) >/dev/null 2>&1 &
trap - TERM HUP
"$@" </dev/null 3<&-
exit $?"#;

    pub(super) fn run_bounded(
        program: &Path,
        args: &[&str],
        timeout: Duration,
        grace: Duration,
        max_bytes: usize,
    ) -> Result<Vec<u8>, RunFailure> {
        let deadline = Instant::now()
            .checked_add(timeout)
            .ok_or(RunFailure(FailureStage::Arguments, None))?;
        let limit = u64::try_from(max_bytes)
            .ok()
            .and_then(|n| n.checked_add(1))
            .ok_or(RunFailure(FailureStage::Arguments, None))?;
        if !children_are_reapable(deadline) {
            return Err(RunFailure(FailureStage::Precondition, None));
        }
        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", WATCHER_WRAPPER, "sh"])
            .arg(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        // 入口の確認に時間を使ったので、起動の直前にも全体の期限を確かめる。
        if Instant::now() >= deadline {
            return Err(RunFailure(FailureStage::Expired, None));
        }
        let mut child = command
            .spawn()
            .map_err(|_| RunFailure(FailureStage::Spawn, None))?;
        let stdout = child.stdout.take();
        // 親が持つ書き込み端。関数を出るまで（`drive` の停止・回収と出力の受け取りが済むまで）閉じない。
        let _watch_guard = child.stdin.take();
        let mut ops = RealOps {
            pid: child.id(),
            child: Some(child),
            output: None,
            received: None,
            max_bytes,
        };
        let Some(stdout) = stdout else {
            return Err(RunFailure(
                FailureStage::Spawn,
                stop_cleanup(&mut ops, grace),
            ));
        };
        let (tx, rx) = mpsc::channel();
        let spawned = thread::Builder::new().spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout.take(limit).read_to_end(&mut bytes);
            // 受け手が時間切れで去っていたら送れないが、捨ててよい。
            let _ = tx.send(read.map(|_| bytes));
        });
        if spawned.is_err() {
            return Err(RunFailure(
                FailureStage::Spawn,
                stop_cleanup(&mut ops, grace),
            ));
        }
        ops.output = Some(rx);
        // 読み取りは起動直後から動かしたまま、先に終了の観測とグループの停止を行い、その後で出力を受け取る
        // （標準出力を継承した子孫が残っていても、グループへの `KILL` で止まれば読み切れる）。
        // 読み取りが上限を超えたと分かれば、`drive` が期限を待たずに止める（`OutputLimit`）。
        match drive(&mut ops, deadline, grace) {
            Outcome::Exited { success: true } => {
                // 停止の後に出力が受け取れない（グループを抜けた子孫が持ち続けている）・上限を超えていれば失敗。
                // グループの停止を確かめた後なので EOF は直後に来る前提で、上限は残り時間でなく固定の `HELPER_TIMEOUT`
                // （期限を過ぎた後始末のせいで成功が失敗に化けないようにする）。
                match ops.take_output(HELPER_TIMEOUT) {
                    Some(Ok(bytes)) if bytes.len() <= max_bytes => Ok(bytes),
                    Some(Ok(_)) => Err(RunFailure(FailureStage::OutputLimit, None)),
                    Some(Err(_)) => Err(RunFailure(FailureStage::OutputRead, None)),
                    None => Err(RunFailure(FailureStage::OutputTimeout, None)),
                }
            }
            Outcome::Exited { success: false } => {
                // 読み取り側が上限に達していれば、子が `SIGPIPE` などで非ゼロで終わったのは上限を超えたため。
                // 子の停止と回収は `drive` が済ませているので、読み取りの結果が届くのを固定の上限で待って分類だけを変える。
                match ops.take_output(HELPER_TIMEOUT) {
                    Some(Ok(bytes)) if bytes.len() > max_bytes => {
                        Err(RunFailure(FailureStage::OutputLimit, None))
                    }
                    _ => Err(RunFailure(FailureStage::ExitStatus, None)),
                }
            }
            Outcome::Failed(stage, cleanup) => Err(RunFailure(stage, cleanup)),
        }
    }
}

#[cfg(unix)]
#[cfg(test)]
pub(crate) use unix::{Reap, children_are_reapable, reap_bounded, reaped_in_time, status_in_time};

/// `program args...` を独立したプロセスグループで起動し、標準出力を返す。
///
/// 入口で子が回収できることを確かめ（できなければ起動しない）、起動から終了までが `timeout` の中に収まり、
/// 標準出力が `max_bytes` 以下で、グループの停止を確かめられて、終了コードが 0 のときだけ `Ok`。
/// 標準入力・標準エラーは捨てる。待ちの順は [`drive`] に従う。Unix 以外では何も起動せず失敗にする。
#[cfg(unix)]
pub(crate) fn run_bounded(
    program: &Path,
    args: &[&str],
    timeout: Duration,
    grace: Duration,
    max_bytes: usize,
) -> Result<Vec<u8>, RunFailure> {
    unix::run_bounded(program, args, timeout, grace, max_bytes)
}

/// Unix 以外では何も起動せず、明示の失敗を返す。
#[cfg(not(unix))]
pub(crate) fn run_bounded(
    _program: &Path,
    _args: &[&str],
    _timeout: Duration,
    _grace: Duration,
    _max_bytes: usize,
) -> Result<Vec<u8>, RunFailure> {
    Err(RunFailure(FailureStage::Unsupported, None))
}
