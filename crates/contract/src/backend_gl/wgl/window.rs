//! 非表示のウィンドウと device context を、専用のスレッドで作って持つ流れ（TASK-2601 のポインタ）。
//!
//! Win32 の関数は持たない。呼び出しは `WindowCalls` を通し、ハンドルは番地の整数として受け渡す。
//! ウィンドウは作ったスレッドでだけ壊せるので、作成から破棄までを同じスレッドで行う。

#![forbid(unsafe_code)]

use std::io;
use std::num::NonZeroUsize;
use std::sync::mpsc::{self, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use fandhe_silicon_core::error::ContractError;

/// 専用のスレッドのスタックの大きさ。
const STACK_SIZE: usize = 256 * 1024;

/// ウィンドウの流れが使う呼び出し。失敗は下位の原因の文字列で返す。
pub(super) trait WindowCalls: Send + 'static {
    /// NUL で終わる UTF-16 の名前で、ウィンドウクラスを登録する。
    fn register_class(&self, name: &[u16]) -> Result<(), String>;

    /// 登録したクラスの、表示しない 1×1 のウィンドウを作る。
    fn create_window(&self, class_name: &[u16]) -> Result<NonZeroUsize, String>;

    fn device_context(&self, window: NonZeroUsize) -> Result<NonZeroUsize, String>;

    fn release_device_context(&self, window: NonZeroUsize, dc: NonZeroUsize);

    fn destroy_window(&self, window: NonZeroUsize);
}

/// プロセスに 1 つのウィンドウクラスを登録済みかの印。
pub(super) struct WindowClass(Mutex<bool>);

impl WindowClass {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(false))
    }

    /// まだ登録していなければ登録する。失敗は控えず、次の呼び出しで登録し直す。
    fn register(&self, calls: &impl WindowCalls, name: &[u16]) -> Result<(), String> {
        let mut registered = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !*registered {
            calls.register_class(name)?;
            *registered = true;
        }
        Ok(())
    }
}

/// クラスの名前。`address`（静的変数の番地）を含め、同じプロセスの別の写しと重ならないようにする。
pub(super) fn class_name(address: usize) -> Vec<u16> {
    format!("fandhe-silicon-wgl-{address:x}")
        .encode_utf16()
        .chain([0])
        .collect()
}

/// `name` の最後が NUL でなければ失敗にする。OS に UTF-16 の文字列として渡す前に確かめる。
pub(super) fn nul_terminated(name: &[u16]) -> Result<&[u16], String> {
    match name.last() {
        Some(0) => Ok(name),
        _ => Err("window class name is not NUL-terminated".into()),
    }
}

fn unavailable(step: &str, cause: String) -> ContractError {
    ContractError::DeviceUnavailable(format!("{step}: {cause}"))
}

