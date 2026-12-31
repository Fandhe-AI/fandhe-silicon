//! 不正なカーネルを種類ごとに 1 つ流し、検証の報告が出るかを調べる、device の要る試験（TASK-1571 のポインタ）。
//!
//! 種類の結果は 1 行で標準出力に出す。期待を持つ種類（`expected_words`）は、`ValidationFailed`・報告 1 件・
//! 文の要の語まで照らす。ほかの種類の合否は守りだけで決め、結果（正しい形の対照を含む）は合否にしない。守りは次のとおり。
//! - 流す人が変数 `KINDS_REQUEST` で求めたときだけ流し、無ければ子を起こさずに失敗にする
//! - 1 つの種類を、検証の変数だけを付けた、期限つきの子プロセス 1 つで流す（枠は `validation_child`）
//! - 子は、同じ device で既知の範囲外の読みが報告になった後にだけ（`Armed`）、不正なカーネルを投入する
//! - この module の全部のパイプラインは検証を有効にして作る。検証なしでは不正なカーネルを投入しない
//! - 不正な投入の後に、正しい投入が通る
//!
//! 試験の名前の番号は、影響の軽い順。守りを通らなかった種類があると、同じプロセスの残りは流れない。

use super::super::validation_child::{
    CHILD_LIMIT, KINDS_REQUEST, Observation, Report, ResultLine, SELF_LIMIT, check_expectation,
    check_kinds_request, child_command, compile_reason, error_name,
    has_only_the_validation_environment, judge, print_done, print_step, report_of, run,
    watch_parent,
};
use super::*;
use fandhe_silicon_core::execution::{Binding, PipelineShaderValidation};
use std::process::Stdio;
use std::time::Duration;

mod resources;
mod shaders;

/// 子が流す種類の名前を渡す変数。無いとき `child` は何もしない。
const KIND: &str = "FS_TEST_VALIDATION_KIND_CHILD";

/// 1 つの投入を待つ上限。
pub(super) const WAIT_LIMIT: Duration = Duration::from_secs(10);

/// 既知の読みと、書き先を持つバッファの長さ。
const SOURCE_BYTES: u64 = 64;

/// `read_past_end` は 16 語の `src` の終わりより 16 バイト後ろの 1 語を読む。`copy_first` は範囲の中だけを触る。
const KNOWN: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void read_past_end(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = src[20];\n\
        dst[1] = 1;\n\
    }\n\
    kernel void copy_first(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = src[0];\n\
        dst[1] = __METAL_VERSION__;\n\
    }\n";

/// 16 語の `target` の終わりより 16 バイト後ろの 1 語に書く。
const WRITE_PAST_END: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void write_past_end(device uint* target [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        target[20] = dst[0];\n\
        dst[1] = 1;\n\
    }\n";

/// `src` は束縛の配置に載せず、何も束縛しないまま読む。
const NULL_BUFFER: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void read_null_buffer(device const uint* src [[buffer(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = src[0];\n\
        dst[1] = 1;\n\
    }\n";

/// 計算の束縛はテクスチャを渡せないので、`image` は何も束縛されないまま読まれる。
const NULL_TEXTURE: &str = "#include <metal_stdlib>\n\
    using namespace metal;\n\
    kernel void read_null_texture(texture2d<uint, access::read> image [[texture(0)]], device uint* dst [[buffer(1)]]) {\n\
        dst[0] = image.read(uint2(0, 0)).x;\n\
        dst[1] = 1;\n\
    }\n";

/// 守りの失敗。値の中の文は出さず、種類の名前だけを段の行に出してから落とす。
fn guard_failed(step: &str, error: &ContractError) -> ! {
    print_step(&format!("{step} failed returned={}", error_name(error)));
    panic!("a guard of the validation child failed: {step}");
}

pub(super) fn must<T>(step: &str, result: Result<T, ContractError>) -> T {
    result.unwrap_or_else(|error| guard_failed(step, &error))
}

/// 1 つの dispatch の投入。`threads` は 1 つの threadgroup の x のスレッド数。
#[derive(Clone, Copy)]
struct Submission<'a> {
    pipeline: &'a PipelineHandle,
    bindings: &'a [(u32, &'a BufferHandle)],
    sets: &'a [&'a ResidencySetHandle],
    threads: u32,
}

