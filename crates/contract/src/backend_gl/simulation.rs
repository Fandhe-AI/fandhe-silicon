//! GL・EGL・WGL の呼び出しの結果を表で渡す、試験用の模擬。
//!
//! 試験のビルドにだけ在る。ドライバーもライブラリも呼ばない。target で切り替わらないので、
//! WGL の呼び出しの名前と失敗の番号も Windows 以外で使える（`wgl` のコード自体は Windows だけでコンパイルされる）。
//! 呼び出しは `Simulation::call_with` を通る。失敗を差し込んだ呼び出しは値を作らずに失敗の番号を返し、
//! ほかの呼び出しは表の値をそのまま返す。どちらも記録に残る。
//! 回ごとに変わる値（GL のエラー・作った物の名前・sync object の状態・query の結果）は、`Simulation::answering` で渡した順に `Simulation::answer` が返す。

#![forbid(unsafe_code)]

use std::sync::{Mutex, PoisonError};

use super::context::{Held, MarkSource};
use super::gl::{Current, HoldsCurrent};
use super::values::GlValues;

/// 呼び出しの一覧の型を作る。値ごとに 1 つの関数の名前を持つ。
macro_rules! calls {
    ($(#[$attr:meta])* $name:ident { $($variant:ident = $function:literal,)+ }) => {
        $(#[$attr])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(super) enum $name {
            $($variant,)+
        }

        impl $name {
            /// 全部の値。
            pub(super) const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// 関数の名前。
            pub(super) fn function(self) -> &'static str {
                match self {
                    $(Self::$variant => $function,)+
                }
            }
        }
    };
}

calls! {
    /// GL の呼び出し。
    GlCall {
        GetString = "glGetString",
        GetStringi = "glGetStringi",
        GetIntegerv = "glGetIntegerv",
        GetIntegeriV = "glGetIntegeri_v",
        GetError = "glGetError",
        PixelStorei = "glPixelStorei",
        GenVertexArrays = "glGenVertexArrays",
        BindVertexArray = "glBindVertexArray",
        DeleteVertexArrays = "glDeleteVertexArrays",
        GenBuffers = "glGenBuffers",
        BindBuffer = "glBindBuffer",
        BufferData = "glBufferData",
        BufferSubData = "glBufferSubData",
        BufferStorage = "glBufferStorage",
        CopyBufferSubData = "glCopyBufferSubData",
        DeleteBuffers = "glDeleteBuffers",
        GetBufferSubData = "glGetBufferSubData",
        MapBufferRange = "glMapBufferRange",
        UnmapBuffer = "glUnmapBuffer",
        FlushMappedBufferRange = "glFlushMappedBufferRange",
        GenFramebuffers = "glGenFramebuffers",
        DeleteFramebuffers = "glDeleteFramebuffers",
        CreateShader = "glCreateShader",
        ShaderSource = "glShaderSource",
        CompileShader = "glCompileShader",
        GetShaderiv = "glGetShaderiv",
        DeleteShader = "glDeleteShader",
        GetShaderInfoLog = "glGetShaderInfoLog",
        CreateProgram = "glCreateProgram",
        AttachShader = "glAttachShader",
        LinkProgram = "glLinkProgram",
        GetProgramiv = "glGetProgramiv",
        DeleteProgram = "glDeleteProgram",
        GetProgramInfoLog = "glGetProgramInfoLog",
        GetUniformLocation = "glGetUniformLocation",
        GetProgramResourceIndex = "glGetProgramResourceIndex",
        ShaderStorageBlockBinding = "glShaderStorageBlockBinding",
        UseProgram = "glUseProgram",
        BindBufferRange = "glBindBufferRange",
        Uniform1ui = "glUniform1ui",
        DispatchCompute = "glDispatchCompute",
        DispatchComputeIndirect = "glDispatchComputeIndirect",
        FenceSync = "glFenceSync",
        GetSynciv = "glGetSynciv",
        DeleteSync = "glDeleteSync",
        DebugMessageCallback = "glDebugMessageCallback",
        ObjectLabel = "glObjectLabel",
        PushDebugGroup = "glPushDebugGroup",
        PopDebugGroup = "glPopDebugGroup",
        ClientWaitSync = "glClientWaitSync",
        Enable = "glEnable",
        Flush = "glFlush",
        Finish = "glFinish",
        GenTextures = "glGenTextures",
        BindTexture = "glBindTexture",
        DeleteTextures = "glDeleteTextures",
        TexParameteri = "glTexParameteri",
        TexImage2D = "glTexImage2D",
        TexImage3D = "glTexImage3D",
        TexSubImage2D = "glTexSubImage2D",
        TexSubImage3D = "glTexSubImage3D",
        CompressedTexSubImage2D = "glCompressedTexSubImage2D",
        CompressedTexSubImage3D = "glCompressedTexSubImage3D",
        TexStorage2D = "glTexStorage2D",
        TexStorage3D = "glTexStorage3D",
        TexStorage2DMultisample = "glTexStorage2DMultisample",
        TexImage2DMultisample = "glTexImage2DMultisample",
        GenRenderbuffers = "glGenRenderbuffers",
        BindRenderbuffer = "glBindRenderbuffer",
        DeleteRenderbuffers = "glDeleteRenderbuffers",
        RenderbufferStorage = "glRenderbufferStorage",
        RenderbufferStorageMultisample = "glRenderbufferStorageMultisample",
        GenSamplers = "glGenSamplers",
        SamplerParameteri = "glSamplerParameteri",
        SamplerParameterfv = "glSamplerParameterfv",
        DeleteSamplers = "glDeleteSamplers",
        GenQueries = "glGenQueries",
        DeleteQueries = "glDeleteQueries",
        BeginQuery = "glBeginQuery",
        EndQuery = "glEndQuery",
        QueryCounter = "glQueryCounter",
        MemoryBarrier = "glMemoryBarrier",
        GetQueryObjectuiv = "glGetQueryObjectuiv",
        GetQueryObjectui64v = "glGetQueryObjectui64v",
    }
}

