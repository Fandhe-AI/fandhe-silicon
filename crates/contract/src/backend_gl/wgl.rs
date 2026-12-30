//! GL の背後実装の WGL の側の子モジュール（Windows の target と、試験のビルド）。
//!
//! `context` と `window` は WGL と Win32 の関数を持たず、呼び出しを trait で受ける。宣言と番地の読み込みは、
//! Windows の target だけの `system` にある。`system` の作った context は、ここの `part_of` が部品にする。束ねた instance の部品の表には入るが、Windows では GL を数えないので呼ばれない。

mod context;
#[cfg(target_os = "windows")]
mod system;
#[cfg(target_os = "windows")]
pub(super) use system::part;
mod window;

use std::sync::Arc;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::GlBackendOptions;
use fandhe_silicon_core::instance_flags::InstanceFlags;

use super::adapter::GlPart;
use super::context::SharedContext;
use super::debug;
use super::message_store::{LoggedPart, MessageStore};
use crate::instance::part::BackendPart;

/// WGL の経路が開くライブラリ。先頭が GL の実装で、ほかは Win32 の関数を持つ。
const LIBRARIES: [&str; 4] = ["opengl32.dll", "gdi32.dll", "user32.dll", "kernel32.dll"];

/// `LIBRARIES` を順に開く。1 つでも開けなければ、そこで失敗にする。
fn open_libraries<L>(
    mut open: impl FnMut(&'static str) -> Result<L, String>,
) -> Result<[L; 4], ContractError> {
    let mut one = |name: &'static str| {
        open(name).map_err(|cause| {
            let step = match name {
                "opengl32.dll" => "unable to load the OpenGL library",
                _ => "unable to load a system library",
            };
            ContractError::DeviceUnavailable(format!("{step}: {name}: {cause}"))
        })
    };
    let [gl, gdi, user, kernel] = LIBRARIES;
    Ok([one(gl)?, one(gdi)?, one(user)?, one(kernel)?])
}

/// context の削除の失敗の置き場。どの instance の列挙も、旗に依らず取り出す。
#[cfg(target_os = "windows")]
static FAILURES: MessageStore = MessageStore::new("WGL");