impl<'a> Submission<'a> {
    /// 1 スレッドで、常駐の集合を付けない投入。
    fn new(pipeline: &'a PipelineHandle, bindings: &'a [(u32, &'a BufferHandle)]) -> Self {
        Self {
            pipeline,
            bindings,
            sets: &[],
            threads: 1,
        }
    }
}

/// 子の device と、その上の既知のカーネル。
struct Bench {
    device: MetalDevice,
    src: BufferHandle,
    copy_first: PipelineHandle,
}

/// 既知の範囲外の読みが、この device で報告になったことの印。`Bench::arm` だけが作る。
/// 不正なカーネルの投入（`submit_invalid`）はこの型だけが持つ。
struct Armed<'a> {
    bench: &'a Bench,
}

/// 既定の device を開く。確保できるバッファの大きさの上限は `max_buffer_bytes`。
pub(super) fn open_device(max_buffer_bytes: u64) -> MetalDevice {
    let native = MTLCreateSystemDefaultDevice().expect("default device");
    let queue = native.newCommandQueue().expect("queue");
    MetalDevice::new(
        __backend_next_device_id().expect("id"),
        take_next(&NEXT_GENERATION).expect("generation"),
        String::new(),
        LimitsTable {
            max_buffer_bytes,
            max_dispatch_dims: [u32::MAX; 3],
            max_texture_size: MAX_TEXTURE_SIZE,
        },
        native,
        queue,
    )
}

impl Bench {
    fn new() -> Self {
        let device = open_device(1 << 20);
        let words: Vec<u8> = (100u32..116).flat_map(u32::to_le_bytes).collect();
        let src = buffer(&device, &words);
        let copy_first = must(
            "create copy_first",
            validated_pipeline(&device, KNOWN, "copy_first", &[0, 1]),
        );
        Self {
            device,
            src,
            copy_first,
        }
    }

    /// 検証を有効にしたパイプライン。コンパイルできなければ、その結果を返す。ほかの失敗は守りの失敗。
    fn pipeline(
        &self,
        source: &str,
        entry: &str,
        slots: &[u32],
    ) -> Result<PipelineHandle, Observation> {
        match validated_pipeline(&self.device, source, entry, slots) {
            Ok(pipeline) => Ok(pipeline),
            Err(ContractError::ArtifactRejected { reason, .. }) => Err(Observation::NotCompiled {
                reason: compile_reason(&reason),
            }),
            Err(error) => guard_failed("create", &error),
        }
    }

    /// dispatch を 1 つ投入し、待った結果を返す。
    fn submit(&self, submission: Submission<'_>) -> Result<(), ContractError> {
        let bindings: Vec<Binding<'_>> = submission
            .bindings
            .iter()
            .map(|(slot, buffer)| Binding::new(*slot, buffer, 0))
            .collect();
        let mut encoder = self.device.create_encoder();
        must(
            "dispatch",
            self.device.dispatch_ex(
                &mut encoder,
                submission.pipeline,
                &bindings,
                &[],
                [1, 1, 1],
                [submission.threads, 1, 1],
                &[],
            ),
        );
        let token = must(
            "submit",
            self.device
                .submit_with_residency_sets(vec![encoder], &[], &[], submission.sets),
        );
        self.device.wait_blocking(token, Some(WAIT_LIMIT))
    }

    /// 正しい形の対照を投入し、`written` の先頭の 2 語が `accepts` を満たすこと。通らなければその結果を返す。
    fn control(
        &self,
        submission: Submission<'_>,
        written: &BufferHandle,
        accepts: impl Fn([u32; 2]) -> bool,
    ) -> Result<(), Observation> {
        print_step("control");
        self.submit(submission)
            .map_err(|error| Observation::ControlFailed(Err(error)))?;
        if accepts(must("read the control", words(&self.device, written))) {
            Ok(())
        } else {
            Err(Observation::ControlFailed(Ok(())))
        }
    }

