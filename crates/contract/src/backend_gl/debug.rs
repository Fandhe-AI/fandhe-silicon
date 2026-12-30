//! GL の debug の関数（物の名前とグループを GL に渡す関数）を使うかの選び方と、渡す前の名前の扱い（TASK-2610 のポインタ）、
//! debug のメッセージの受け取りの登録（TASK-2600 のポインタ）。
//!
//! adapter の列挙が選び、結果を adapter が持つ。device を開くときに instance の旗と合わせ、名前を送るかを `Labels` に決める。
//!
//! 受け取りは context ごとに 1 つ登録する。GL に渡すのはポインタでなく番号で、受けた側はプロセスで 1 つの表から置き場を引く。
//! 表の鍵は末端で、持ったまま GL・EGL・WGL を呼ばない。GL の呼び出しは `gl.rs` が行う。
//! Mali の GPU を分けるのは、`glPushDebugGroup` で落ちる報告があるため（<https://docs.rs/wgpu-types/30.0.1/wgpu_types/enum.GlDebugFns.html>）。

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::CString;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fandhe_silicon_core::diagnostic_message::LogKind;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::GlDebugFns;
use fandhe_silicon_core::instance_flags::InstanceFlags;

use super::context::SharedContext;
use super::gl::{Capability, Current, StringName};
use super::message_store::MessageStore;
use super::version::{ContextVersion, required_version};

const GL_DEBUG_SEVERITY_HIGH: u32 = 0x9146;
const GL_DEBUG_SEVERITY_MEDIUM: u32 = 0x9147;
const GL_DEBUG_SEVERITY_LOW: u32 = 0x9148;
const GL_DEBUG_SEVERITY_NOTIFICATION: u32 = 0x826B;

/// プロセスの受け取りの登録表。
static REGISTRY: Mutex<Registry> = Mutex::new(Registry::new());