calls! {
    /// EGL の display・config・context・surface の呼び出し。
    EglCall {
        QueryString = "eglQueryString",
        GetDisplay = "eglGetDisplay",
        GetPlatformDisplay = "eglGetPlatformDisplay",
        Initialize = "eglInitialize",
        Terminate = "eglTerminate",
        BindApi = "eglBindAPI",
        ChooseConfig = "eglChooseConfig",
        GetConfigAttrib = "eglGetConfigAttrib",
        CreateContext = "eglCreateContext",
        DestroyContext = "eglDestroyContext",
        CreatePbufferSurface = "eglCreatePbufferSurface",
        DestroySurface = "eglDestroySurface",
        MakeCurrent = "eglMakeCurrent",
    }
}

calls! {
    /// WGL の context の呼び出し。
    WglCall {
        CreateContext = "wglCreateContext",
        DeleteContext = "wglDeleteContext",
        MakeCurrent = "wglMakeCurrent",
        GetExtensionsString = "wglGetExtensionsStringARB",
        CreateContextAttribs = "wglCreateContextAttribsARB",
    }
}

/// 模擬が受ける呼び出し。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Call {
    /// GL の呼び出し。
    Gl(GlCall),
    /// EGL の呼び出し。
    Egl(EglCall),
    /// WGL の呼び出し。
    Wgl(WglCall),
}

impl Call {
    /// 関数の名前。
    pub(super) fn function(self) -> &'static str {
        match self {
            Self::Gl(call) => call.function(),
            Self::Egl(call) => call.function(),
            Self::Wgl(call) => call.function(),
        }
    }
}

/// 差し込んだ失敗。`code` は EGL なら `eglGetError`、WGL なら `GetLastError` の番号として読む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Failure {
    /// 失敗した呼び出し。
    pub(super) call: Call,
    /// 失敗の番号。
    pub(super) code: u32,
}

/// 何も保たない値。模擬の印は context を使わないので、`Current::simulated` に渡せる。
pub(super) struct NoContext;

impl HoldsCurrent for NoContext {}

/// 模擬の印を作る口。印は表の値を返す。`eglMakeCurrent` の失敗を差し込むと、印を作れない。
pub(super) struct SimulatedMarks {
    /// 受けた呼び出しを記録する模擬。
    pub(super) simulation: Simulation,
    /// 印が返す GL の値。
    pub(super) values: GlValues,
}

impl MarkSource for SimulatedMarks {
    /// 模擬の印は、外すことに失敗しない。
    fn release_failed(&self) -> bool {
        false
    }

    fn mark(&self, _: &Held<'_>) -> Result<Current<'_>, String> {
        self.simulation
            .call_with(Call::Egl(EglCall::MakeCurrent), "", || {
                Current::simulated(&self.simulation, &self.values, Box::new(NoContext))
            })
            .map_err(|failure| format!("simulated eglMakeCurrent failed: {:#06X}", failure.code))
    }
}

/// 失敗させる回。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum When {
    /// 毎回。
    Always,
    /// その呼び出しの何回目か（1 から数える）。
    Nth(u32),
}

