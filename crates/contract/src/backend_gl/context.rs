//! GL の context を 1 つずつの利用に並べる（TASK-2607 のポインタ）。
//!
//! 同じ context を使う側は、`SharedContext::enter` で順番を取ってから GL を呼ぶ。待つ時間には上限があり、
//! 順番を取れなければ、context を current にせず、GL も呼ばない。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::fmt;
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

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

/// GL を呼べる印を作る口。context を持つ側が実装する。
///
/// 取った順番（`Held`）を作れるのはこのファイルだけなので、順番を取らずには呼べない。印は、順番を次へ渡す前に落ちる。
pub(super) trait MarkSource: Send + Sync {
    /// context をこのスレッドで current にして印を作る。
    ///
    /// 失敗は理由の文字列で、端末やドライバーを特定できる値を載せない。
    fn mark(&self, turn: &Held<'_>) -> Result<Current<'_>, String>;
}

/// context 1 つと、それを使う順番。1 つの context には、この値を 1 つだけ作る。
pub(super) struct SharedContext {
    source: Arc<dyn MarkSource>,
    turn: Turn,
    limit: Duration,
    out_of_memory: AtomicBool,
    kept_errors: Mutex<Vec<u32>>,
    external: bool,
}

impl SharedContext {
    /// 基盤が作った context の値を作る。待つ時間の上限は `WAIT_LIMIT`。
    pub(super) fn new(source: Arc<dyn MarkSource>) -> Self {
        Self {
            source,
            turn: Turn::default(),
            limit: WAIT_LIMIT,
            out_of_memory: AtomicBool::new(false),
            kept_errors: Mutex::default(),
            external: false,
        }
    }

    /// 利用者が作った context の値にする。
    #[cfg(test)]
    pub(super) fn made_by_user(self) -> Self {
        Self {
            external: true,
            ..self
        }
    }

    /// 利用者が作った context か。
    pub(super) fn is_external(&self) -> bool {
        self.external
    }

    /// 待つ時間の上限を替える。
    #[cfg(test)]
    pub(super) fn with_limit(self, limit: Duration) -> Self {
        Self { limit, ..self }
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
        let turn = self
            .turn
            .take(self.limit)
            .ok_or(EnterError::TimedOut(self.limit))?;
        let gl = self.source.mark(&turn).map_err(EnterError::NoMark)?;
        Ok(Entered { gl, _turn: turn })
    }

    /// この context でメモリ不足を見たことを控える。取り消せない。
    pub(super) fn set_out_of_memory(&self) {
        self.out_of_memory.store(true, Ordering::Relaxed);
    }

    /// メモリ不足を控えたか。順番を取っている間に読めば、前に順番を取った側の控えが見える。
    pub(super) fn is_out_of_memory(&self) -> bool {
        self.out_of_memory.load(Ordering::Relaxed)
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
/// 錠は、使用中かどうかの読み書きの間だけ取り、中で呼び手のコードを走らせない。毒は無視する。
#[derive(Default)]
struct Turn {
    taken: Mutex<bool>,
    freed: Condvar,
}

impl Turn {
    /// `limit` まで待って順番を取る。取れなければ `None`。
    fn take(&self, limit: Duration) -> Option<Held<'_>> {
        let (mut taken, _) = self
            .freed
            .wait_timeout_while(self.lock(), limit, |taken| *taken)
            .unwrap_or_else(PoisonError::into_inner);
        if *taken {
            return None;
        }
        *taken = true;
        Some(Held(self))
    }

    fn lock(&self) -> MutexGuard<'_, bool> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 取っている順番。落とすと次へ渡す。panic で落ちるときも同じ。
pub(super) struct Held<'t>(&'t Turn);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        *self.0.lock() = false;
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
}