#[cfg(test)]
thread_local! {
    /// 立てると、このスレッドの `deliver` は panic する。
    pub(super) static FAIL_DELIVERY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 番号がプロセスの表に在るか。
#[cfg(test)]
pub(super) fn is_registered(id: usize) -> bool {
    lock(&REGISTRY).stores.contains_key(&id)
}

/// 番号から置き場を引く表。番号は 1 から順に振り、使い回さない。
struct Registry {
    /// 最後に振った番号。
    last: usize,
    stores: BTreeMap<usize, Arc<MessageStore>>,
}

impl Registry {
    const fn new() -> Self {
        Self {
            last: 0,
            stores: BTreeMap::new(),
        }
    }

    /// 新しい番号で `store` を置く。番号が尽きたら、置かずに `None`。
    fn insert(&mut self, store: Arc<MessageStore>) -> Option<NonZeroUsize> {
        let id = NonZeroUsize::new(self.last.checked_add(1)?)?;
        self.last = id.get();
        self.stores.insert(id.get(), store);
        Some(id)
    }
}

fn lock(registry: &Mutex<Registry>) -> MutexGuard<'_, Registry> {
    registry.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 登録 1 つ。落とすと番号を表から外し、その番号で後から届くメッセージは捨てられる。
pub(super) struct Registration {
    id: NonZeroUsize,
    store: Arc<MessageStore>,
    registry: &'static Mutex<Registry>,
}

impl Registration {
    fn new(registry: &'static Mutex<Registry>) -> Option<Self> {
        let store = Arc::new(MessageStore::new("GL"));
        let id = lock(registry).insert(Arc::clone(&store))?;
        Some(Self {
            id,
            store,
            registry,
        })
    }

    /// プロセスの表に置いた登録を作る。
    #[cfg(test)]
    pub(super) fn new_for_test() -> Self {
        Self::new(&REGISTRY).expect("ids do not run out in tests")
    }

    #[cfg(test)]
    pub(super) fn id(&self) -> usize {
        self.id.get()
    }

    /// ためた本文を取り出して空にする。
    #[cfg(test)]
    pub(super) fn drain(&self) -> Vec<String> {
        self.store
            .take()
            .into_iter()
            .map(|(_, text)| text)
            .collect()
    }

    /// ためたメッセージを取り出して空にする。
    #[cfg(feature = "sync-request")]
    pub(super) fn take(&self) -> Vec<(LogKind, String)> {
        self.store.take()
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        lock(self.registry).stores.remove(&self.id.get());
    }
}

/// 検証の旗があり、context が debug の関数を持てば、この context のメッセージの受け取りを登録する。
///
/// 部品を作る側が、context を作った直後に 1 回呼ぶ。利用者が作った context には登録しない（利用者の登録を
/// 置き換えない）。旗が無ければ context を current にしない。
///
/// 関数が無いときや登録できないときは、受け取らないまま `Ok` を返す。context を current から外せなかったときは、
/// 登録を控えずに `ReleaseFailed` を返す。以後は current にできないので、呼ぶ側は部品を作らない。
pub(super) fn receive_messages(
    context: &mut SharedContext,
    flags: InstanceFlags,
) -> Result<(), ReleaseFailed> {
    receive_into(context, flags, &REGISTRY)
}

/// 受け取りを登録した後か、登録を見送った後に、context を current から外せなかった。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ReleaseFailed;

fn receive_into(
    context: &mut SharedContext,
    flags: InstanceFlags,
    registry: &'static Mutex<Registry>,
) -> Result<(), ReleaseFailed> {
    if !flags.contains(InstanceFlags::VALIDATION) || context.is_external() {
        return Ok(());
    }
    let registration = register(context, registry);
    // 印は `register` の中で落ちている。失敗なら `registration` はここで落ち、番号は表に残らない。
    if context.release_failed() {
        return Err(ReleaseFailed);
    }
    if let Some(registration) = registration {
        context.set_debug_registration(registration);
    }
    Ok(())
}

/// context を current にして、受け取り関数の登録と有効化を行う。戻るときには current を外している。
fn register(context: &SharedContext, registry: &'static Mutex<Registry>) -> Option<Registration> {
    let gl = context.try_enter().ok()?;
    let version = required_version(gl.string(StringName::Version)).ok()?;
    if !offered(&gl, version) {
        return None;
    }
    // 番号が尽きたら、有効にしない。
    let registration = Registration::new(registry)?;
    gl.set_debug_callback(Some(registration.id)).ok()?;
    gl.enable(Capability::DebugOutput);
    Some(registration)
}

/// 受けたメッセージを、番号の置き場に積む。番号が表に無ければ捨てる。
///
/// 受け取り関数からどのスレッドでも呼ばれるので、GL・EGL・WGL を呼ばず、表の鍵を放してから置き場に積む。
pub(super) fn deliver(id: usize, severity: u32, text: Option<&[u8]>) {
    #[cfg(test)]
    assert!(!FAIL_DELIVERY.get(), "injected delivery failure");
    let store = lock(&REGISTRY).stores.get(&id).cloned();
    let Some(store) = store else {
        return;
    };
    let text = text.map_or("<none>".into(), String::from_utf8_lossy);
    store.keep(log_kind(severity), format!("GL debug message: {text}"));
}

/// 重大度の番号を、ログの種類にする。表に無い値は `Warning`。
fn log_kind(severity: u32) -> LogKind {
    match severity {
        GL_DEBUG_SEVERITY_HIGH => LogKind::Error,
        GL_DEBUG_SEVERITY_MEDIUM => LogKind::Warning,
        GL_DEBUG_SEVERITY_LOW => LogKind::Info,
        GL_DEBUG_SEVERITY_NOTIFICATION => LogKind::Verbose,
        _ => LogKind::Warning,
    }
}

/// debug の関数を持つことを示す拡張の名前。デスクトップの GL と GLES で同じ。
const EXTENSION: &str = "GL_KHR_debug";

/// debug の関数の使い方の指定。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DebugFns {
    /// Mali でないと分かった GPU で、context が持てば使う。
    Auto,
    /// context が持てば使う。Mali でないと分からない GPU では、device を開くのを断る。
    ForceEnabled,
    /// 使わない。
    Disabled,
}

impl From<GlDebugFns> for DebugFns {
    /// 記述子の指定を内側の指定にする。知らない値は、使わない側にする。
    fn from(value: GlDebugFns) -> Self {
        match value {
            GlDebugFns::Auto => Self::Auto,
            GlDebugFns::ForceEnabled => Self::ForceEnabled,
            GlDebugFns::Disabled => Self::Disabled,
            _ => Self::Disabled,
        }
    }
}

/// 選んだ結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DebugChoice {
    /// 使う。
    Use,
    /// 使わない。
    Skip,
    /// 指定に応えられない。device を開かない。
    Refuse,
}