    /// 正しいカーネルが通り、読んだ値が合うこと。コンパイラの言語の版を返す。
    fn check_valid(&self, step: &str) -> u32 {
        print_step(step);
        let dst = buffer(&self.device, &[0; 8]);
        must(
            step,
            self.submit(Submission::new(
                &self.copy_first,
                &[(0, &self.src), (1, &dst)],
            )),
        );
        let [copied, version] = must(step, words(&self.device, &dst));
        assert_eq!(copied, 100, "{step}");
        assert_ne!(version, 0, "{step}");
        version
    }

    /// 既知の範囲外の読みを投入し、件数の読める報告になったときだけ印を返す。
    fn arm(&self) -> Armed<'_> {
        print_step("known read past the end");
        let pipeline = must(
            "create read_past_end",
            validated_pipeline(&self.device, KNOWN, "read_past_end", &[0, 1]),
        );
        let dst = buffer(&self.device, &[0; 8]);
        let result = self.submit(Submission::new(&pipeline, &[(0, &self.src), (1, &dst)]));
        match (report_of(&result), &result) {
            (Report::Counted(_), _) => Armed { bench: self },
            (_, Err(error)) => guard_failed("known read past the end", error),
            (_, Ok(())) => panic!("the known read past the end was not reported"),
        }
    }
}

impl Armed<'_> {
    /// 不正なカーネルを投入し、待った結果を返す。`controlled` は、先に対照が通ったか。
    fn submit_invalid(&self, controlled: bool, submission: Submission<'_>) -> Observation {
        print_step("invalid kernel");
        Observation::Submitted {
            controlled,
            result: self.bench.submit(submission),
        }
    }
}

/// この module のパイプラインを作る口はここだけで、検証をいつも有効にする。
fn validated_pipeline(
    device: &MetalDevice,
    source: &str,
    entry_point: &str,
    slots: &[u32],
) -> Result<PipelineHandle, ContractError> {
    device.create_pipeline_with_validation(
        PipelineInput::Msl {
            source,
            entry_point,
        },
        &BindingLayout::new(slots.to_vec()),
        PipelineShaderValidation::Enabled,
    )
}

pub(super) fn buffer(device: &MetalDevice, bytes: &[u8]) -> BufferHandle {
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let handle = must("allocate", device.allocate(bytes.len() as u64, usage));
    must("upload", device.upload(&handle, 0, bytes));
    handle
}

/// 先頭の 2 語。
fn words(device: &MetalDevice, buffer: &BufferHandle) -> Result<[u32; 2], ContractError> {
    let bytes = device.download_blocking(buffer, 0, 8)?;
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
    Ok([word(0), word(4)])
}

/// 種類 `kind` の不正なカーネルを、印を持つ `armed` で流す。
fn observe(kind: &str, armed: &Armed<'_>) -> Observation {
    match kind {
        "write-past-end" => {
            let target = buffer(&armed.bench.device, &[0; SOURCE_BYTES as usize]);
            observe_one(armed, WRITE_PAST_END, "write_past_end", Some(&target))
        }
        "null-buffer" => observe_one(armed, NULL_BUFFER, "read_null_buffer", None),
        "null-texture" => observe_one(armed, NULL_TEXTURE, "read_null_texture", None),
        #[cfg(feature = "graphics")]
        "texture-type" => resources::texture_type(armed).unwrap_or_else(|stopped| stopped),
        "non-resident" => resources::non_resident(armed).unwrap_or_else(|stopped| stopped),
        other => shaders::observe(other, armed).unwrap_or_else(|| panic!("unknown kind {other}")),
    }
}