/// 専用のスレッドが持つ非表示のウィンドウ。落とすと device context を返してウィンドウを壊し、
/// スレッドの終了を待つ。
pub(super) struct HiddenWindow {
    dc: NonZeroUsize,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl HiddenWindow {
    pub(super) fn create(
        calls: impl WindowCalls,
        class: &'static WindowClass,
        name: Vec<u16>,
    ) -> Result<Self, ContractError> {
        Self::create_with(calls, class, name, |builder, body| builder.spawn(body))
    }

    /// `create` の中身。専用のスレッドは `spawn` で作る。試験は、作れない場合をここから起こす。
    fn create_with(
        calls: impl WindowCalls,
        class: &'static WindowClass,
        name: Vec<u16>,
        spawn: impl FnOnce(thread::Builder, Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>>,
    ) -> Result<Self, ContractError> {
        let (report, created) = mpsc::channel();
        let (stop, stopped) = mpsc::channel::<()>();
        let body = move || {
            let window = match Self::open(&calls, class, &name) {
                Ok(window) => window,
                Err(failure) => {
                    // 受け手は、返事を受けるまで残っている。
                    let _ = report.send(Err(failure));
                    return;
                }
            };
            let _ = report.send(Ok(window.1));
            // 送り手が落ちるまで待つ。
            let _ = stopped.recv();
            calls.release_device_context(window.0, window.1);
            calls.destroy_window(window.0);
        };
        let builder = thread::Builder::new()
            .name("fandhe-gl-wgl-window".into())
            .stack_size(STACK_SIZE);
        let thread = spawn(builder, Box::new(body))
            .map_err(|error| unavailable("unable to create instance thread", error.to_string()))?;
        let dc = created.recv().unwrap_or_else(|_| {
            Err(unavailable(
                "unable to create instance thread",
                "the thread ended without a result".into(),
            ))
        });
        match dc {
            Ok(dc) => Ok(Self {
                dc,
                stop: Some(stop),
                thread: Some(thread),
            }),
            Err(failure) => {
                let _ = thread.join();
                Err(failure)
            }
        }
    }

    /// 専用のスレッドの中で、ウィンドウと device context を作る。
    fn open(
        calls: &impl WindowCalls,
        class: &WindowClass,
        name: &[u16],
    ) -> Result<(NonZeroUsize, NonZeroUsize), ContractError> {
        class
            .register(calls, name)
            .map_err(|cause| unavailable("unable to register window class", cause))?;
        let window = calls
            .create_window(name)
            .map_err(|cause| unavailable("unable to create hidden instance window", cause))?;
        match calls.device_context(window) {
            Ok(dc) => Ok((window, dc)),
            Err(cause) => {
                calls.destroy_window(window);
                Err(unavailable("unable to create memory device", cause))
            }
        }
    }

    /// ウィンドウの device context。この値が生きている間だけ使える。
    pub(super) fn device_context(&self) -> NonZeroUsize {
        self.dc
    }
}

impl Drop for HiddenWindow {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread::ThreadId;

    use super::*;

    const WINDOW: NonZeroUsize = NonZeroUsize::new(0x30).unwrap();
    const DC: NonZeroUsize = NonZeroUsize::new(0x40).unwrap();

    type Log = Arc<Mutex<Vec<(&'static str, ThreadId)>>>;

    struct Simulation {
        log: Log,
        fails: &'static str,
    }

    impl Simulation {
        fn new(fails: &'static str) -> (Self, Log) {
            let log = Log::default();
            let calls = Self {
                log: Arc::clone(&log),
                fails,
            };
            (calls, log)
        }

        fn call(&self, name: &'static str) -> Result<(), String> {
            let entry = (name, thread::current().id());
            self.log.lock().unwrap().push(entry);
            match name == self.fails {
                true => Err(format!("{name} failed")),
                false => Ok(()),
            }
        }
    }

    impl WindowCalls for Simulation {
        fn register_class(&self, name: &[u16]) -> Result<(), String> {
            assert_eq!(name.last(), Some(&0));
            self.call("register")
        }

        fn create_window(&self, _: &[u16]) -> Result<NonZeroUsize, String> {
            self.call("window").map(|()| WINDOW)
        }

        fn device_context(&self, window: NonZeroUsize) -> Result<NonZeroUsize, String> {
            assert_eq!(window, WINDOW);
            self.call("dc").map(|()| DC)
        }

        fn release_device_context(&self, window: NonZeroUsize, dc: NonZeroUsize) {
            assert_eq!((window, dc), (WINDOW, DC));
            let _ = self.call("release");
        }

        fn destroy_window(&self, window: NonZeroUsize) {
            assert_eq!(window, WINDOW);
            let _ = self.call("destroy");
        }
    }

    fn names(log: &Log) -> Vec<&'static str> {
        log.lock().unwrap().iter().map(|entry| entry.0).collect()
    }

    fn class() -> &'static WindowClass {
        Box::leak(Box::new(WindowClass::new()))
    }

    // GL-33
    #[test]
    fn one_thread_creates_the_window_and_destroys_it_when_dropped() {
        let (calls, log) = Simulation::new("");
        let window = HiddenWindow::create(calls, class(), class_name(1)).unwrap();
        assert_eq!(window.device_context(), DC);
        assert_eq!(names(&log), ["register", "window", "dc"]);
        drop(window);
        assert_eq!(
            names(&log),
            ["register", "window", "dc", "release", "destroy"]
        );
        let log = log.lock().unwrap();
        assert_ne!(log[0].1, thread::current().id());
        assert!(log.iter().all(|entry| entry.1 == log[0].1));
    }

    // GL-33
    #[test]
    fn the_class_is_registered_once_and_again_only_after_a_failure() {
        let class = class();
        let (calls, log) = Simulation::new("register");
        assert!(HiddenWindow::create(calls, class, class_name(1)).is_err());
        assert_eq!(names(&log), ["register"]);
        for expected in [&["register", "window", "dc"][..], &["window", "dc"]] {
            let (calls, log) = Simulation::new("");
            let window = HiddenWindow::create(calls, class, class_name(1)).unwrap();
            assert_eq!(names(&log), expected);
            drop(window);
        }
    }

    // GL-33
    #[test]
    fn each_failure_is_reported_under_its_step_and_leaves_no_window() {
        for (fails, step, log_after) in [
            (
                "register",
                "unable to register window class",
                &["register"][..],
            ),
            (
                "window",
                "unable to create hidden instance window",
                &["register", "window"],
            ),
            (
                "dc",
                "unable to create memory device",
                &["register", "window", "dc", "destroy"],
            ),
        ] {
            let (calls, log) = Simulation::new(fails);
            let failure = HiddenWindow::create(calls, class(), class_name(1))
                .map(drop)
                .unwrap_err();
            let ContractError::DeviceUnavailable(text) = failure else {
                panic!("{failure:?}");
            };
            assert!(text.starts_with(step), "{text}");
            assert_eq!(names(&log), log_after);
        }
    }

    // GL-33
    #[test]
    fn a_thread_that_is_not_created_is_reported_and_nothing_is_called() {
        let (calls, log) = Simulation::new("");
        let failure = HiddenWindow::create_with(calls, class(), class_name(1), |_, _| {
            Err(io::Error::other("no more threads"))
        })
        .map(drop)
        .unwrap_err();
        let ContractError::DeviceUnavailable(text) = failure else {
            panic!("{failure:?}");
        };
        assert_eq!(text, "unable to create instance thread: no more threads");
        assert_eq!(names(&log), [""; 0]);
    }

    #[test]
    fn a_thread_that_ends_without_a_result_is_reported() {
        let (calls, log) = Simulation::new("");
        let failure = HiddenWindow::create_with(calls, class(), class_name(1), |builder, body| {
            drop(body);
            builder.spawn(|| ())
        })
        .map(drop)
        .unwrap_err();
        let ContractError::DeviceUnavailable(text) = failure else {
            panic!("{failure:?}");
        };
        assert_eq!(
            text,
            "unable to create instance thread: the thread ended without a result"
        );
        assert_eq!(names(&log), [""; 0]);
    }

    #[test]
    fn a_name_that_does_not_end_with_nul_is_refused() {
        assert_eq!(nul_terminated(&[97, 0]), Ok(&[97, 0][..]));
        for name in [&[][..], &[97], &[0, 97]] {
            assert!(nul_terminated(name).is_err(), "{name:?}");
        }
    }

    // GL-33
    #[test]
    fn the_class_name_holds_the_address_and_ends_with_nul() {
        let name = class_name(0x1a2b);
        assert_eq!(name.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&name[..name.len() - 1]).unwrap(),
            "fandhe-silicon-wgl-1a2b"
        );
    }
}
