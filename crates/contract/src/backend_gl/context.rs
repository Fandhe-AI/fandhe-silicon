//! GL の context を 1 つずつの利用に並べる（TASK-2607 のポインタ）。
//!
//! 同じ context を使う側は、`SharedContext::enter` で順番を取ってから GL を呼ぶ。待つ時間には上限があり、
//! 順番を取れなければ、context を current にせず、GL も呼ばない。

#![forbid(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the turn handover to waiting threads is called only by blocking waits"
    )
)]

use std::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

#[cfg(feature = "sync-request")]
use fandhe_silicon_core::diagnostic_message::LogKind;

use super::debug::Registration;
use super::gl::Current;

/// 順番を待つ時間の上限。WGL の context は 1 秒、EGL の context は 6 秒。
const WAIT_LIMIT: Duration = Duration::from_secs(if cfg!(target_os = "windows") { 1 } else { 6 });

/// 順番か印を得られなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum EnterError {
    /// 上限まで待っても順番が来なかった。中は上限。印を作る口は呼んでいない。
    TimedOut(Duration),
    /// 順番は来たが、口が印を作れなかった。中は口が返した理由。
    NoMark(String),
}

impl fmt::Display for EnterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TimedOut(limit) => {
                write!(f, "timed out after {limit:?} waiting for the GL context")
            }
            Self::NoMark(reason) => f.write_str(reason),
        }
    }
}

/// 順番を待っているスレッドに先を譲る時間の上限。
const GIVE_WAY_LIMIT: Duration = Duration::from_millis(10);

/// GL を呼べる印を作る口。context を持つ側が実装する。
///
/// 取った順番（`Held`）を作れるのはこのファイルだけなので、順番を取らずには呼べない。印は、順番を次へ渡す前に落ちる。
pub(super) trait MarkSource: Send + Sync {
    /// context をこのスレッドで current にして印を作る。
    ///
    /// 失敗は理由の文字列で、端末やドライバーを特定できる値を載せない。
    fn mark(&self, turn: &Held<'_>) -> Result<Current<'_>, String>;

    /// 印を落とすときに、context を current から外せなかったことがあるか。あれば、以後の `mark` は失敗する。
    ///
    /// 印を持つスレッドからは呼ばない（印は、実装の錠を持ちうる）。
    fn release_failed(&self) -> bool;
}

/// context 1 つと、それを使う順番。1 つの context には、この値を 1 つだけ作る。
pub(super) struct SharedContext {
    source: Arc<dyn MarkSource>,
    turn: Turn,
    limit: Duration,
    give_way: Duration,
    /// `let_waiting_threads_go_first` を呼ばれた回数。
    #[cfg(test)]
    gave_way: std::sync::atomic::AtomicUsize,
    out_of_memory: AtomicBool,
    /// この context で device を開けたことがあるか。
    opened: AtomicBool,
    kept_errors: Mutex<Vec<u32>>,
    external: bool,
    /// debug のメッセージの受け取りの登録。登録した context だけが持つ。
    debug: Option<Registration>,
}

impl SharedContext {
    /// 基盤が作った context の値を作る。待つ時間の上限は `WAIT_LIMIT`。
    pub(super) fn new(source: Arc<dyn MarkSource>) -> Self {
        Self {
            source,
            turn: Turn::default(),
            limit: WAIT_LIMIT,
            give_way: GIVE_WAY_LIMIT,
            #[cfg(test)]
            gave_way: std::sync::atomic::AtomicUsize::new(0),
            out_of_memory: AtomicBool::new(false),
            opened: AtomicBool::new(false),
            kept_errors: Mutex::default(),
            external: false,
            debug: None,
        }
    }

    /// この context に登録した受け取りを控える。落とすときに解除する。
    pub(super) fn set_debug_registration(&mut self, registration: Registration) {
        self.debug = Some(registration);
    }

    /// 控えている登録。
    #[cfg(test)]
    pub(super) fn debug_registration(&self) -> Option<&Registration> {
        self.debug.as_ref()
    }

    /// この context の debug のメッセージを取り出して空にする。登録が無ければ空。
    #[cfg(feature = "sync-request")]
    pub(super) fn take_debug_messages(&self) -> Vec<(LogKind, String)> {
        self.debug
            .as_ref()
            .map(Registration::take)
            .unwrap_or_default()
    }