impl DebugFns {
    /// 指定・`GL_RENDERER`・context が関数を持つかから選ぶ。
    ///
    /// `renderer` は読めた文字列で、読めなければ `None`。読めないときは Mali と見分けられないので、Mali と同じに扱う。
    /// `offered` は、答えで結果が変わるときだけ呼ぶ。
    pub(super) fn choose(
        self,
        renderer: Option<&str>,
        offered: impl FnOnce() -> bool,
    ) -> DebugChoice {
        let not_mali = renderer.is_some_and(|text| !text.to_ascii_lowercase().contains("mali"));
        match (self, not_mali) {
            (Self::Disabled, _) | (Self::Auto, false) => DebugChoice::Skip,
            (Self::ForceEnabled, false) => DebugChoice::Refuse,
            (Self::Auto | Self::ForceEnabled, true) => {
                if offered() {
                    DebugChoice::Use
                } else {
                    DebugChoice::Skip
                }
            }
        }
    }
}

/// context の版か拡張が、debug の関数を持つと示しているか。
///
/// デスクトップの GL 4.3 以上と GLES 3.2 以上は標準で持つ。それより前の版では拡張の名前を読み、読めなければ持たないとする。
pub(super) fn offered(gl: &Current<'_>, context: ContextVersion) -> bool {
    let standard = match context {
        ContextVersion::Desktop(version, _) => version >= (4, 3),
        ContextVersion::Es(version) => version >= (3, 2),
    };
    standard
        || gl
            .extensions()
            .is_some_and(|names| names.iter().any(|name| name == EXTENSION))
}

/// 名前を GL へ送るかの門。device が 1 つ持つ。物の名前・グループの名前・マーカーに共通。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Labels {
    send: bool,
    used: bool,
}

impl Labels {
    /// debug の関数を使い、`DISCARD_HAL_LABELS` が立っていないときだけ送る。
    pub(super) fn new(debug: DebugChoice, flags: InstanceFlags) -> Self {
        let discard = flags.contains(InstanceFlags::DISCARD_HAL_LABELS);
        let used = debug == DebugChoice::Use;
        Self {
            send: used && !discard,
            used,
        }
    }

    /// debug の関数を使うか。名前を捨てる旗では変わらない。
    pub(super) fn functions_used(self) -> bool {
        self.used
    }

    /// GL へ送る NUL 終端の写しを返す。送らないときは、写しを作らずに `None`。
    ///
    /// - 前提: 名前の付く物を作る GL の呼び出しより前に呼ぶ。
    /// - エラー: 途中に NUL を含む名前は、送るかどうかに依らず `InvalidArgument`。文に名前の中身を載せない。
    pub(super) fn prepare(self, label: &str) -> Result<Option<CString>, ContractError> {
        if !self.send {
            return match label.bytes().position(|byte| byte == 0) {
                Some(position) => Err(nul_in_label(position)),
                None => Ok(None),
            };
        }
        CString::new(label)
            .map(Some)
            .map_err(|error| nul_in_label(error.nul_position()))
    }
}

/// NUL を含む名前を断るエラー。`position` は最初の NUL のバイト位置。
fn nul_in_label(position: usize) -> ContractError {
    ContractError::InvalidArgument(format!("the label contains a NUL byte at byte {position}"))
}

#[cfg(test)]
mod tests {
    use super::super::context::MarkSource;
    use super::super::simulation::{Call, EglCall, GlCall, SimulatedMarks, Simulation, When};
    use super::super::values::{GlValues, SAMPLE};
    use super::*;

    fn source(version: &'static str, simulation: Simulation) -> Arc<SimulatedMarks> {
        Arc::new(SimulatedMarks {
            simulation,
            values: GlValues {
                version: Some(version),
                extensions: &[],
                ..SAMPLE.gl
            },
        })
    }

    fn shared(source: &Arc<SimulatedMarks>) -> SharedContext {
        SharedContext::new(Arc::clone(source) as Arc<dyn MarkSource>)
    }

    /// 受け取りと有効化と current の呼び出しを、名前と引数で返す。
    fn calls(source: &SimulatedMarks) -> Vec<(Call, String)> {
        source
            .simulation
            .log()
            .into_iter()
            .filter(|logged| {
                [
                    Call::Egl(EglCall::MakeCurrent),
                    Call::Gl(GlCall::DebugMessageCallback),
                    Call::Gl(GlCall::Enable),
                ]
                .contains(&logged.call)
            })
            .map(|logged| (logged.call, logged.args))
            .collect()
    }

    fn id_of(context_calls: &[(Call, String)]) -> usize {
        let (_, args) = context_calls
            .iter()
            .find(|(call, _)| *call == Call::Gl(GlCall::DebugMessageCallback))
            .unwrap();
        args.parse().unwrap()
    }

    fn texts(logs: &[(LogKind, String)]) -> Vec<&str> {
        logs.iter().map(|(_, text)| text.as_str()).collect()
    }