/// 受けた呼び出しの 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Logged {
    /// 呼び出し。
    pub(super) call: Call,
    /// 引数。呼ぶ側が文字にして渡す。
    pub(super) args: String,
    /// 失敗を返したか。
    pub(super) failed: bool,
}

/// 差し込む失敗と、当たった回数。
#[derive(Debug)]
struct Planned {
    failure: Failure,
    when: When,
    hits: u32,
}

#[derive(Debug, Default)]
struct State {
    planned: Vec<Planned>,
    answers: Vec<(Call, u64)>,
    log: Vec<Logged>,
    info_log: Vec<u8>,
}

/// 模擬。失敗の差し込み・返す値・呼び出しの記録を持つ。複数のスレッドから使える。
#[derive(Debug, Default)]
pub(super) struct Simulation {
    state: Mutex<State>,
    hook: Mutex<Option<Hook>>,
}

/// 次の `call` の呼び出しの前に 1 回だけ走らせる処理。
struct Hook {
    call: Call,
    run: Box<dyn FnOnce() + Send>,
}

impl std::fmt::Debug for Hook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hook")
            .field("call", &self.call)
            .finish_non_exhaustive()
    }
}

impl Simulation {
    /// 失敗を差し込まない模擬。
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// 次の `call` の呼び出しの直前に `run` を 1 回走らせる。呼び出しの途中の別のスレッドの操作を試す。
    pub(super) fn before_next(&self, call: Call, run: impl FnOnce() + Send + 'static) {
        let run = Box::new(run);
        *self.hook.lock().unwrap_or_else(PoisonError::into_inner) = Some(Hook { call, run });
    }

    /// `call` の `when` の回を `code` で失敗させる。同じ回に 2 つ当たるときは、先に差し込んだものが効く。
    ///
    /// `When::Nth(0)` は当たる回が無いので panic する。
    pub(super) fn failing(self, call: Call, when: When, code: u32) -> Self {
        assert!(when != When::Nth(0), "occurrences are counted from 1");
        self.with_state(|state| {
            state.planned.push(Planned {
                failure: Failure { call, code },
                when,
                hits: 0,
            });
        });
        self
    }

    /// `call` に返す値を、返す順に足す。`answer` が 1 回に 1 つずつ使う。
    pub(super) fn answering(self, call: Call, values: &[u64]) -> Self {
        self.with_state(|state| {
            state
                .answers
                .extend(values.iter().map(|value| (call, *value)));
        });
        self
    }

    /// コンパイルとリンクの記録として書くバイトを決める。長さは `GetShaderInfoLog`・`GetProgramInfoLog` の値で別に返す。
    pub(super) fn with_info_log(self, log: &[u8]) -> Self {
        self.with_state(|state| state.info_log = log.to_vec());
        self
    }

    /// 決めた記録を、`buffer` に入る分だけ写す。
    pub(super) fn copy_info_log(&self, buffer: &mut [u8]) {
        self.with_state(|state| {
            for (to, from) in buffer.iter_mut().zip(&state.info_log) {
                *to = *from;
            }
        });
    }

    /// `call` の次の回に返す値を、残っている値の前に足す。
    pub(super) fn answer_next(&self, call: Call, value: u64) {
        self.with_state(|state| state.answers.insert(0, (call, value)));
    }

    /// 値を返す呼び出しを 1 回受ける。失敗の回なら値を使わずに失敗を返し、そうでなければ `answering` の値を 1 つ返す。
    ///
    /// 値が残っていないときは、0 と取り違えないように panic する。
    pub(super) fn answer(&self, call: Call, args: impl Into<String>) -> Result<u64, Failure> {
        self.call_with(call, args, || {
            let value = self.with_state(|state| {
                let index = state.answers.iter().position(|(listed, _)| *listed == call);
                index.map(|index| state.answers.remove(index).1)
            });
            value.unwrap_or_else(|| panic!("no answer is left for {}", call.function()))
        })
    }

    /// 使われなかった値。試験の終わりに空であることを照らすと、呼ばれなかった問い合わせを見つけられる。
    pub(super) fn unused_answers(&self) -> Vec<(Call, u64)> {
        self.with_state(|state| state.answers.clone())
    }

