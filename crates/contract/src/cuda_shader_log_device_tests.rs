//! カーネルの中の `printf` の文が、driver の失敗のログ（`CUDA_LOG_FILE` のファイル）に出るかを見る device の要る試験と、
//! その純粋な部品（TASK-1569 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。ログの行き先の環境変数は driver を読み込む前に決まっている必要があるので、
//! 親は試験のバイナリ自身を子のプロセスとして起こし、子の環境にだけ渡す。子は親と同じ試験を `ROLE_ENV` つきで流したもの。
//! 子は、わざと失敗するパイプラインの作成・`vprintf` を呼ぶカーネルの投入と完了の待ち・同じ失敗をこの順に行う。
//!
//! 親は、文が子の標準出力に出たこと（`printf` が動いた）と、ファイルに 1 行以上あること（ログが動いた）の両方を必須にし、
//! そのうえで文がファイルに出たかを 1 行で書き出す。出たかどうかは合否にしない。ファイルの中身とパスは出力しない。

/// カーネルが出す文。
const MARK: &str = "fandhe-shader-log-mark";
/// カーネルの入口名。
const ENTRY: &str = "shader_log_probe";
/// カーネルが文を出した後に、出力のバッファの先頭へ書く値。
const WRITTEN: u32 = 0x5a5a_a5a5;
/// 子が終わりまで進んだときに書く行。
const CHILD_DONE: &str = "shader-log child: done";

/// 子の役を渡す環境変数の名前。値は `ROLE_VALUE` だけを受け付ける。
const ROLE_ENV: &str = "FANDHE_CUDA_SHADER_LOG_ROLE";
const ROLE_VALUE: &str = "child";

/// `MARK` と改行を `vprintf` で 1 回出し、続けて `WRITTEN` を先頭の仮引数の指す先へ書く PTX のテキスト。
/// 書式に続く値は無いので、値の並びのポインタは 0 を渡す。
fn ptx() -> String {
    let format: Vec<String> = MARK
        .bytes()
        .chain([b'\n', 0])
        .map(|b| b.to_string())
        .collect();
    format!(
        "\
.version 8.0
.target sm_80
.address_size 64

.extern .func (.param .b32 func_retval0) vprintf
(
    .param .b64 vprintf_param_0,
    .param .b64 vprintf_param_1
);

.global .align 1 .b8 mark_format[{len}] = {{{bytes}}};

.visible .entry {ENTRY}(
    .param .u64 out
)
{{
    .reg .b32 %r<3>;
    .reg .b64 %rd<5>;

    ld.param.u64 %rd1, [out];
    cvta.to.global.u64 %rd2, %rd1;
    mov.u64 %rd3, mark_format;
    cvta.global.u64 %rd4, %rd3;
    {{
        .param .b64 param0;
        st.param.b64 [param0+0], %rd4;
        .param .b64 param1;
        st.param.b64 [param1+0], 0;
        .param .b32 retval0;
        call.uni (retval0), vprintf, (param0, param1);
        ld.param.b32 %r1, [retval0+0];
    }}
    mov.u32 %r2, {WRITTEN};
    st.global.u32 [%rd2], %r2;
    ret;
}}
",
        len = format.len(),
        bytes = format.join(", "),
    )
}

/// 環境変数の値の照合の失敗。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RoleError;

/// 環境変数の値（無ければ `None`）から、子として動くかを決める。知らない値は失敗にし、親として子をさらに起こさない。
fn is_child(value: Option<&str>) -> Result<bool, RoleError> {
    match value {
        None => Ok(false),
        Some(ROLE_VALUE) => Ok(true),
        Some(_) => Err(RoleError),
    }
}

/// 答えを決められない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Undecided {
    /// 子が終わりまで進んだ行が無い。
    ChildNotDone,
    /// 子の標準出力に文が無い（`printf` が動いたと言えない）。
    MarkNotPrinted,
    /// ファイルに空でない行が無い（ログが動いたと言えない）。
    LogEmpty,
}

/// 1 回の観察の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Observation {
    /// ファイルの空でない行の数。
    log_lines: usize,
    /// ファイルに文があるか。
    mark_in_log: bool,
}