    // GL-29
    #[test]
    fn the_callback_is_registered_only_with_the_flag_and_the_functions() {
        for (flags, version, registered) in [
            (InstanceFlags::VALIDATION, "4.3", true),
            (InstanceFlags::VALIDATION, "OpenGL ES 3.2", true),
            (InstanceFlags::VALIDATION, "3.3", false),
            (InstanceFlags::VALIDATION, "OpenGL ES 3.1", false),
            (InstanceFlags::DEBUG, "4.3", false),
            (InstanceFlags::empty(), "4.3", false),
        ] {
            let source = source(version, Simulation::new());
            let mut context = shared(&source);
            assert_eq!(receive_messages(&mut context, flags), Ok(()));
            let found: Vec<Call> = calls(&source).into_iter().map(|(call, _)| call).collect();
            let expected: &[Call] = match (flags == InstanceFlags::VALIDATION, registered) {
                (false, _) => &[],
                (true, false) => &[Call::Egl(EglCall::MakeCurrent)],
                (true, true) => &[
                    Call::Egl(EglCall::MakeCurrent),
                    Call::Gl(GlCall::DebugMessageCallback),
                    Call::Gl(GlCall::Enable),
                ],
            };
            assert_eq!(found, expected, "{flags:?} {version}");
            if registered {
                assert!(id_of(&calls(&source)) > 0);
                assert_eq!(calls(&source)[2].1, "0x92E0");
            }
        }
    }

    #[test]
    fn a_context_made_by_the_user_is_left_alone() {
        let source = source("4.6", Simulation::new());
        let mut context = shared(&source).made_by_user();
        assert_eq!(
            receive_messages(&mut context, InstanceFlags::VALIDATION),
            Ok(())
        );
        assert_eq!(calls(&source), []);
    }

    #[test]
    fn a_context_that_cannot_be_made_current_registers_nothing() {
        let failing = Simulation::new().failing(Call::Egl(EglCall::MakeCurrent), When::Nth(1), 1);
        let source = source("4.6", failing);
        let mut context = shared(&source);
        assert_eq!(
            receive_messages(&mut context, InstanceFlags::VALIDATION),
            Ok(())
        );
        assert!(context.debug_registration().is_none());
    }

    // GL-29
    #[test]
    fn nothing_is_enabled_when_the_ids_run_out() {
        let registry = Box::leak(Box::new(Mutex::new(Registry {
            last: usize::MAX,
            stores: BTreeMap::new(),
        })));
        let source = source("4.6", Simulation::new());
        let mut context = shared(&source);
        assert_eq!(
            receive_into(&mut context, InstanceFlags::VALIDATION, registry),
            Ok(())
        );
        assert_eq!(calls(&source).len(), 1);
        assert!(context.debug_registration().is_none());
        assert!(lock(registry).stores.is_empty());
    }

    #[test]
    fn ids_are_not_reused_after_a_registration_is_dropped() {
        let registry = Box::leak(Box::new(Mutex::new(Registry::new())));
        let first = Registration::new(registry).unwrap();
        let used = first.id.get();
        drop(first);
        assert!(!lock(registry).stores.contains_key(&used));
        assert_eq!(Registration::new(registry).unwrap().id.get(), used + 1);
    }

    // GL-29
    #[test]
    fn a_message_goes_only_to_the_context_of_its_id_until_it_is_dropped() {
        let sources = [(); 2].map(|()| source("4.6", Simulation::new()));
        let [first, second] = [&sources[0], &sources[1]].map(|source| {
            let mut context = shared(source);
            assert_eq!(
                receive_messages(&mut context, InstanceFlags::VALIDATION),
                Ok(())
            );
            context
        });
        let ids = sources.each_ref().map(|source| id_of(&calls(source)));
        assert_ne!(ids[0], ids[1]);
        deliver(ids[1], GL_DEBUG_SEVERITY_HIGH, Some(b"second"));
        // 表に無い番号と null の番号は、どこにも積まない。
        deliver(usize::MAX, GL_DEBUG_SEVERITY_HIGH, Some(b"unknown"));
        deliver(0, GL_DEBUG_SEVERITY_HIGH, Some(b"null"));
        assert_eq!(first.take_debug_messages(), []);
        assert_eq!(
            texts(&second.take_debug_messages()),
            ["GL debug message: second"]
        );
        let store = Arc::clone(&second.debug_registration().unwrap().store);
        drop(second);
        deliver(ids[1], GL_DEBUG_SEVERITY_HIGH, Some(b"late"));
        assert_eq!(store.take(), []);
    }

