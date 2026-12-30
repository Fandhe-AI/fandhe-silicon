//! EGL の context の作り方の選び（TASK-2599 のポインタ）。
//!
//! EGL の関数もネイティブのポインタも持たない。版・拡張・instance の旗から、デスクトップの GL と GLES のどちらを
//! どの属性で作るかと、失敗のときの作り直しを決める。呼び出しは `ContextCalls` を通す。

#![forbid(unsafe_code)]

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::instance::Gles3MinorVersion;
use fandhe_silicon_core::instance_flags::InstanceFlags;

const EGL_BAD_ATTRIBUTE: i32 = 0x3004;
const EGL_BAD_CONFIG: i32 = 0x3005;
const EGL_BAD_MATCH: i32 = 0x3009;
const EGL_NONE: i32 = 0x3038;
const EGL_HEIGHT: i32 = 0x3056;
const EGL_WIDTH: i32 = 0x3057;
/// `EGL_CONTEXT_MAJOR_VERSION`。GLES では `EGL_CONTEXT_CLIENT_VERSION` と同じ番号。
const EGL_CONTEXT_MAJOR_VERSION: i32 = 0x3098;
const EGL_CONTEXT_MINOR_VERSION: i32 = 0x30FB;
const EGL_CONTEXT_OPENGL_ROBUST_ACCESS: i32 = 0x31B2;
const EGL_CONTEXT_OPENGL_ROBUST_ACCESS_EXT: i32 = 0x30BF;
const EGL_CONTEXT_OPENGL_DEBUG: i32 = 0x31B0;
const EGL_CONTEXT_FLAGS_KHR: i32 = 0x30FC;
const EGL_CONTEXT_OPENGL_DEBUG_BIT_KHR: i32 = 0x1;
const EGL_TRUE: i32 = 1;

/// surface を持たずに current にできない display で作る、1×1 の pbuffer の属性。
pub(super) const PBUFFER_ATTRIBUTES: [i32; 5] = [EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE];

/// EGL の版と display の拡張から、context を current にするのに pbuffer の surface が要るかを決める。
pub(super) fn needs_pbuffer(version: (i32, i32), display_extensions: &str) -> bool {
    version < (1, 5) && !has(display_extensions, "EGL_KHR_surfaceless_context")
}

/// context を作る client API。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ClientApi {
    /// デスクトップの GL。
    Desktop,
    /// GLES。
    Es,
}

/// robust access の求め方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Robustness {
    /// EGL 1.5 の属性。
    Core,
    /// `EGL_EXT_create_context_robustness` の属性。
    Extension,
    /// 求めない。
    Off,
}

/// 作り方の判断に使う、display の事実。
#[derive(Debug, Clone, Copy)]
pub(super) struct DisplayFacts<'a> {
    /// EGL の版（major・minor）。
    pub(super) version: (i32, i32),
    /// display の拡張の文字列（空白区切り）。
    pub(super) display_extensions: &'a str,
    /// display なしで読んだ拡張の文字列（空白区切り。読めなければ空）。
    pub(super) client_extensions: &'a str,
    /// `EGL_CLIENT_APIS` の文字列（空白区切り。版が 1.4 未満で読まないときは空）。
    pub(super) client_apis: &'a str,
}

/// context を作る EGL の呼び出し。失敗は `eglGetError` の番号。
pub(super) trait ContextCalls {
    /// 作った context のハンドル。破棄は呼び手が持つ。作成が成功するのは 1 回だけなので、残る context は無い。
    type Context;

    /// このスレッドの、以後の作成の対象の client API を `api` にする。
    fn bind_api(&self, api: ClientApi) -> Result<(), i32>;

    /// `attributes`（名前と値の組の後に `EGL_NONE`）で context を作る。
    fn create_context(&self, attributes: &[i32]) -> Result<Self::Context, i32>;
}

/// GLES の context の属性に足す minor の版。指定しないときは `None`。
///
/// 対応を持たない指定は、別の版に読み替えず `DeviceUnavailable` にする。
pub(super) fn es_minor(version: Gles3MinorVersion) -> Result<Option<i32>, ContractError> {
    match version {
        Gles3MinorVersion::Automatic => Ok(None),
        Gles3MinorVersion::Version0 => Ok(Some(0)),
        Gles3MinorVersion::Version2 => Ok(Some(2)),
        _ => Err(ContractError::DeviceUnavailable(
            "unsupported GLES minor version".into(),
        )),
    }
}