    /// 呼び出しを 1 回受ける。失敗の回なら `value` を呼ばずに失敗を返し、そうでなければ `value` の値を返す。
    pub(super) fn call_with<T>(
        &self,
        call: Call,
        args: impl Into<String>,
        value: impl FnOnce() -> T,
    ) -> Result<T, Failure> {
        // 錠を放してから走らせる。`run` の中の呼び出しが模擬に届いてもよい。
        let hook = self
            .hook
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_if(|hook| hook.call == call);
        if let Some(hook) = hook {
            (hook.run)();
        }
        let failure = self.with_state(|state| {
            let nth = 1 + state
                .log
                .iter()
                .filter(|logged| logged.call == call)
                .count();
            let hit = state.planned.iter_mut().find(|planned| {
                planned.failure.call == call
                    && match planned.when {
                        When::Always => true,
                        When::Nth(n) => usize::try_from(n) == Ok(nth),
                    }
            });
            let failure = hit.map(|planned| {
                planned.hits += 1;
                planned.failure
            });
            state.log.push(Logged {
                call,
                args: args.into(),
                failed: failure.is_some(),
            });
            failure
        });
        match failure {
            Some(failure) => Err(failure),
            None => Ok(value()),
        }
    }

    /// 受けた呼び出しを、受けた順に返す。
    pub(super) fn log(&self) -> Vec<Logged> {
        self.with_state(|state| state.log.clone())
    }

    /// `op` を呼び、その値と、`op` の間に受けた呼び出しを受けた順に返す。
    pub(super) fn during<T>(&self, op: impl FnOnce() -> T) -> (T, Vec<Logged>) {
        let before = self.with_state(|state| state.log.len());
        let value = op();
        (value, self.with_state(|state| state.log[before..].to_vec()))
    }

    /// 1 回も当たらなかった失敗。試験の終わりに空であることを照らすと、効いていない差し込みを見つけられる。
    pub(super) fn unused_failures(&self) -> Vec<Failure> {
        self.with_state(|state| {
            state
                .planned
                .iter()
                .filter(|planned| planned.hits == 0)
                .map(|planned| planned.failure)
                .collect()
        })
    }

    /// 状態に触る。ほかのスレッドの試験の失敗（panic）の後でも、記録を読めるようにする。
    fn with_state<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全部の呼び出し。
    fn all_calls() -> Vec<Call> {
        let gl = GlCall::ALL.iter().map(|call| Call::Gl(*call));
        let egl = EglCall::ALL.iter().map(|call| Call::Egl(*call));
        let wgl = WglCall::ALL.iter().map(|call| Call::Wgl(*call));
        gl.chain(egl).chain(wgl).collect()
    }

    #[test]
    fn values_pass_through_unchanged() {
        let simulation = Simulation::new();
        for (index, call) in all_calls().into_iter().enumerate() {
            assert_eq!(simulation.call_with(call, "", || index), Ok(index));
        }
        assert!(simulation.log().iter().all(|logged| !logged.failed));
    }

    #[test]
    fn each_call_fails_alone() {
        let calls = all_calls();
        for target in &calls {
            let simulation = Simulation::new().failing(*target, When::Always, 0x3009);
            for call in &calls {
                let mut made = false;
                let result = simulation.call_with(*call, "", || made = true);
                if call == target {
                    let failure = Failure {
                        call: *target,
                        code: 0x3009,
                    };
                    assert_eq!(result, Err(failure));
                } else {
                    assert_eq!(result, Ok(()));
                }
                assert_eq!(made, call != target, "{}", call.function());
            }
            assert_eq!(simulation.unused_failures(), []);
        }
    }

    #[test]
    fn only_the_chosen_occurrence_fails() {
        let create = Call::Egl(EglCall::CreateContext);
        let simulation = Simulation::new()
            .failing(create, When::Nth(1), 0x3004)
            .failing(create, When::Nth(3), 0x3009);
        // ほかの呼び出しは回に数えない。
        let _ = simulation.call_with(Call::Wgl(WglCall::CreateContext), "", || ());
        let codes: Vec<Option<u32>> = (0..4)
            .map(|_| {
                simulation
                    .call_with(create, "", || ())
                    .err()
                    .map(|failure| failure.code)
            })
            .collect();
        assert_eq!(codes, [Some(0x3004), None, Some(0x3009), None]);
    }

    #[test]
    fn the_first_planned_failure_wins() {
        let call = Call::Egl(EglCall::MakeCurrent);
        let simulation =
            Simulation::new()
                .failing(call, When::Nth(1), 1)
                .failing(call, When::Always, 2);
        let codes: Vec<u32> = (0..2)
            .filter_map(|_| {
                simulation
                    .call_with(call, "", || ())
                    .err()
                    .map(|failure| failure.code)
            })
            .collect();
        assert_eq!(codes, [1, 2]);
    }