/// 結果を slot 1 のバッファに書くカーネルを 1 つ流す。`first` は slot 0 に束縛し、無ければ宣言にも載せない。
fn observe_one(
    armed: &Armed<'_>,
    source: &str,
    entry: &str,
    first: Option<&BufferHandle>,
) -> Observation {
    let dst = buffer(&armed.bench.device, &[0; 8]);
    let mut bindings = vec![(1, &dst)];
    bindings.extend(first.map(|buffer| (0, buffer)));
    let slots: Vec<u32> = bindings.iter().map(|(slot, _)| *slot).collect();
    match armed.bench.pipeline(source, entry, &slots) {
        Ok(pipeline) => armed.submit_invalid(false, Submission::new(&pipeline, &bindings)),
        Err(observation) => observation,
    }
}

/// 種類を 1 つ流す子。守りを通らなければ落ちる。結果の行は、後の守りより先に出す。
#[test]
#[ignore = "touches the Metal device; started by the other tests of this module"]
fn child() {
    let Some(kind) = std::env::var_os(KIND) else {
        return;
    };
    watch_parent(SELF_LIMIT);
    require_request();
    assert!(
        has_only_the_validation_environment(std::env::vars_os()),
        "the environment of the child is not the expected one"
    );
    let kind = kind.to_str().expect("kind");
    let bench = Bench::new();
    let armed = bench.arm();
    let msl = bench.check_valid("valid kernel before");
    let observation = observe(kind, &armed);
    println!(
        "{}",
        ResultLine {
            kind,
            msl,
            observation: &observation
        }
    );
    // 期限までに終わらなかった投入は、後の投入によらず守りの失敗にする。
    assert!(!observation.timed_out(), "the submission did not finish");
    bench.check_valid("valid kernel after");
    print_done();
}

/// 子を起こす試験を 1 つずつ流し、守りを通らない子が出た後に、同じプロセスの残りを流さないための錠。
/// 落ちると毒化する。
pub(super) static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// 流す人が求めていなければ、流し方を示す文で落とす。
fn require_request() {
    if let Err(reason) = check_kinds_request(std::env::var_os(KINDS_REQUEST).as_deref()) {
        panic!("{reason}");
    }
}

/// 種類 `kind` の子を流し、守りを通れば結果の 1 行を出し、期待を持つ種類はその行を照らす。
///
/// 期待に合わないだけなら、守りは通っているので錠を先に返し、残りの種類は流せるままにする。
fn run_kind(kind: &str) {
    require_request();
    let guard = ONE_AT_A_TIME
        .lock()
        .expect("an earlier kind did not pass its guards");
    let (_, module) = module_path!().split_once("::").expect("module path");
    let mut command = child_command(&format!("{module}::child"), KIND, kind).expect("current_exe");
    // 標準エラーには伏せていない文が出うるので、出力に写さない。
    command.stderr(Stdio::null());
    let finished = run(command, CHILD_LIMIT).expect("run the child");
    let line = judge(&finished).unwrap_or_else(|reason| panic!("{kind}: {reason}"));
    println!("{line}");
    drop(guard);
    if let Err(reason) = check_expectation(kind, line) {
        panic!("{reason}");
    }
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_1_write_past_end() {
    run_kind("write-past-end");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_2a_null_buffer() {
    run_kind("null-buffer");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_2b_null_texture() {
    run_kind("null-texture");
}

#[cfg(feature = "graphics")]
#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_3_texture_type() {
    run_kind("texture-type");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_4_non_resident() {
    run_kind("non-resident");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_5a_mpp_row_stride() {
    run_kind("mpp/row-stride");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_5b_mpp_simdgroup_row_stride() {
    run_kind("mpp/simdgroup-row-stride");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_5c_mpp_alignment() {
    run_kind("mpp/alignment");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_5d_mpp_inner_extent() {
    run_kind("mpp/inner-extent");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_5e_mpp_past_end() {
    run_kind("mpp/past-end");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_6a_cast_keyword() {
    run_kind("cast/keyword");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_6b_cast_unqualified() {
    run_kind("cast/unqualified");
}

#[test]
#[ignore = "touches the Metal device; needs Apple6 and macOS 15 or later"]
fn kind_6c_cast_this() {
    run_kind("cast/this");
}