/// 作った context と、その作り方。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Created<C> {
    pub(super) context: C,
    pub(super) api: ClientApi,
    pub(super) robustness: Robustness,
    /// debug の context を求めて作ったか。
    pub(super) debug: bool,
}

/// context を作れなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ContextFailure {
    /// EGL が 1.5 未満で、全部の関数の番地を引ける拡張が display にも client にも無い。
    NoProcAddresses,
    /// どの API でも作れなかった。中は `eglGetError` の番号。デスクトップの GL を試していなければ `desktop` は `None`。
    Creation { desktop: Option<i32>, es: i32 },
}

impl From<ContextFailure> for ContractError {
    fn from(failure: ContextFailure) -> Self {
        Self::DeviceUnavailable(match failure {
            ContextFailure::NoProcAddresses => concat!(
                "unable to create OpenGL or GLES 3.x context: ",
                "EGL is older than 1.5 and no get_all_proc_addresses extension is offered, ",
                "so GL functions are not looked up with eglGetProcAddress"
            )
            .into(),
            ContextFailure::Creation { desktop, es } => {
                let desktop = desktop.map_or_else(
                    || "not offered".to_owned(),
                    |code| format!("eglGetError {code:#06X}"),
                );
                format!(
                    "unable to create OpenGL or GLES 3.x context: OpenGL: {desktop}, \
                    OpenGL ES: eglGetError {es:#06X}"
                )
            }
        })
    }
}

fn has(list: &str, name: &str) -> bool {
    list.split_ascii_whitespace().any(|listed| listed == name)
}

impl DisplayFacts<'_> {
    /// EGL が 1.5 以上か、全部の関数の番地を引ける拡張が display か client にあるか。
    fn looks_up_core_functions(&self) -> bool {
        self.version >= (1, 5)
            || has(self.display_extensions, "EGL_KHR_get_all_proc_addresses")
            || has(
                self.client_extensions,
                "EGL_KHR_client_get_all_proc_addresses",
            )
    }

    fn offers_desktop(&self) -> bool {
        self.version >= (1, 4) && has(self.client_apis, "OpenGL")
    }

    fn robustness_extension(&self) -> bool {
        has(self.display_extensions, "EGL_EXT_create_context_robustness")
    }

    /// 最初に試す robust access の求め方。
    fn robustness(&self) -> Robustness {
        if self.version >= (1, 5) {
            Robustness::Core
        } else if self.robustness_extension() {
            Robustness::Extension
        } else {
            Robustness::Off
        }
    }

    /// `robustness` で作れなかったときに次に試す求め方。
    fn after(&self, robustness: Robustness) -> Option<Robustness> {
        match robustness {
            Robustness::Core if self.robustness_extension() => Some(Robustness::Extension),
            Robustness::Core | Robustness::Extension => Some(Robustness::Off),
            Robustness::Off => None,
        }
    }

    /// 属性の並びと、debug の context を求めるか。`es_minor` は GLES の属性にだけ足す。
    fn attributes(
        &self,
        api: ClientApi,
        robustness: Robustness,
        flags: InstanceFlags,
        es_minor: Option<i32>,
    ) -> (Vec<i32>, bool) {
        let mut attributes = match api {
            ClientApi::Desktop => {
                vec![EGL_CONTEXT_MAJOR_VERSION, 3, EGL_CONTEXT_MINOR_VERSION, 3]
            }
            ClientApi::Es => {
                let mut es = vec![EGL_CONTEXT_MAJOR_VERSION, 3];
                es.extend(
                    es_minor
                        .into_iter()
                        .flat_map(|minor| [EGL_CONTEXT_MINOR_VERSION, minor]),
                );
                es
            }
        };
        let mut debug = false;
        if flags.contains(InstanceFlags::DEBUG) {
            if self.version >= (1, 5) {
                attributes.extend([EGL_CONTEXT_OPENGL_DEBUG, EGL_TRUE]);
                debug = true;
            } else if has(self.display_extensions, "EGL_KHR_create_context") {
                attributes.extend([EGL_CONTEXT_FLAGS_KHR, EGL_CONTEXT_OPENGL_DEBUG_BIT_KHR]);
                debug = true;
            }
        }
        match robustness {
            Robustness::Core => attributes.extend([EGL_CONTEXT_OPENGL_ROBUST_ACCESS, EGL_TRUE]),
            Robustness::Extension => {
                attributes.extend([EGL_CONTEXT_OPENGL_ROBUST_ACCESS_EXT, EGL_TRUE]);
            }
            Robustness::Off => {}
        }
        attributes.push(EGL_NONE);
        (attributes, debug)
    }
}