    #[test]
    #[should_panic(expected = "occurrences are counted from 1")]
    fn occurrence_zero_is_rejected() {
        let _ = Simulation::new().failing(Call::Egl(EglCall::Terminate), When::Nth(0), 1);
    }

    #[test]
    fn failures_that_never_happen_are_reported() {
        let call = Call::Egl(EglCall::Initialize);
        let simulation = Simulation::new().failing(call, When::Nth(2), 7);
        let _ = simulation.call_with(call, "", || ());
        assert_eq!(simulation.unused_failures(), [Failure { call, code: 7 }]);
        let _ = simulation.call_with(call, "", || ());
        assert_eq!(simulation.unused_failures(), []);
    }

    #[test]
    fn answers_are_returned_in_order_for_each_call() {
        let status = Call::Gl(GlCall::GetSynciv);
        let error = Call::Gl(GlCall::GetError);
        let result = Call::Gl(GlCall::GetQueryObjectui64v);
        let simulation = Simulation::new()
            .answering(status, &[0x9118, 0x9119])
            .answering(error, &[0x0505, 0])
            .answering(result, &[u64::MAX]);
        assert_eq!(simulation.answer(error, ""), Ok(0x0505));
        assert_eq!(simulation.answer(status, "sync=1"), Ok(0x9118));
        assert_eq!(simulation.answer(result, "query=4"), Ok(u64::MAX));
        assert_eq!(simulation.answer(error, ""), Ok(0));
        assert_eq!(simulation.unused_answers(), [(status, 0x9119)]);
        assert_eq!(simulation.answer(status, "sync=1"), Ok(0x9119));
        assert_eq!(simulation.unused_answers(), []);
        let calls: Vec<Call> = simulation.log().iter().map(|l| l.call).collect();
        assert_eq!(calls, [error, status, result, error, status]);
    }

    #[test]
    #[should_panic(expected = "no answer is left for glClientWaitSync")]
    fn a_missing_answer_is_not_zero() {
        let wait = Call::Gl(GlCall::ClientWaitSync);
        let simulation = Simulation::new().answering(wait, &[0x911A]);
        assert_eq!(simulation.answer(wait, ""), Ok(0x911A));
        let _ = simulation.answer(wait, "");
    }

    #[test]
    fn a_failed_call_keeps_its_answer() {
        let call = Call::Gl(GlCall::GetQueryObjectuiv);
        let simulation =
            Simulation::new()
                .answering(call, &[7])
                .failing(call, When::Nth(1), 0x0502);
        assert_eq!(
            simulation.answer(call, "query=4"),
            Err(Failure { call, code: 0x0502 })
        );
        assert_eq!(simulation.unused_answers(), [(call, 7)]);
        assert_eq!(simulation.answer(call, "query=4"), Ok(7));
    }

    #[test]
    fn log_keeps_order_arguments_and_failures() {
        let bind = Call::Egl(EglCall::BindApi);
        let create = Call::Egl(EglCall::CreateContext);
        let simulation = Simulation::new().failing(create, When::Always, 0x3009);
        let _ = simulation.call_with(bind, "OPENGL_API", || ());
        let _ = simulation.call_with(create, "major=3 minor=3", || ());
        let logged = |call, args: &str, failed| Logged {
            call,
            args: args.into(),
            failed,
        };
        assert_eq!(
            simulation.log(),
            [
                logged(bind, "OPENGL_API", false),
                logged(create, "major=3 minor=3", true)
            ]
        );
    }

    #[test]
    fn calls_from_two_threads_are_all_logged() {
        let simulation = Simulation::new();
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    for _ in 0..100 {
                        let _ = simulation.call_with(Call::Egl(EglCall::MakeCurrent), "", || ());
                    }
                });
            }
        });
        assert_eq!(simulation.log().len(), 200);
    }

    #[test]
    fn function_names_are_distinct_within_a_list() {
        for names in [
            GlCall::ALL
                .iter()
                .map(|call| call.function())
                .collect::<Vec<_>>(),
            EglCall::ALL.iter().map(|call| call.function()).collect(),
            WglCall::ALL.iter().map(|call| call.function()).collect(),
        ] {
            let mut unique = names.clone();
            unique.sort_unstable();
            unique.dedup();
            assert_eq!(unique.len(), names.len());
        }
    }
}