    // GL-29
    #[test]
    fn dropping_the_context_releases_the_registration_when_it_can_be_made_current() {
        let source = source("4.6", Simulation::new());
        let mut context = shared(&source);
        assert_eq!(
            receive_messages(&mut context, InstanceFlags::VALIDATION),
            Ok(())
        );
        let id = id_of(&calls(&source));
        drop(context);
        assert_eq!(
            calls(&source)[3..],
            [
                (Call::Egl(EglCall::MakeCurrent), String::new()),
                (Call::Gl(GlCall::DebugMessageCallback), "0".to_owned()),
            ]
        );
        assert!(!lock(&REGISTRY).stores.contains_key(&id));
    }

    // GL-29
    #[test]
    fn an_id_is_removed_even_when_the_context_cannot_be_made_current_to_release_it() {
        let failing = Simulation::new().failing(Call::Egl(EglCall::MakeCurrent), When::Nth(2), 1);
        let source = source("4.6", failing);
        let mut context = shared(&source);
        assert_eq!(
            receive_messages(&mut context, InstanceFlags::VALIDATION),
            Ok(())
        );
        let id = id_of(&calls(&source));
        drop(context);
        let released = calls(&source)
            .iter()
            .filter(|(call, _)| *call == Call::Gl(GlCall::DebugMessageCallback))
            .count();
        assert_eq!(released, 1);
        assert!(!lock(&REGISTRY).stores.contains_key(&id));
    }

    #[test]
    fn a_context_without_a_registration_is_not_made_current_when_dropped() {
        let source = source("4.6", Simulation::new());
        drop(shared(&source));
        assert_eq!(calls(&source), []);
    }

    #[test]
    fn the_severity_decides_the_log_kind() {
        let kinds = [0x9146, 0x9147, 0x9148, 0x826B, 0].map(log_kind);
        assert_eq!(
            kinds,
            [
                LogKind::Error,
                LogKind::Warning,
                LogKind::Info,
                LogKind::Verbose,
                LogKind::Warning
            ]
        );
    }

    #[test]
    fn a_missing_text_and_bad_utf8_are_kept_as_messages() {
        let registry: &'static Mutex<Registry> = &REGISTRY;
        let registration = Registration::new(registry).unwrap();
        deliver(registration.id.get(), 0x9146, None);
        deliver(registration.id.get(), 0x9146, Some(&[b'a', 0xFF]));
        assert_eq!(
            texts(&registration.store.take()),
            ["GL debug message: <none>", "GL debug message: a\u{FFFD}"]
        );
    }

    // GL-29
    #[test]
    fn dropped_messages_are_counted_under_the_gl_name() {
        let registration = Registration::new(&REGISTRY).unwrap();
        for _ in 0..=super::super::message_store::MESSAGE_LIMIT {
            deliver(registration.id.get(), 0x9146, None);
        }
        assert_eq!(
            registration.store.take()[0].1,
            "1 older GL messages were dropped"
        );
    }

    // GL-71
    #[test]
    fn labels_are_sent_only_without_the_discard_flag() {
        for bits in 0..=InstanceFlags::all().bits() {
            let flags = InstanceFlags::from_bits(bits).unwrap();
            for debug in [DebugChoice::Use, DebugChoice::Skip, DebugChoice::Refuse] {
                let discard = bits & (1 << 2) != 0;
                let sent = debug == DebugChoice::Use && !discard;
                let expected = sent.then(|| c"name".to_owned());
                let label = Labels::new(debug, flags).prepare("name");
                assert_eq!(label, Ok(expected), "{debug:?} {bits:#b}");
            }
        }
    }

    // GL-71
    #[test]
    fn a_nul_byte_is_rejected_whether_or_not_the_label_is_sent() {
        let sent = Labels {
            send: true,
            used: true,
        };
        let kept = Labels {
            send: false,
            used: false,
        };
        for (label, position) in [("\0abc", 0), ("secret\0abc", 6), ("名\0", 3), ("\0\0", 0)] {
            let error = sent.prepare(label).unwrap_err();
            assert_eq!(kept.prepare(label), Err(error.clone()), "{label:?}");
            let expected = format!("the label contains a NUL byte at byte {position}");
            assert_eq!(error, ContractError::InvalidArgument(expected), "{label:?}");
        }
        // 空の名前と ASCII でない名前は受ける。
        for label in ["", "名前", "a b\n"] {
            let text = CString::new(label).unwrap();
            assert_eq!(sent.prepare(label), Ok(Some(text)), "{label:?}");
            assert_eq!(kept.prepare(label), Ok(None), "{label:?}");
        }
    }
}