/// `api` の context を、robust access の求め方を弱めながら作る。失敗は最後の番号。
fn create_for<C: ContextCalls>(
    calls: &C,
    facts: DisplayFacts<'_>,
    api: ClientApi,
    flags: InstanceFlags,
    es_minor: Option<i32>,
) -> Result<Created<C::Context>, i32> {
    calls.bind_api(api)?;
    let mut robustness = facts.robustness();
    loop {
        let (attributes, debug) = facts.attributes(api, robustness, flags, es_minor);
        let code = match calls.create_context(&attributes) {
            Ok(context) => {
                return Ok(Created {
                    context,
                    api,
                    robustness,
                    debug,
                });
            }
            Err(code) => code,
        };
        // 作り直すのは、robust access を求めたことが原因になりうる番号だけ。
        let retried = matches!(code, EGL_BAD_ATTRIBUTE | EGL_BAD_MATCH | EGL_BAD_CONFIG);
        robustness = facts.after(robustness).filter(|_| retried).ok_or(code)?;
    }
}

/// デスクトップの GL 3.3 の context を先に作り、作れなければ GLES 3 の context を作る。
///
/// `es_minor` は GLES の context に求める minor の版で、作り直しでも同じ値を使う。
/// `looks_up_core_functions` が偽の display では、どの呼び出しもせずに失敗する。
pub(super) fn create_context<C: ContextCalls>(
    calls: &C,
    facts: DisplayFacts<'_>,
    flags: InstanceFlags,
    es_minor: Option<i32>,
) -> Result<Created<C::Context>, ContextFailure> {
    if !facts.looks_up_core_functions() {
        return Err(ContextFailure::NoProcAddresses);
    }
    let mut desktop = None;
    if facts.offers_desktop() {
        match create_for(calls, facts, ClientApi::Desktop, flags, es_minor) {
            Ok(created) => return Ok(created),
            Err(code) => desktop = Some(code),
        }
    }
    create_for(calls, facts, ClientApi::Es, flags, es_minor)
        .map_err(|es| ContextFailure::Creation { desktop, es })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;

    const EGL_BAD_ALLOC: i32 = 0x3003;

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Call {
        Bind(ClientApi),
        Create(Vec<i32>),
    }

    /// 呼び出しを控え、`create` の答えを前から返す。答えが尽きた後は成功。
    #[derive(Default)]
    struct Scripted {
        calls: RefCell<Vec<Call>>,
        answers: RefCell<VecDeque<Result<(), i32>>>,
        refused_apis: Vec<ClientApi>,
    }

    impl Scripted {
        fn answering(answers: &[Result<(), i32>]) -> Self {
            Self {
                answers: RefCell::new(answers.iter().copied().collect()),
                ..Self::default()
            }
        }
    }

    impl ContextCalls for Scripted {
        type Context = ();

        fn bind_api(&self, api: ClientApi) -> Result<(), i32> {
            self.calls.borrow_mut().push(Call::Bind(api));
            if self.refused_apis.contains(&api) {
                return Err(EGL_BAD_ALLOC);
            }
            Ok(())
        }

        fn create_context(&self, attributes: &[i32]) -> Result<(), i32> {
            self.calls
                .borrow_mut()
                .push(Call::Create(attributes.to_vec()));
            self.answers.borrow_mut().pop_front().unwrap_or(Ok(()))
        }
    }

    const DESKTOP_33: [i32; 4] = [0x3098, 3, 0x30FB, 3];
    const ES_3: [i32; 2] = [0x3098, 3];
    const CORE: [i32; 2] = [0x31B2, 1];
    const EXT: [i32; 2] = [0x30BF, 1];

    fn created(parts: &[&[i32]]) -> Call {
        let mut attributes = parts.concat();
        attributes.push(EGL_NONE);
        Call::Create(attributes)
    }

    fn facts(version: (i32, i32), display_extensions: &'static str) -> DisplayFacts<'static> {
        DisplayFacts {
            version,
            display_extensions,
            client_extensions: "",
            client_apis: "OpenGL OpenGL_ES",
        }
    }

    fn outcome(
        created: Result<Created<()>, ContextFailure>,
    ) -> Result<(ClientApi, Robustness, bool), ContextFailure> {
        created.map(|created| (created.api, created.robustness, created.debug))
    }

    // GL-26
    #[test]
    fn a_pbuffer_is_needed_only_without_a_way_to_go_surfaceless() {
        assert!(needs_pbuffer((1, 4), ""));
        assert!(needs_pbuffer((1, 4), "EGL_KHR_surfaceless_context_x"));
        assert!(!needs_pbuffer((1, 4), "EGL_KHR_surfaceless_context"));
        assert!(!needs_pbuffer((1, 5), ""));
    }

    // GL-25
    #[test]
    fn without_a_way_to_look_up_the_functions_nothing_is_called() {
        let calls = Scripted::default();
        let old = facts((1, 4), "EGL_KHR_create_context");
        let failure = create_context(&calls, old, InstanceFlags::empty(), None).unwrap_err();
        assert_eq!(failure, ContextFailure::NoProcAddresses);
        assert_eq!(*calls.calls.borrow(), []);
        let error = ContractError::from(failure);
        assert!(matches!(error, ContractError::DeviceUnavailable(_)));
        let text = error.to_string();
        assert!(text.contains("eglGetProcAddress"), "{text}");

        for (version, display, client) in [
            ((1, 5), "", ""),
            ((1, 4), "EGL_KHR_get_all_proc_addresses", ""),
            ((1, 4), "", "EGL_KHR_client_get_all_proc_addresses"),
        ] {
            let facts = DisplayFacts {
                client_extensions: client,
                ..facts(version, display)
            };
            let calls = Scripted::default();
            create_context(&calls, facts, InstanceFlags::empty(), None).unwrap();
        }
    }

    // GL-21・GL-22
    #[test]
    fn desktop_gl_is_tried_first_and_gles_after_it_fails() {
        let calls = Scripted::default();
        let flags = InstanceFlags::empty();
        let first = create_context(&calls, facts((1, 5), ""), flags, None);
        assert_eq!(
            outcome(first),
            Ok((ClientApi::Desktop, Robustness::Core, false))
        );
        assert_eq!(
            *calls.calls.borrow(),
            [
                Call::Bind(ClientApi::Desktop),
                created(&[&DESKTOP_33, &CORE])
            ]
        );

        let calls = Scripted::answering(&[Err(EGL_BAD_ALLOC)]);
        let second = create_context(&calls, facts((1, 5), ""), flags, None);
        assert_eq!(
            outcome(second),
            Ok((ClientApi::Es, Robustness::Core, false))
        );
        assert_eq!(
            *calls.calls.borrow(),
            [
                Call::Bind(ClientApi::Desktop),
                created(&[&DESKTOP_33, &CORE]),
                Call::Bind(ClientApi::Es),
                created(&[&ES_3, &CORE]),
            ]
        );

        // client API に `OpenGL` が無いか、版が 1.4 未満なら、デスクトップの GL は試さない。
        for (version, apis) in [((1, 5), "OpenGL_ES OpenVG"), ((1, 3), "OpenGL OpenGL_ES")] {
            let facts = DisplayFacts {
                client_apis: apis,
                client_extensions: "EGL_KHR_client_get_all_proc_addresses",
                ..facts(version, "")
            };
            let calls = Scripted::default();
            let made = create_context(&calls, facts, flags, None).unwrap();
            assert_eq!(made.api, ClientApi::Es);
            assert_eq!(calls.calls.borrow()[0], Call::Bind(ClientApi::Es));
        }

        // API を選べなければ、その API の context は作らない。
        let calls = Scripted {
            refused_apis: vec![ClientApi::Desktop],
            ..Scripted::default()
        };
        let made = create_context(&calls, facts((1, 5), ""), flags, None).unwrap();
        assert_eq!(made.api, ClientApi::Es);
        assert_eq!(calls.calls.borrow()[1], Call::Bind(ClientApi::Es));
    }

    // GL-23
    #[test]
    fn robust_access_falls_back_only_after_the_listed_errors() {
        let es_only = |version, extensions| DisplayFacts {
            client_apis: "OpenGL_ES",
            client_extensions: "EGL_KHR_client_get_all_proc_addresses",
            ..facts(version, extensions)
        };
        let ext = "EGL_EXT_create_context_robustness";
        let cases: [(DisplayFacts<'_>, &[&[i32]], Robustness); 4] = [
            (es_only((1, 5), ext), &[&CORE, &EXT, &[]], Robustness::Off),
            (es_only((1, 5), ""), &[&CORE, &[]], Robustness::Off),
            (es_only((1, 4), ext), &[&EXT, &[]], Robustness::Off),
            (es_only((1, 4), ""), &[&[]], Robustness::Off),
        ];
        for code in [EGL_BAD_ATTRIBUTE, EGL_BAD_MATCH, EGL_BAD_CONFIG] {
            for (facts, tried, last) in cases {
                let failures = vec![Err(code); tried.len() - 1];
                let calls = Scripted::answering(&failures);
                let made = create_context(&calls, facts, InstanceFlags::empty(), None).unwrap();
                assert_eq!(made.robustness, last);
                let mut expected = vec![Call::Bind(ClientApi::Es)];
                expected.extend(tried.iter().map(|robust| created(&[&ES_3, robust])));
                assert_eq!(*calls.calls.borrow(), expected);
            }
        }
        // 途中の求め方で作れれば、そこで終わる。
        let calls = Scripted::answering(&[Err(EGL_BAD_MATCH)]);
        let made =
            create_context(&calls, es_only((1, 5), ext), InstanceFlags::empty(), None).unwrap();
        assert_eq!(made.robustness, Robustness::Extension);
        // 弱めても同じ番号なら、そこで失敗する。
        let calls = Scripted::answering(&[Err(EGL_BAD_MATCH); 3]);
        let failure = create_context(&calls, es_only((1, 5), ext), InstanceFlags::empty(), None);
        assert_eq!(
            outcome(failure),
            Err(ContextFailure::Creation {
                desktop: None,
                es: EGL_BAD_MATCH
            })
        );
        assert_eq!(calls.calls.borrow().len(), 4);
    }

    // GL-23
    #[test]
    fn another_error_is_not_retried() {
        let calls = Scripted::answering(&[Err(EGL_BAD_ALLOC), Err(EGL_BAD_ALLOC)]);
        let failure = create_context(&calls, facts((1, 5), ""), InstanceFlags::empty(), None);
        assert_eq!(
            outcome(failure),
            Err(ContextFailure::Creation {
                desktop: Some(EGL_BAD_ALLOC),
                es: EGL_BAD_ALLOC
            })
        );
        assert_eq!(calls.calls.borrow().len(), 4);
    }

    // GL-23
    #[test]
    fn desktop_gl_is_retried_without_robust_access_before_gles_is_tried() {
        let flags = InstanceFlags::empty();
        let calls = Scripted::answering(&[Err(EGL_BAD_MATCH)]);
        let made = create_context(&calls, facts((1, 5), ""), flags, None);
        assert_eq!(
            outcome(made),
            Ok((ClientApi::Desktop, Robustness::Off, false))
        );
        let desktop = [
            Call::Bind(ClientApi::Desktop),
            created(&[&DESKTOP_33, &CORE]),
            created(&[&DESKTOP_33]),
        ];
        assert_eq!(*calls.calls.borrow(), desktop);

        let calls = Scripted::answering(&[Err(EGL_BAD_MATCH); 2]);
        let made = create_context(&calls, facts((1, 5), ""), flags, None);
        assert_eq!(outcome(made), Ok((ClientApi::Es, Robustness::Core, false)));
        let es = [Call::Bind(ClientApi::Es), created(&[&ES_3, &CORE])];
        assert_eq!(*calls.calls.borrow(), [&desktop[..], &es[..]].concat());
    }

    // GL-24
    #[test]
    fn a_debug_context_is_asked_for_in_the_way_the_display_offers() {
        let cases: [((i32, i32), &str, &[i32]); 3] = [
            ((1, 5), "", &[0x31B0, 1]),
            (
                (1, 4),
                "EGL_KHR_create_context EGL_KHR_get_all_proc_addresses",
                &[0x30FC, 1],
            ),
            ((1, 4), "EGL_KHR_get_all_proc_addresses", &[]),
        ];
        for (version, extensions, asked) in cases {
            let calls = Scripted::default();
            let made = create_context(
                &calls,
                facts(version, extensions),
                InstanceFlags::DEBUG,
                None,
            )
            .unwrap();
            assert_eq!(made.debug, !asked.is_empty());
            let robust: &[i32] = if version >= (1, 5) { &CORE } else { &[] };
            assert_eq!(
                calls.calls.borrow()[1],
                created(&[&DESKTOP_33, asked, robust])
            );
            // 旗が無ければ、求めない。
            let calls = Scripted::default();
            let made = create_context(
                &calls,
                facts(version, extensions),
                InstanceFlags::empty(),
                None,
            );
            assert!(!made.unwrap().debug);
            assert_eq!(calls.calls.borrow()[1], created(&[&DESKTOP_33, robust]));
        }
    }

    // GL-25
    #[test]
    fn when_neither_api_gives_a_context_both_errors_are_reported() {
        let calls = Scripted::answering(&[Err(EGL_BAD_ALLOC), Err(0x3000)]);
        let failure = create_context(&calls, facts((1, 5), ""), InstanceFlags::empty(), None);
        let text = ContractError::from(failure.unwrap_err()).to_string();
        for part in [
            "unable to create OpenGL or GLES 3.x context",
            "0x3003",
            "0x3000",
        ] {
            assert!(text.contains(part), "{text}");
        }
    }

    // TASK-2609
    #[test]
    fn the_minor_version_follows_the_major_only_in_the_gles_attributes() {
        const ES_30: [i32; 4] = [0x3098, 3, 0x30FB, 0];
        const ES_32: [i32; 4] = [0x3098, 3, 0x30FB, 2];
        let flags = InstanceFlags::empty();
        let gles = DisplayFacts {
            client_apis: "OpenGL_ES",
            ..facts((1, 5), "")
        };
        let cases: [(Option<i32>, &[i32]); 3] =
            [(None, &ES_3), (Some(0), &ES_30), (Some(2), &ES_32)];
        for (minor, es) in cases {
            let calls = Scripted::default();
            create_context(&calls, gles, flags, minor).unwrap();
            assert_eq!(calls.calls.borrow()[1], created(&[es, &CORE]));

            // デスクトップの GL の属性は、どの指定でも同じ。
            let calls = Scripted::default();
            create_context(&calls, facts((1, 5), ""), flags, minor).unwrap();
            assert_eq!(calls.calls.borrow()[1], created(&[&DESKTOP_33, &CORE]));

            // デスクトップの GL で作れずに GLES へ進むと、GLES の属性にだけ入る。
            let calls = Scripted::answering(&[Err(EGL_BAD_ALLOC)]);
            create_context(&calls, facts((1, 5), ""), flags, minor).unwrap();
            assert_eq!(calls.calls.borrow()[1], created(&[&DESKTOP_33, &CORE]));
            assert_eq!(calls.calls.borrow()[3], created(&[es, &CORE]));
        }
    }

    // TASK-2609
    #[test]
    fn the_minor_version_stays_in_every_retry_and_is_never_dropped() {
        const ES_32: [i32; 4] = [0x3098, 3, 0x30FB, 2];
        const DEBUG: [i32; 2] = [0x31B0, 1];
        let gles = DisplayFacts {
            client_apis: "OpenGL_ES",
            ..facts((1, 5), "EGL_EXT_create_context_robustness")
        };
        let calls = Scripted::answering(&[Err(EGL_BAD_MATCH); 3]);
        let failure = create_context(&calls, gles, InstanceFlags::DEBUG, Some(2));
        assert_eq!(
            outcome(failure),
            Err(ContextFailure::Creation {
                desktop: None,
                es: EGL_BAD_MATCH
            })
        );
        let tried: [&[i32]; 3] = [&CORE, &EXT, &[]];
        let mut expected = vec![Call::Bind(ClientApi::Es)];
        expected.extend(tried.map(|robust| created(&[&ES_32, &DEBUG, robust])));
        assert_eq!(*calls.calls.borrow(), expected);
    }

    // TASK-2609
    #[test]
    fn each_minor_version_choice_gives_its_attribute_value() {
        for (version, value) in [
            (Gles3MinorVersion::Automatic, None),
            (Gles3MinorVersion::Version0, Some(0)),
            (Gles3MinorVersion::Version2, Some(2)),
        ] {
            assert_eq!(es_minor(version), Ok(value), "{version:?}");
        }
    }
}