    /// 利用者が作った context の値にする。
    #[cfg(test)]
    pub(super) fn made_by_user(mut self) -> Self {
        self.external = true;
        self
    }

    /// 利用者が作った context か。
    pub(super) fn is_external(&self) -> bool {
        self.external
    }

    /// 待つ時間の上限を替える。
    #[cfg(test)]
    pub(super) fn with_limit(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    /// 先を譲る時間の上限を替える。
    #[cfg(test)]
    pub(super) fn with_give_way(mut self, give_way: Duration) -> Self {
        self.give_way = give_way;
        self
    }

    /// 先を譲る口を呼ばれた回数。
    #[cfg(test)]
    pub(super) fn gave_way(&self) -> usize {
        self.gave_way.load(Ordering::Relaxed)
    }

    /// context を current から外せなかったことがあるか。順番を持たないスレッドが呼ぶ。
    pub(super) fn release_failed(&self) -> bool {
        self.source.release_failed()
    }

    /// `try_enter` と同じで、失敗の理由を文字列で返す。
    pub(super) fn enter(&self) -> Result<Entered<'_>, String> {
        self.try_enter().map_err(|error| error.to_string())
    }

    /// 順番を取り、context を current にする。返す値が在る間だけ GL を呼べる。
    ///
    /// - 前提: 同じスレッドで重ねて呼ばない。重ねると、内側の呼び出しは上限まで待って失敗する。
    /// - エラー: 上限まで待っても順番が来なければ、口を呼ばずに `TimedOut`。口の失敗は `NoMark` で、順番は放す。
    pub(super) fn try_enter(&self) -> Result<Entered<'_>, EnterError> {
        self.enter_within(self.limit)
    }

    /// `try_enter` と同じで、順番を待たない。空いていなければ、すぐ `TimedOut`。
    pub(super) fn try_enter_now(&self) -> Result<Entered<'_>, EnterError> {
        self.enter_within(Duration::ZERO)
    }

    fn enter_within(&self, limit: Duration) -> Result<Entered<'_>, EnterError> {
        let turn = self.turn.take(limit).ok_or(EnterError::TimedOut(limit))?;
        let gl = self.source.mark(&turn).map_err(EnterError::NoMark)?;
        Ok(Entered { gl, _turn: turn })
    }

    /// 順番を待っているスレッドがあれば、そのうちの 1 つが順番を取るまで待つ。順番は取らない。
    ///
    /// 順番は先着順ではないので、放した直後に取り直す側は、取り直す前にこれを呼ぶ。呼ぶスレッドは順番を持たないこと。
    /// 待っているスレッドが無いときと、順番がもう取られているときは、すぐ返る。待つのは長くても `GIVE_WAY_LIMIT` で、
    /// 誰も取れなくても返る。
    pub(super) fn let_waiting_threads_go_first(&self) {
        #[cfg(test)]
        self.gave_way.fetch_add(1, Ordering::Relaxed);
        self.turn.let_one_go_first(self.give_way);
    }

    /// 順番を待っているスレッドの数。
    #[cfg(test)]
    pub(super) fn waiting_threads(&self) -> usize {
        self.turn.lock().waiting
    }

    /// この context でメモリ不足を見たことを控える。取り消せない。
    pub(super) fn set_out_of_memory(&self) {
        self.out_of_memory.store(true, Ordering::Relaxed);
    }

    /// メモリ不足を控えたか。順番を取っている間に読めば、前に順番を取った側の控えが見える。
    pub(super) fn is_out_of_memory(&self) -> bool {
        self.out_of_memory.load(Ordering::Relaxed)
    }

    /// この context で device を開けたことを控える。取り消せない。
    pub(super) fn set_opened(&self) {
        self.opened.store(true, Ordering::Relaxed);
    }

    /// device を開けたことがあるか。順番を取っている間に読めば、前に順番を取った側の控えが見える。
    pub(super) fn has_opened(&self) -> bool {
        self.opened.load(Ordering::Relaxed)
    }

    /// 読んだ GL のエラーのうち、その操作の失敗にしなかったものを、`take_kept_errors` が取り出すまで取っておく。
    ///
    /// GL のエラーは context に溜まるので、device ではなくここに置く。読んだ順で、同じ番号は 1 つにする。
    pub(super) fn keep_errors(&self, codes: &[u32]) {
        let mut kept = self.lock_kept();
        for code in codes {
            if !kept.contains(code) {
                kept.push(*code);
            }
        }
    }

    /// 取っておいたエラーを読んだ順に取り出し、空にする。
    pub(super) fn take_kept_errors(&self) -> Vec<u32> {
        std::mem::take(&mut *self.lock_kept())
    }

    fn lock_kept(&self) -> MutexGuard<'_, Vec<u32>> {
        self.kept_errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for SharedContext {
    /// debug の受け取りを登録した context だけ、解除を試みる。
    ///
    /// 先に登録表から外すので、解除の成否に依らず、この後に届くメッセージは捨てる。順番を待たず、context を current に
    /// できなければ解除を飛ばす。current にしたときは、呼んだスレッドの current の context を置き換えて戻さない。
    fn drop(&mut self) {
        let Some(registration) = self.debug.take() else {
            return;
        };
        drop(registration);
        if let Ok(gl) = self.try_enter_now() {
            // 登録できた context は、解除の関数を持つ。
            let _ = gl.set_debug_callback(None);
        }
    }
}