/// 子の標準出力とファイルのテキストから結果を決める。2 つの前提のどちらかが欠ければ、文の有無を答えない。
fn observe(child_stdout: &str, log: &str) -> Result<Observation, Undecided> {
    if !child_stdout.contains(CHILD_DONE) {
        return Err(Undecided::ChildNotDone);
    }
    if !child_stdout.contains(MARK) {
        return Err(Undecided::MarkNotPrinted);
    }
    let log_lines = log.lines().filter(|l| !l.trim().is_empty()).count();
    if log_lines == 0 {
        return Err(Undecided::LogEmpty);
    }
    Ok(Observation {
        log_lines,
        mark_in_log: log.contains(MARK),
    })
}

mod pure_tests {
    use super::{
        CHILD_DONE, ENTRY, MARK, Observation, ROLE_VALUE, RoleError, Undecided, WRITTEN, is_child,
        observe, ptx,
    };

    fn printed() -> String {
        format!("running 1 test\n{CHILD_DONE}\n{MARK}\n")
    }

    #[test]
    fn both_answers_are_observed_when_the_two_premises_hold() {
        assert_eq!(
            observe(&printed(), "[E] first\n\n[E] second\n"),
            Ok(Observation {
                log_lines: 2,
                mark_in_log: false,
            })
        );
        assert_eq!(
            observe(&printed(), &format!("[E] first\n[I] {MARK}\n")),
            Ok(Observation {
                log_lines: 2,
                mark_in_log: true,
            })
        );
    }

    #[test]
    fn a_missing_premise_leaves_the_answer_undecided() {
        assert_eq!(observe("", "[E] x\n"), Err(Undecided::ChildNotDone));
        assert_eq!(observe(MARK, "[E] x\n"), Err(Undecided::ChildNotDone));
        assert_eq!(
            observe(CHILD_DONE, &format!("[E] x\n{MARK}\n")),
            Err(Undecided::MarkNotPrinted)
        );
        for log in ["", "\n \n"] {
            assert_eq!(observe(&printed(), log), Err(Undecided::LogEmpty));
        }
    }

    #[test]
    fn only_the_fixed_role_value_makes_a_child() {
        assert_eq!(is_child(None), Ok(false));
        assert_eq!(is_child(Some(ROLE_VALUE)), Ok(true));
        for other in ["", "parent", "child "] {
            assert_eq!(is_child(Some(other)), Err(RoleError), "{other:?}");
        }
    }

    /// PTX の書式の列を文字に戻すと、文と改行と終端になる。
    #[test]
    fn the_kernel_text_carries_the_mark_and_the_written_value() {
        let text = ptx();
        let (_, rest) = text.split_once("mark_format[").expect("array");
        let (len, rest) = rest.split_once("] = {").expect("length");
        let (list, _) = rest.split_once("};").expect("list");
        let bytes: Vec<u8> = list.split(", ").map(|b| b.parse().expect("byte")).collect();
        assert_eq!(len, bytes.len().to_string());
        assert_eq!(bytes, format!("{MARK}\n\0").as_bytes());
        assert!(text.contains(&format!(".visible .entry {ENTRY}(")));
        assert!(text.contains(&format!("mov.u32 %r2, {WRITTEN};")));
        assert_eq!(text.matches("call.uni").count(), 1);
        assert_eq!(text.matches('{').count(), text.matches('}').count());
    }
}