/// 作った context か、作るまでの失敗から、デスクトップの GL の部品を作る。検証の旗があれば、context の debug のメッセージの受け取りも
/// 登録する。失敗は理由の文だけを返す（種類は束ねた側が付ける）。
///
/// 受け取りの解除は、部品の最後の持ち主が落ちるときに `SharedContext` が行う。context を持つ印の口が落ちるより前になる。
/// 部品は、`failures` に積まれた削除の失敗を列挙へ渡す。
fn part_of(
    context: Result<SharedContext, ContractError>,
    flags: InstanceFlags,
    failures: &'static MessageStore,
    options: &GlBackendOptions,
) -> Result<Arc<dyn BackendPart>, String> {
    let context = context.and_then(|mut context| {
        debug::receive_messages(&mut context, flags).map_err(|_| {
            ContractError::DeviceUnavailable(
                "unable to create OpenGL context: wglMakeCurrent failed to release the context"
                    .into(),
            )
        })?;
        Ok(context)
    });
    match context {
        Ok(context) => Ok(Arc::new(LoggedPart {
            inner: Arc::new(
                GlPart::new(context)
                    .with_debug_fns(options.debug_fns)
                    .with_fence_behavior(options.fence_behavior)
                    .on_desktop(options),
            ),
            failures,
            received: None,
        })),
        Err(ContractError::DeviceUnavailable(reason)) => Err(reason),
        Err(other) => Err(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, PoisonError};

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::instance::{
        GlDebugFns, GlFenceBehavior, Gles3MinorVersion, MemoryBudgetThresholds, ShaderLogOptions,
    };

    use super::super::context::{Held, MarkSource};
    use super::super::debug::is_registered;
    use super::super::gl::Current;
    #[cfg(feature = "sync-request")]
    use super::super::gl::call_debug_callback;
    use super::super::simulation::{Call, EglCall, GlCall, SimulatedMarks, Simulation};
    use super::super::values::{GlValues, SAMPLE};
    use super::*;
    use crate::instance::part::{AdapterPart, PartContext};
    #[cfg(feature = "sync-request")]
    use crate::instance::{BundledInstance, part::PartCtor};
    #[cfg(feature = "sync-request")]
    use fandhe_silicon_core::{
        backend_set::BackendSet,
        diagnostic_message::{DiagnosticMessage, LogKind},
        instance::{InstanceDescriptor, SyncInstance},
    };

    /// 印の口が落ちた時点の呼び出し。落ちる前は `None`。
    type AtDrop = Arc<Mutex<Option<Vec<(Call, String)>>>>;

    /// 部品を作った結果と、落とすまでの呼び出しを見るための印の口。WGL の context とウィンドウを持つ型の代わり。
    struct Source {
        marks: Arc<SimulatedMarks>,
        /// 立てると、受け取りを登録した後は current から外せなかったことにする。
        stuck: bool,
        at_drop: AtDrop,
    }

    impl MarkSource for Source {
        fn release_failed(&self) -> bool {
            self.stuck && !callbacks(&self.marks).is_empty()
        }

        fn mark(&self, turn: &Held<'_>) -> Result<Current<'_>, String> {
            self.marks.mark(turn)
        }
    }

    impl Drop for Source {
        fn drop(&mut self) {
            let calls = calls(&self.marks);
            *self.at_drop.lock().unwrap_or_else(PoisonError::into_inner) = Some(calls);
        }
    }

    /// current・有効化・受け取りの登録の呼び出しを、名前と引数で返す。
    fn calls(marks: &SimulatedMarks) -> Vec<(Call, String)> {
        let watched = [
            Call::Egl(EglCall::MakeCurrent),
            Call::Gl(GlCall::DebugMessageCallback),
            Call::Gl(GlCall::Enable),
        ];
        let log = marks.simulation.log().into_iter();
        log.filter(|logged| watched.contains(&logged.call))
            .map(|logged| (logged.call, logged.args))
            .collect()
    }

    /// 受け取りの登録と解除に渡した番号。
    fn callbacks(marks: &SimulatedMarks) -> Vec<usize> {
        let calls = calls(marks).into_iter();
        calls
            .filter(|(call, _)| *call == Call::Gl(GlCall::DebugMessageCallback))
            .map(|(_, id)| id.parse().unwrap())
            .collect()
    }

    fn source(stuck: bool) -> (Source, Arc<SimulatedMarks>) {
        source_named(stuck, SAMPLE.gl.renderer)
    }

    /// GPU の名前を指定する `source`。
    fn source_named(stuck: bool, renderer: Option<&'static str>) -> (Source, Arc<SimulatedMarks>) {
        let marks = Arc::new(SimulatedMarks {
            simulation: Simulation::new(),
            values: GlValues {
                version: Some("4.6"),
                extensions: &[],
                renderer,
                ..SAMPLE.gl
            },
        });
        let source = Source {
            marks: Arc::clone(&marks),
            stuck,
            at_drop: Arc::default(),
        };
        (source, marks)
    }

    fn leaked_store() -> &'static MessageStore {
        Box::leak(Box::new(MessageStore::new("WGL")))
    }

    // GL-31
    #[cfg(feature = "sync-request")]
    #[test]
    fn a_wgl_part_hands_over_the_deletion_warnings_with_or_without_the_validation_flag() {
        for flags in [
            InstanceFlags::empty(),
            InstanceFlags::DEBUG,
            InstanceFlags::VALIDATION,
        ] {
            let failures = leaked_store();
            failures.warn("wglDeleteContext failed: x".to_owned());
            let (source, _marks) = source(false);
            let shared = SharedContext::new(Arc::new(source));
            let part = part_of(Ok(shared), flags, failures, &GlBackendOptions::default())
                .map_err(drop)
                .unwrap();
            let warning = (LogKind::Warning, "wglDeleteContext failed: x".to_owned());
            assert_eq!(part.take_logs(), [warning], "{flags:?}");
            assert_eq!(part.take_logs(), [], "{flags:?}");
        }
    }

    // GL-40
    #[test]
    fn a_wgl_part_registers_the_debug_callback_once_and_releases_it_before_the_context_goes() {
        let (source, marks) = source(false);
        let at_drop = Arc::clone(&source.at_drop);
        let shared = SharedContext::new(Arc::new(source));
        let part = part_of(
            Ok(shared),
            InstanceFlags::VALIDATION,
            leaked_store(),
            &GlBackendOptions::default(),
        )
        .map_err(drop)
        .unwrap();
        let [id] = callbacks(&marks)[..] else {
            panic!("{:?}", callbacks(&marks));
        };
        assert!(id != 0 && is_registered(id));
        assert_eq!(*at_drop.lock().unwrap(), None);

        drop(part);
        let seen = at_drop.lock().unwrap().take().unwrap();
        assert_eq!(
            seen[seen.len() - 2..],
            [
                (Call::Egl(EglCall::MakeCurrent), String::new()),
                (Call::Gl(GlCall::DebugMessageCallback), "0".to_owned()),
            ]
        );
        assert!(!is_registered(id));
    }

    #[test]
    fn a_wgl_part_without_the_validation_flag_registers_nothing() {
        for flags in [InstanceFlags::empty(), InstanceFlags::DEBUG] {
            let (source, marks) = source(false);
            let part = part_of(
                Ok(SharedContext::new(Arc::new(source))),
                flags,
                leaked_store(),
                &GlBackendOptions::default(),
            )
            .map_err(drop)
            .unwrap();
            drop(part);
            assert_eq!(calls(&marks), [], "{flags:?}");
        }
    }

    // GL-40
    #[test]
    fn a_wgl_context_that_is_not_released_after_registering_gives_no_part() {
        let (source, marks) = source(true);
        let shared = SharedContext::new(Arc::new(source));
        let reason = part_of(
            Ok(shared),
            InstanceFlags::VALIDATION,
            leaked_store(),
            &GlBackendOptions::default(),
        )
        .map(drop)
        .unwrap_err();
        assert_eq!(
            reason,
            "unable to create OpenGL context: wglMakeCurrent failed to release the context"
        );
        let [id] = callbacks(&marks)[..] else {
            panic!("{:?}", callbacks(&marks));
        };
        assert!(!is_registered(id));
    }

    #[test]
    fn a_wgl_context_that_is_not_created_gives_its_reason_without_a_part() {
        let failure = ContractError::DeviceUnavailable("no window".into());
        let reason = part_of(
            Err(failure),
            InstanceFlags::VALIDATION,
            leaked_store(),
            &GlBackendOptions::default(),
        )
        .map(drop)
        .unwrap_err();
        assert_eq!(reason, "no window");
    }

    #[cfg(feature = "sync-request")]
    #[test]
    fn a_gl_debug_message_of_a_wgl_part_reaches_the_enumeration_once() {
        let (source, marks) = source(false);
        let part = part_of(
            Ok(SharedContext::new(Arc::new(source))),
            InstanceFlags::VALIDATION,
            leaked_store(),
            &GlBackendOptions::default(),
        )
        .map_err(drop)
        .unwrap();
        call_debug_callback(0x9146, 3, Some(b"bad"), callbacks(&marks)[0]);
        let ctor = move |_: &InstanceDescriptor| Ok(Arc::clone(&part));
        let mut descriptor = InstanceDescriptor::default();
        descriptor.backends = BackendSet::GL;
        let parts = [(BackendKind::Gl, &ctor as &PartCtor)];
        let instance = BundledInstance::from_parts(&descriptor, BackendSet::GL, &parts).unwrap();
        let messages = instance.enumerate_adapters().unwrap().messages;
        assert_eq!(
            messages,
            [DiagnosticMessage::from_log(
                BackendKind::Gl,
                LogKind::Error,
                "GL debug message: bad"
            )]
        );
        assert!(instance.enumerate_adapters().unwrap().messages.is_empty());
    }

    // TASK-2609
    #[test]
    fn a_wgl_part_warns_when_a_gles_minor_version_is_specified() {
        for (version, expected) in [
            (Gles3MinorVersion::Automatic, false),
            (Gles3MinorVersion::Version0, true),
            (Gles3MinorVersion::Version2, true),
        ] {
            let (source, _) = source(false);
            let shared = SharedContext::new(Arc::new(source));
            let mut options = GlBackendOptions::default();
            options.gles_minor_version = version;
            let part = part_of(Ok(shared), InstanceFlags::empty(), leaked_store(), &options)
                .map_err(drop)
                .unwrap();
            let warnings = part.adapters().unwrap().warnings;
            let warned = "Ignoring specified GLES minor version as OpenGL is used";
            assert_eq!(
                warnings.iter().any(|w| w == warned),
                expected,
                "{version:?}"
            );
        }
    }

    /// `adapter` に、compute だけの device を作らせる。
    fn create_compute(adapter: &dyn AdapterPart) -> Result<Box<dyn Device>, ContractError> {
        let request = DeviceRequest {
            backend: BackendKind::Gl,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let context = PartContext {
            flags: InstanceFlags::empty(),
            memory_budget_thresholds: MemoryBudgetThresholds::default(),
            shader_log: ShaderLogOptions::default(),
        };
        adapter.create_device(request, context)
    }

    // TASK-2609
    #[test]
    fn an_auto_finish_fence_opens_no_device() {
        let (source, _) = source(false);
        let shared = SharedContext::new(Arc::new(source));
        let mut options = GlBackendOptions::default();
        options.fence_behavior = GlFenceBehavior::AutoFinish;
        let part = part_of(Ok(shared), InstanceFlags::empty(), leaked_store(), &options)
            .map_err(drop)
            .unwrap();
        let adapters = part.adapters().unwrap().adapters;
        assert_eq!(adapters.len(), 1);
        assert_eq!(
            create_compute(&*adapters[0]).err(),
            Some(ContractError::Unsupported {
                op: "request(GL auto finish fence)",
                backend: BackendKind::Gl,
            })
        );
    }

    // TASK-2609
    #[test]
    fn forced_debug_functions_open_no_device_on_mali_or_an_unnamed_gpu() {
        for renderer in [Some("Mali-G78"), None] {
            let (source, _) = source_named(false, renderer);
            let shared = SharedContext::new(Arc::new(source));
            let mut options = GlBackendOptions::default();
            options.debug_fns = GlDebugFns::ForceEnabled;
            let part = part_of(Ok(shared), InstanceFlags::empty(), leaked_store(), &options)
                .map_err(drop)
                .unwrap();
            let adapters = part.adapters().unwrap().adapters;
            assert_eq!(adapters.len(), 1, "{renderer:?}");
            assert_eq!(
                create_compute(&*adapters[0]).err(),
                Some(ContractError::Unsupported {
                    op: "request(forced GL debug functions)",
                    backend: BackendKind::Gl,
                }),
                "{renderer:?}"
            );
        }
    }

    // GL-32
    #[test]
    fn a_library_that_is_not_opened_is_reported_by_name() {
        assert_eq!(open_libraries(Ok).unwrap(), LIBRARIES);
        for (missing, step) in [
            ("opengl32.dll", "unable to load the OpenGL library"),
            ("user32.dll", "unable to load a system library"),
        ] {
            let failure = open_libraries(|name| match name == missing {
                true => Err("not found".into()),
                false => Ok(name),
            })
            .unwrap_err();
            let ContractError::DeviceUnavailable(text) = failure else {
                panic!("{failure:?}");
            };
            assert!(text.starts_with(step) && text.contains(missing), "{text}");
        }
    }
}