/// 順番を取っている間の印。落とすと、印を落としてから順番を次へ渡す。
pub(super) struct Entered<'c> {
    // 欄は宣言の順に落ちる。
    gl: Current<'c>,
    _turn: Held<'c>,
}

impl<'c> Deref for Entered<'c> {
    type Target = Current<'c>;

    fn deref(&self) -> &Current<'c> {
        &self.gl
    }
}

/// 時間を区切って待てる排他。
///
/// 錠は、状態の読み書きの間だけ取り、中で呼び手のコードを走らせない。毒は無視する。
#[derive(Default)]
struct Turn {
    state: Mutex<TurnState>,
    freed: Condvar,
    /// 待っていたスレッドが `take` を抜けたことを知らせる。`freed` の `notify_one` を横取りしないよう、分ける。
    left: Condvar,
}

/// 順番の状態。
#[derive(Default)]
struct TurnState {
    /// 使用中か。
    taken: bool,
    /// `take` の中に居るスレッドの数。
    waiting: usize,
    /// 順番が取られた回数。一回りしてもよい。
    taken_times: u64,
}

impl Turn {
    /// `limit` まで待って順番を取る。取れなければ `None`。
    fn take(&self, limit: Duration) -> Option<Held<'_>> {
        let mut state = self.lock();
        state.waiting += 1;
        let (mut state, _) = self
            .freed
            .wait_timeout_while(state, limit, |state| state.taken)
            .unwrap_or_else(PoisonError::into_inner);
        // 時間切れでも減らす。ここまでの間に呼び手のコードは走らない。
        state.waiting -= 1;
        self.left.notify_all();
        if state.taken {
            return None;
        }
        state.taken = true;
        state.taken_times = state.taken_times.wrapping_add(1);
        Some(Held(self))
    }

    /// 順番が空いていて `take` の中にスレッドがあれば、どれかが順番を取るか、どれも居なくなるまで、`limit` まで待つ。
    ///
    /// 順番を放してから呼ぶまでの間に取られていることがあるので、`taken` も見る。呼ぶスレッドは順番を持たないので、
    /// 取っているのは別のスレッド。
    fn let_one_go_first(&self, limit: Duration) {
        let state = self.lock();
        let before = state.taken_times;
        drop(
            self.left
                .wait_timeout_while(state, limit, |state| {
                    !state.taken && state.waiting > 0 && state.taken_times == before
                })
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    fn lock(&self) -> MutexGuard<'_, TurnState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 取っている順番。落とすと次へ渡す。panic で落ちるときも同じ。
pub(super) struct Held<'t>(&'t Turn);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.lock().taken = false;
        self.0.freed.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use super::super::gl::{HoldsCurrent, StringName};
    use super::super::simulation::{SimulatedMarks, Simulation};
    use super::super::values::SAMPLE;
    use super::*;

    /// 順番が来ないことを見る試験の上限。
    const SHORT: Duration = Duration::from_millis(20);
    /// 順番が来ることを見る試験の上限。混んだ端末でも届かない長さ。
    const LONG: Duration = Duration::from_secs(60);

    fn simulated() -> Arc<SimulatedMarks> {
        Arc::new(SimulatedMarks {
            simulation: Simulation::new(),
            values: SAMPLE.gl,
        })
    }

    fn context(source: &Arc<SimulatedMarks>, limit: Duration) -> SharedContext {
        SharedContext::new(Arc::clone(source) as Arc<dyn MarkSource>).with_limit(limit)
    }

    #[test]
    fn a_released_turn_goes_to_the_waiting_thread_first() {
        let source = simulated();
        let context = context(&source, LONG).with_give_way(LONG);
        let order = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            let held = context.enter().unwrap();
            scope.spawn(|| {
                let _gl = context.enter().unwrap();
                order.lock().unwrap().push("waiting");
            });
            while context.waiting_threads() == 0 {
                std::thread::yield_now();
            }
            drop(held);
            context.let_waiting_threads_go_first();
            let _gl = context.enter().unwrap();
            order.lock().unwrap().push("releaser");
        });
        assert_eq!(order.into_inner().unwrap(), ["waiting", "releaser"]);
    }

    #[test]
    fn a_taken_turn_is_not_waited_for_when_asked_not_to() {
        let source = simulated();
        let context = context(&source, SHORT);
        assert!(context.try_enter_now().is_ok());
        let held = context.enter().unwrap();
        // 上限は `SHORT` でなく 0。
        assert_eq!(
            context.try_enter_now().err(),
            Some(EnterError::TimedOut(Duration::ZERO))
        );
        drop(held);
        assert!(context.try_enter_now().is_ok());
    }

    #[test]
    fn giving_way_returns_at_once_when_nobody_waits() {
        assert_eq!(
            SharedContext::new(simulated() as Arc<dyn MarkSource>).give_way,
            Duration::from_millis(10)
        );
        let source = simulated();
        let context = context(&source, LONG).with_give_way(LONG);
        let start = Instant::now();
        context.let_waiting_threads_go_first();
        assert!(start.elapsed() < LONG);
    }

    /// 順番を持ったまま、`go` の合図を待つ待ち手を 2 つ作る。合図の送り手が落ちれば、合図が無くても抜ける。
    fn two_waiting<'scope>(
        scope: &'scope std::thread::Scope<'scope, '_>,
        context: &'scope SharedContext,
    ) -> std::sync::mpsc::Sender<()> {
        let (go, gate) = std::sync::mpsc::channel::<()>();
        let gate = Arc::new(Mutex::new(gate));
        for _ in 0..2 {
            let gate = Arc::clone(&gate);
            scope.spawn(move || {
                let _gl = context.enter().unwrap();
                let _ = gate.lock().unwrap().recv();
            });
        }
        while context.waiting_threads() < 2 {
            std::thread::yield_now();
        }
        go
    }

    #[test]
    fn giving_way_ends_when_one_of_the_waiting_threads_has_the_turn() {
        let source = simulated();
        let context = context(&source, LONG).with_give_way(LONG);
        std::thread::scope(|scope| {
            let held = context.enter().unwrap();
            let go = two_waiting(scope, &context);
            drop(held);
            let start = Instant::now();
            context.let_waiting_threads_go_first();
            // 1 つが順番を持ったまま、もう 1 つは待っている。
            assert!(start.elapsed() < LONG);
            assert_eq!(context.waiting_threads(), 1);
            go.send(()).unwrap();
            go.send(()).unwrap();
        });
        assert_eq!(context.waiting_threads(), 0);
    }

    #[test]
    fn giving_way_returns_at_once_when_a_waiting_thread_already_has_the_turn() {
        let source = simulated();
        let context = context(&source, LONG).with_give_way(LONG);
        std::thread::scope(|scope| {
            let held = context.enter().unwrap();
            let go = two_waiting(scope, &context);
            drop(held);
            // 譲る口を呼ぶ前に、1 つが順番を取り終えるまで待つ。
            while context.waiting_threads() > 1 {
                std::thread::yield_now();
            }
            let start = Instant::now();
            context.let_waiting_threads_go_first();
            assert!(start.elapsed() < LONG);
            drop(go);
        });
    }

    #[test]
    fn giving_way_is_bounded_when_no_waiting_thread_takes_the_turn() {
        let source = simulated();
        let context = context(&source, LONG).with_give_way(SHORT);
        // 順番は空いていて、待ち手は数にだけ在る。
        context.turn.lock().waiting = 1;
        let start = Instant::now();
        context.let_waiting_threads_go_first();
        assert!(start.elapsed() >= SHORT);
    }

    #[test]
    fn a_thread_that_stops_waiting_is_no_longer_counted() {
        let source = simulated();
        let context = context(&source, SHORT);
        let held = context.enter().unwrap();
        // 時間切れ。
        std::thread::scope(|scope| {
            scope.spawn(|| assert!(context.enter().is_err()));
        });
        assert_eq!(context.waiting_threads(), 0);
        drop(held);
        // 順番を持っている間の panic。
        let unwound = catch_unwind(AssertUnwindSafe(|| {
            let _gl = context.enter().unwrap();
            panic!("panic while holding the turn");
        }));
        assert!(unwound.is_err());
        assert_eq!(context.waiting_threads(), 0);
        assert!(context.enter().is_ok());
    }

    #[test]
    fn a_turn_that_never_comes_makes_no_call() {
        let source = simulated();
        let context = context(&source, SHORT);
        let outer = context.enter().unwrap();
        // 別のスレッドからも、持っているスレッドからも、上限まで待って失敗する。
        let ((other, own), calls) = source.simulation.during(|| {
            let other = std::thread::scope(|scope| {
                let waiting = scope.spawn(|| {
                    let start = Instant::now();
                    (context.enter().err(), start.elapsed())
                });
                waiting.join().unwrap()
            });
            let start = Instant::now();
            (other, (context.enter().err(), start.elapsed()))
        });
        for (error, waited) in [other, own] {
            let expected = "timed out after 20ms waiting for the GL context";
            assert_eq!(error.as_deref(), Some(expected));
            assert!(waited >= SHORT, "{waited:?}");
        }
        assert_eq!(calls, []);

        drop(outer);
        assert!(context.enter().is_ok());
    }

    #[test]
    fn a_turn_that_never_comes_and_a_missing_mark_are_told_apart() {
        struct Broken;
        impl MarkSource for Broken {
            fn release_failed(&self) -> bool {
                false
            }

            fn mark(&self, _: &Held<'_>) -> Result<Current<'_>, String> {
                Err("no mark".to_owned())
            }
        }
        let broken = SharedContext::new(Arc::new(Broken)).with_limit(SHORT);
        let missing = EnterError::NoMark("no mark".to_owned());
        assert_eq!(broken.try_enter().err(), Some(missing));

        let context = context(&simulated(), SHORT);
        let _outer = context.try_enter().ok().unwrap();
        let timed_out = EnterError::TimedOut(SHORT);
        assert_eq!(context.try_enter().err(), Some(timed_out));
    }

    #[test]
    fn kept_errors_stay_in_order_until_they_are_taken_once() {
        let source = simulated();
        let context = context(&source, SHORT);
        let ((), calls) = source.simulation.during(|| {
            context.keep_errors(&[0x0502, 0x0500]);
            context.keep_errors(&[]);
            context.keep_errors(&[0x0500, 0x0501, 0x0502]);
            assert_eq!(context.take_kept_errors(), [0x0502, 0x0500, 0x0501]);
            assert_eq!(context.take_kept_errors(), []);
            context.keep_errors(&[0x0500]);
            assert_eq!(context.take_kept_errors(), [0x0500]);
        });
        assert_eq!(calls, []);
    }

    #[test]
    fn a_waiting_thread_takes_the_turn_when_it_is_released() {
        let source = simulated();
        let context = context(&source, LONG);
        let outer = context.enter().unwrap();
        let ready = Barrier::new(2);
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                ready.wait();
                let start = Instant::now();
                let entered = context
                    .enter()
                    .map(|gl| gl.string(StringName::Vendor).is_some());
                (entered, start.elapsed())
            });
            ready.wait();
            // 相手が待ちに入ってから放すように、少し眠る。
            std::thread::sleep(SHORT);
            drop(outer);
            let (entered, waited) = waiting.join().unwrap();
            assert_eq!(entered, Ok(true));
            // 放したときに起こされなければ、上限まで寝てから順番を取る。
            assert!(waited < LONG, "{waited:?}");
        });
    }

    #[test]
    fn only_one_thread_is_inside_at_a_time() {
        let source = simulated();
        let context = context(&source, LONG);
        let inside = AtomicUsize::new(0);
        let start = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        let gl = context.enter().unwrap();
                        assert_eq!(inside.fetch_add(1, Ordering::SeqCst), 0);
                        std::thread::yield_now();
                        inside.fetch_sub(1, Ordering::SeqCst);
                        drop(gl);
                    }
                });
            }
        });
        // 放したときに起こされなければ、待つ側は上限まで寝ている。
        assert!(start.elapsed() < LONG);
    }

    #[test]
    fn a_failed_mark_and_a_panic_release_the_turn() {
        struct Broken;
        impl MarkSource for Broken {
            fn release_failed(&self) -> bool {
                false
            }

            fn mark(&self, _: &Held<'_>) -> Result<Current<'_>, String> {
                Err("no mark".to_owned())
            }
        }
        let broken = SharedContext::new(Arc::new(Broken)).with_limit(SHORT);
        for _ in 0..2 {
            assert_eq!(broken.enter().err().as_deref(), Some("no mark"));
        }

        let source = simulated();
        let context = context(&source, SHORT);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _gl = context.enter().unwrap();
            panic!("while the turn is held");
        }));
        assert!(result.is_err());
        assert!(context.enter().is_ok());
    }

    #[test]
    fn the_mark_is_dropped_before_the_turn_is_released() {
        /// 落ちるときに、順番が取られたままかを記録する。
        struct Watch<'a>(&'a Watched);
        impl HoldsCurrent for Watch<'_> {}
        impl Drop for Watch<'_> {
            fn drop(&mut self) {
                let context = self.0.context.lock().unwrap().upgrade().unwrap();
                let held = context.turn.take(Duration::ZERO).is_none();
                self.0.held.lock().unwrap().push(held);
            }
        }
        struct Watched {
            simulation: Simulation,
            context: Mutex<std::sync::Weak<SharedContext>>,
            held: Mutex<Vec<bool>>,
        }
        impl MarkSource for Watched {
            fn release_failed(&self) -> bool {
                false
            }

            fn mark(&self, _: &Held<'_>) -> Result<Current<'_>, String> {
                let watch = Box::new(Watch(self));
                Ok(Current::simulated(&self.simulation, &SAMPLE.gl, watch))
            }
        }
        let source = Arc::new(Watched {
            simulation: Simulation::new(),
            context: Mutex::default(),
            held: Mutex::default(),
        });
        let context = Arc::new(SharedContext::new(
            Arc::clone(&source) as Arc<dyn MarkSource>
        ));
        *source.context.lock().unwrap() = Arc::downgrade(&context);
        drop(context.enter().unwrap());
        assert_eq!(*source.held.lock().unwrap(), [true]);
    }

    #[test]
    fn the_wait_limit_depends_on_the_target() {
        let expected = if cfg!(target_os = "windows") { 1 } else { 6 };
        let context = SharedContext::new(simulated());
        assert_eq!(context.limit, Duration::from_secs(expected));
    }

    #[test]
    fn a_holder_dropped_on_another_thread_keeps_the_source_of_a_context_in_use() {
        /// 落ちた回数を数える口。
        struct Counted(Arc<SimulatedMarks>, Arc<AtomicUsize>);
        impl MarkSource for Counted {
            fn mark(&self, turn: &Held<'_>) -> Result<Current<'_>, String> {
                self.0.mark(turn)
            }
            fn release_failed(&self) -> bool {
                self.0.release_failed()
            }
        }
        impl Drop for Counted {
            fn drop(&mut self) {
                self.1.fetch_add(1, Ordering::SeqCst);
            }
        }

        let dropped = Arc::new(AtomicUsize::new(0));
        let source = Counted(simulated(), Arc::clone(&dropped));
        let context = Arc::new(SharedContext::new(Arc::new(source)));
        let other = Arc::clone(&context);

        let entered = context.enter().unwrap();
        // 順は join で決まる。
        std::thread::spawn(move || drop(other)).join().unwrap();
        assert_eq!(dropped.load(Ordering::SeqCst), 0);

        drop(entered);
        drop(context);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    }
}