mod device {
    use std::fs;
    use std::io::Read as _;
    use std::path::PathBuf;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider as _, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineInput};
    use fandhe_silicon_core::memory::BufferUsage;

    use super::{CHILD_DONE, ENTRY, ROLE_ENV, ROLE_VALUE, WRITTEN, is_child, observe, ptx};
    use crate::backend_cuda::CudaDeviceProvider;
    use crate::cuda_ptx_reproduce_device_tests::{child_command, run_round};

    /// 子として起こす試験の名前（`--list` の表記）。親の試験と同じ。
    const TEST_NAME: &str =
        "cuda_shader_log_device_tests::device::printf_text_and_the_driver_error_log";
    /// 子の打ち切り。
    const CHILD_LIMIT: Duration = Duration::from_secs(60);
    /// 1 回の投入の完了を待つ上限。
    const WAIT: Duration = Duration::from_secs(10);
    /// ファイルを読む上限。
    const MAX_LOG: u64 = 1 << 20;

    /// ログのファイルを置く、この試験だけの一時のディレクトリ。落とすと、自分が作ったファイルとディレクトリだけを消す。
    struct LogDir(PathBuf);

    impl LogDir {
        fn create() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "fandhe-silicon-cuda-shader-log-{}",
                std::process::id()
            ));
            // 既にあれば失敗にして、ほかの物を使わない。
            fs::create_dir(&dir).expect("create the log directory");
            Self(dir)
        }

        fn file(&self) -> PathBuf {
            self.0.join("cuda.log")
        }
    }

    impl Drop for LogDir {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.file());
            let _ = fs::remove_dir(&self.0);
        }
    }

    /// driver の module の読み込みを 1 回失敗させる。
    fn fail_once(device: &dyn Device) {
        let compute = device.compute().expect("compute");
        let rejected = compute.create_pipeline(
            PipelineInput::Ptx {
                source: "this is not PTX",
                entry_point: ENTRY,
            },
            &BindingLayout::new(vec![0]),
        );
        assert!(
            matches!(
                &rejected,
                Err(ContractError::ArtifactRejected { kind: "module", reason, .. })
                    if reason.starts_with("cuModuleLoadData: ")
            ),
            "the broken PTX must be rejected by the driver"
        );
    }

    /// 文を出すカーネルを 1 スレッドで 1 回投入し、完了を待って、書かれた値を照らす。
    fn print_once(device: &dyn Device) {
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let out = device.memory().allocate(4, usage).expect("allocate");
        device.memory().upload(&out, 0, &[0; 4]).expect("upload");
        let pipeline = device
            .compute()
            .expect("compute")
            .create_pipeline(
                PipelineInput::Ptx {
                    source: &ptx(),
                    entry_point: ENTRY,
                },
                &BindingLayout::new(vec![0]),
            )
            .expect("pipeline");
        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        queue
            .dispatch_ex(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &out, 0)],
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            )
            .expect("dispatch");
        let token = queue.submit(encoder, &[]).expect("submit");
        queue.wait_blocking(token, Some(WAIT)).expect("wait");
        let bytes = device
            .memory()
            .download_blocking(&out, 0, 4)
            .expect("download");
        assert_eq!(bytes, WRITTEN.to_ne_bytes());
    }

    fn child() {
        let device = CudaDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Cuda,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        })
        .expect("request");
        fail_once(device.as_ref());
        print_once(device.as_ref());
        fail_once(device.as_ref());
        drop(device);
        println!("{CHILD_DONE}");
    }

    fn parent() {
        let dir = LogDir::create();
        let exe = std::env::current_exe().expect("current exe");
        let mut command = child_command(&exe, TEST_NAME, true, ROLE_ENV, ROLE_VALUE);
        command.env("CUDA_LOG_FILE", dir.file());
        let outputs = run_round(vec![command], CHILD_LIMIT).expect("child");

        // ファイルが無いときは空として扱い、`observe` が決められないと答える。
        let mut bytes = Vec::new();
        if let Ok(file) = fs::File::open(dir.file()) {
            file.take(MAX_LOG).read_to_end(&mut bytes).expect("read");
        }
        let seen = observe(&outputs[0], &String::from_utf8_lossy(&bytes))
            .expect("the round does not decide the answer");
        println!(
            "shader-log: printed=true log_lines={} mark_in_log={}",
            seen.log_lines, seen.mark_in_log
        );
    }

    #[test]
    #[ignore = "requires a CUDA device"]
    fn printf_text_and_the_driver_error_log() {
        let role = std::env::var_os(ROLE_ENV);
        let role = role.as_ref().map(|v| v.to_str().unwrap_or(""));
        if is_child(role).expect("role") {
            child();
        } else {
            parent();
        }
    }
}
