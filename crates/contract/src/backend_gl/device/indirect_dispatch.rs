//! GL の device の、間接の dispatch の引数の照らし（TASK-2665）。
//!
//! 組み込みの小さい計算のシェーダーが、利用者のバッファの 3 つの数を基盤のバッファへ写し、どれかが context の上限を
//! 超えたら 3 つとも 0 にする。間接の呼び出しは、基盤のバッファからだけ行う（呼び出しの条件は
//! `Current::dispatch_compute_indirect` の `# Safety`）。
//!
//! 記録の側は引数のバッファの照らしとプログラムの用意を、実行の側は投入の中で基盤のバッファを作る所までを持つ。利用者の
//! プログラムを走らせる所は `compute_dispatch`。

#![deny(unsafe_code)]
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "no product code records a GL dispatch yet")
)]

use std::ffi::CStr;

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{DispatchIndirectArgs, validate_indirect_args_range};
use fandhe_silicon_core::memory::{UsageRole, validate_usage_for_role};

use super::super::gl::{Buffer, Current, Program, ShaderStage, WorkGroupAxis};
use super::compute_dispatch::RUN_OP;
use super::compute_shaders::log_or_absent;
use super::transfers::check_operand;
use super::*;

/// 間接の形の記録の失敗に載せる操作の名前。
pub(super) const INDIRECT_OP: &str = "dispatch_indirect_ex";

/// 引数のバッファを storage に束縛する開始位置の整列。`GL_SHADER_STORAGE_BUFFER_OFFSET_ALIGNMENT` が取りうる最大。
const WINDOW_ALIGNMENT: u64 = 256;

/// 基盤のバッファのバイト数。3 つの `u32`。
const ARGS_BYTES: usize = 12;

/// 作った直後の基盤のバッファの中身。
const NO_GROUPS: [u8; ARGS_BYTES] = [0; ARGS_BYTES];

/// 照らしのシェーダーの、版の行を除いた本体。番号 0 が利用者の引数の範囲、番号 1 が基盤のバッファ。
macro_rules! check_body {
    () => {
        "layout(local_size_x = 1, local_size_y = 1, local_size_z = 1) in;
layout(std430, binding = 0) readonly buffer Source { uint source[]; };
layout(std430, binding = 1) writeonly buffer Result { uint result[]; };
uniform uint first_word;
uniform uint limit_x;
uniform uint limit_y;
uniform uint limit_z;
void main() {
    uint x = source[first_word];
    uint y = source[first_word + 1u];
    uint z = source[first_word + 2u];
    bool over = x > limit_x || y > limit_y || z > limit_z;
    result[0] = over ? 0u : x;
    result[1] = over ? 0u : y;
    result[2] = over ? 0u : z;
}
"
    };
}

/// GLES の版のソース。
const ES_SOURCE: &str = concat!("#version 310 es\nprecision highp int;\n", check_body!());

/// デスクトップの GL の版のソース。
const DESKTOP_SOURCE: &str = concat!("#version 430\n", check_body!());

/// 照らしのプログラムと、その uniform の位置、この context の workgroup の数の上限。
///
/// device が 1 つだけ持ち、`delete` で消す。名前はこの device の context の中だけで意味を持つ。
pub(super) struct CheckProgram {
    program: Program,
    /// プログラムを作った context の識別子。
    context: u64,
    first_word: i32,
    limit_locations: [i32; 3],
    limits: [u32; 3],
}

impl CheckProgram {
    pub(super) fn delete(self, gl: &Current<'_>) {
        gl.delete_program(self.program);
    }
}

/// 利用者の引数のバッファのうち、storage に束縛する範囲と、その中の数の始まりの語。
#[derive(Debug, PartialEq, Eq)]
struct ArgsWindow {
    base: isize,
    size: isize,
    first_word: u32,
}

/// `offset` からの 12 バイトを含む、整列に合う範囲。開始位置が 4 の倍数でないか、12 バイトが `byte_len` に収まらなければ
/// `None`。範囲の終わりは `offset + 12` で、バッファを超えない。
fn args_window(offset: u64, byte_len: u64) -> Option<ArgsWindow> {
    validate_indirect_args_range(offset, DispatchIndirectArgs::SIZE, byte_len).ok()?;
    let delta = offset % WINDOW_ALIGNMENT;
    Some(ArgsWindow {
        base: isize::try_from(offset - delta).ok()?,
        size: isize::try_from(delta + DispatchIndirectArgs::SIZE).ok()?,
        first_word: u32::try_from(delta / 4).ok()?,
    })
}

impl GlDevice {
    /// 記録のときの引数のバッファの照らし。通れば、バッファの識別子を返す。GL は呼ばない。
    ///
    /// 順は、この device の生きているハンドルか、用途が `INDIRECT` か、GL のバッファを持つか、開始位置と範囲。
    pub(super) fn check_indirect_args(
        &self,
        buffer: &BufferHandle,
        offset: u64,
    ) -> Result<u64, ContractError> {
        let operand = self.operand(&self.lock_buffers(), buffer);
        let entry = check_operand(operand)?;
        validate_usage_for_role(entry.usage, UsageRole::IndirectArguments)?;
        self.require_gl_buffer(buffer, INDIRECT_OP)?;
        validate_indirect_args_range(offset, DispatchIndirectArgs::SIZE, entry.byte_len)?;
        Ok(entry.id)
    }

    fn lock_indirect_check(&self) -> MutexGuard<'_, Option<CheckProgram>> {
        self.indirect_check
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// 照らしのプログラムが無ければ、順番を取って作る。在れば順番を取らない。失敗は覚えず、次の呼び出しで作り直す。
    ///
    /// 錠は、context の順番の後、バッファの表の錠の前に取る。
    pub(super) fn ensure_indirect_check(&self) -> Result<(), ContractError> {
        if self.lock_indirect_check().is_some() {
            return Ok(());
        }
        self.in_compile_turn(INDIRECT_OP, |gl| self.fill_indirect_check(gl))
    }

    /// `ensure_indirect_check` の、順番を取った後の部分。順番を待つ間に別のスレッドが作ることがあるので、見直してから作る。
    ///
    /// `gl` は、この device の `in_compile_turn` が渡した印。
    pub(super) fn fill_indirect_check(&self, gl: &Current<'_>) -> Result<(), ContractError> {
        let mut check = self.lock_indirect_check();
        if check.is_none() {
            *check = Some(self.create_indirect_check(gl)?);
        }
        Ok(())
    }

    /// 照らしのプログラムを作り、uniform の位置と上限を引く。失敗したら、作った物を残さない。
    fn create_indirect_check(&self, gl: &Current<'_>) -> Result<CheckProgram, ContractError> {
        let source = match self.context {
            ContextVersion::Es(_) => ES_SOURCE,
            ContextVersion::Desktop(..) => DESKTOP_SOURCE,
        };
        let program = self.link_indirect_check(gl, source)?;
        match self.read_indirect_check(gl, &program) {
            Ok((first_word, limit_locations, limits)) => Ok(CheckProgram {
                program,
                context: gl.context_id(),
                first_word,
                limit_locations,
                limits,
            }),
            Err(error) => {
                gl.delete_program(program);
                Err(error)
            }
        }
    }

    /// 組み込みのソースをコンパイルしてリンクする。シェーダーは、どの経路でもここで消す。
    fn link_indirect_check(
        &self,
        gl: &Current<'_>,
        source: &str,
    ) -> Result<Program, ContractError> {
        let rejected = |kind, step: &str, log: String| ContractError::ArtifactRejected {
            kind,
            reason: format!(
                "the built-in indirect dispatch check failed to {step}: {}",
                log_or_absent(&log)
            ),
        };
        let Some(shader) = gl.create_shader(ShaderStage::Compute) else {
            return Err(self.allocation_failure(INDIRECT_OP, &read_errors(gl)));
        };
        let failure = (!gl.compile_shader(&shader, source)).then(|| gl.shader_info_log(&shader));
        // ロストやメモリ不足でも成否は偽になるので、エラーを先に照らす。
        if let Err(errors) = check_errors(gl) {
            gl.delete_shader(shader);
            return Err(self.allocation_failure(INDIRECT_OP, &errors));
        }
        if let Some(log) = failure {
            gl.delete_shader(shader);
            return Err(rejected("glsl", "compile", log));
        }
        let program = gl.create_program();
        let failure = program.as_ref().and_then(|program| {
            (!gl.link_program(program, &[&shader])).then(|| gl.program_info_log(program))
        });
        gl.delete_shader(shader);
        let errors = read_errors(gl);
        let Some(program) = program else {
            return Err(self.allocation_failure(INDIRECT_OP, &errors));
        };
        if !errors.is_empty() {
            gl.delete_program(program);
            return Err(self.allocation_failure(INDIRECT_OP, &errors));
        }
        if let Some(log) = failure {
            gl.delete_program(program);
            return Err(rejected("compute-pipeline", "link", log));
        }
        Ok(program)
    }

    /// uniform の位置（`first_word`、上限の 3 つ）と、次元ごとの上限。位置が引けないか、上限が 1 未満なら失敗。
    fn read_indirect_check(
        &self,
        gl: &Current<'_>,
        program: &Program,
    ) -> Result<(i32, [i32; 3], [u32; 3]), ContractError> {
        const NAMES: [&CStr; 4] = [c"first_word", c"limit_x", c"limit_y", c"limit_z"];
        let [first_word, x, y, z] = NAMES.map(|name| gl.uniform_location(program, name));
        let limits = [WorkGroupAxis::X, WorkGroupAxis::Y, WorkGroupAxis::Z]
            .map(|axis| gl.max_compute_work_group_count(axis));
        let errors = read_errors(gl);
        if !errors.is_empty() {
            return Err(self.allocation_failure(INDIRECT_OP, &errors));
        }
        let failure = |detail: &str| ContractError::BackendFailure {
            op: INDIRECT_OP,
            backend: BACKEND,
            detail: detail.to_owned(),
        };
        let (Some(first_word), Some(x), Some(y), Some(z)) = (first_word, x, y, z) else {
            return Err(failure(
                "a uniform of the built-in indirect dispatch check has no location",
            ));
        };
        let limits = limits.map(|limit| u32::try_from(limit).ok().filter(|&limit| limit > 0));
        let [Some(limit_x), Some(limit_y), Some(limit_z)] = limits else {
            return Err(failure("GL_MAX_COMPUTE_WORK_GROUP_COUNT is not positive"));
        };
        Ok((first_word, [x, y, z], [limit_x, limit_y, limit_z]))
    }

    /// `buffer` の `offset` バイト目からの数を照らして写した、基盤のバッファを作る。
    ///
    /// - 前提: `gl` は、この device の context の印で、溜まったエラーは読み切ってある。ただし、その後に `run_groups` が
    ///   送る最初の barrier のエラーは残っていてよく、基盤のバッファを 0 で埋めた後の読みで拾って dispatch しない。
    /// - 戻り値: 呼び手が、同じ順番の中で 1 回だけ消す。中身は 0 か、上限以下の 3 つの数。
    /// - `Err` は、作ったバッファを残さない。読んだエラーは context に渡す。照らしの dispatch と後の束縛のエラーは
    ///   読まないので、呼び手は利用者の dispatch の前に読む。
    /// - 戻った後も、番号 0 と 1 は利用者の引数の範囲を束縛している。基盤のバッファは番号に残さない。
    pub(super) fn prepare_indirect(
        &self,
        gl: &Current<'_>,
        buffer: u64,
        offset: u64,
    ) -> Result<Buffer, &'static str> {
        let Some(scratch) = gl.create_buffer() else {
            let _ = self.allocation_failure(RUN_OP, &read_errors(gl));
            return Err(RUN_OP);
        };
        match self.check_counts(gl, &scratch, buffer, offset) {
            Ok(()) => Ok(scratch),
            Err(errors) => {
                // `check_counts` の錠は、ここではもう放してある。
                self.note_dispatch_errors(&errors);
                gl.delete_buffer(scratch);
                Err(RUN_OP)
            }
        }
    }

    /// `scratch` を 0 で作り、照らしのシェーダーを 1 回走らせる。
    ///
    /// `Err` は読んだ GL のエラーで、ここでは控えず、ロストにもしない（照らしのプログラムとバッファの表の錠を持つため）。
    /// 呼び手が `note_dispatch_errors` に渡す。照らしに外れたときと、GL の関数が無いときは空。
    #[allow(unsafe_code)]
    fn check_counts(
        &self,
        gl: &Current<'_>,
        scratch: &Buffer,
        buffer: u64,
        offset: u64,
    ) -> Result<(), Vec<u32>> {
        gl.fill_buffer(scratch, &NO_GROUPS);
        // 確保の失敗は、ここで読むまで分からない。
        check_errors(gl)?;
        let check = self.lock_indirect_check();
        let check = check.as_ref().ok_or_else(Vec::new)?;
        // プログラムの名前は、この context の中だけで意味を持つ。違う印ではプログラムを使わない。
        if gl.context_id() != check.context {
            return Err(Vec::new());
        }
        // 範囲の照らしから束縛の終わりまで、表の錠を放さない。
        let buffers = self.lock_buffers();
        let args = buffers.find(buffer).ok_or_else(Vec::new)?;
        let window = args_window(offset, args.byte_len).ok_or_else(Vec::new)?;
        let name = args.name.as_ref().ok_or_else(Vec::new)?;
        let size = isize::try_from(ARGS_BYTES).map_err(|_| Vec::new())?;
        gl.use_program(Some(&check.program));
        gl.bind_storage_range(0, name, window.base, window.size);
        gl.bind_storage_range(1, scratch, 0, size);
        gl.set_uniform_u32(check.first_word, window.first_word);
        for (location, limit) in check.limit_locations.into_iter().zip(check.limits) {
            gl.set_uniform_u32(location, limit);
        }
        let errors = read_errors(gl);
        let dispatched = if errors.is_empty() {
            // SAFETY: `dispatch_compute` の条件を、順に次が満たす。`gl` は、上で `context_id` を照らした、照らしの
            // プログラムを作った context の印。印が在る間は、この context の順番を持つ。
            // 1. 範囲の内だけの読み書き: プログラムはこのファイルの固定のソースだけから作る。読むのは
            //    `source[first_word]` から 3 語で、番号 0 の範囲は `(first_word + 3) * 4` バイト。書くのは
            //    `result` の 3 語で、番号 1 の範囲は 12 バイト。
            // 2. ほかの資源を使わない: ソースの宣言は storage block 2 つと `uint` の uniform 4 つだけ。
            // 3. 番号ごとの束縛: 番号はソースに書いてある。0 は、表の錠の中で今の長さに照らした範囲、1 は、直前に
            //    12 バイトを確保したバッファ。
            // 4. 長さの uniform は持たない。`first_word` は、番号 0 の範囲と同じ `args_window` の値。
            // 5. 対応付け: この crate の `glMapBufferRange` は、同じ順番の中で外してから戻る。
            // 6. エラーが無い: 呼び手が前の分を読み切り、最初の barrier のエラーは 0 で埋めた後の読みで拾い（在れば
            //    ここに来ない）、束縛と uniform の後に読んで 0 件。
            // 数は 1 つずつで、どの context の上限より小さい。
            unsafe { gl.dispatch_compute([1, 1, 1]) }.map_err(|MissingFunction| Vec::new())
        } else {
            Err(errors)
        };
        // 基盤のバッファを、利用者のプログラムが使いうる番号に残さない。
        gl.bind_storage_range(1, name, window.base, window.size);
        gl.use_program(None);
        dispatched
    }
}

/// 本物の EGL と GL を開く試験。上限を超える数の扱いは、シェーダーを走らせないと確かめられない。
#[cfg(all(test, not(target_os = "windows"), not(target_vendor = "apple")))]
mod tests {
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use fandhe_silicon_core::capability::CapabilityEvidence;
    use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
    use fandhe_silicon_core::error::CompletionState;
    use fandhe_silicon_core::execution::{BindingLayout, DispatchOptions, PipelineInput};
    use fandhe_silicon_core::instance::Gles3MinorVersion;
    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::limit_value::{
        LimitValue, LimitValueQuery, UNLISTED_LIMIT_VALUE_QUERY,
    };
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MapMode};
    use fandhe_silicon_core::value_key::ValueKey;

    use super::super::super::adapter::GlPart;
    use super::super::super::debug::{DebugChoice, Labels};
    use super::super::super::egl;
    use super::super::super::message_store::MessageStore;
    use super::super::super::version::examine;
    use super::super::compute_pipelines::ComputeRequest;
    use super::*;

    /// `MARK` に加えて、引数のバッファ（番号 1）の数を `u32::MAX` に書き換える。
    const MARK_AND_REWRITE: &str =
        "@group(0) @binding(0) var<storage, read_write> data: array<u32, 4>;
@group(0) @binding(1) var<storage, read_write> counts: array<u32, 4>;
@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    data[id.x] = 1u;
    counts[0] = 4294967295u;
    counts[1] = 4294967295u;
    counts[2] = 4294967295u;
}";

    /// `data` の、workgroup の番号の要素に 1 を書く。
    const MARK: &str = "@group(0) @binding(0) var<storage, read_write> data: array<u32, 4>;
@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3<u32>) { data[id.x] = 1u; }";
    const WAIT: Duration = Duration::from_secs(10);

    struct Caps;

    impl Capabilities for Caps {
        fn query(&self, _: FeatureId) -> CapabilityLevel {
            CapabilityLevel::S2
        }
        fn limits(&self) -> &LimitsTable {
            unreachable!()
        }
        fn query_value(&self, _: ValueKey) -> LimitValueQuery {
            LimitValueQuery::with_value(
                CapabilityLevel::S2,
                Some(CapabilityEvidence::RuntimeApi),
                LimitValue::Integer(1024),
            )
            .unwrap_or(UNLISTED_LIMIT_VALUE_QUERY)
        }
    }

    /// 本物の context の device と、その言語の版。
    fn real_device() -> (GlDevice, u16) {
        static FAILURES: MessageStore = MessageStore::new("EGL");
        let flags = InstanceFlags::empty();
        let display = egl::open(None, flags, &FAILURES).expect("display");
        let context = display
            .into_context(flags, Gles3MinorVersion::Automatic)
            .expect("context")
            .into_shared()
            .expect("shared context");
        let gl = context.enter().expect("turn");
        let supported = examine(&gl).expect("a compute capable context");
        drop(gl);
        let request = DeviceRequest {
            backend: BACKEND,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        };
        let labels = Labels::new(DebugChoice::Skip, flags);
        let device = GlDevice::open(
            Arc::new(GlPart::new(context)),
            String::new(),
            None,
            labels,
            supported.context,
            request,
        )
        .expect("device");
        (device, supported.shading_language)
    }

    fn drive(device: &GlDevice, mut done: impl FnMut() -> bool) {
        let started = Instant::now();
        loop {
            device.poll_device();
            if done() {
                return;
            }
            assert!(started.elapsed() < WAIT, "timed out");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn map(device: &GlDevice, buffer: &BufferHandle, mode: MapMode, len: u64) {
        let seen = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&seen);
        let callback = Box::new(move |result| *slot.lock().unwrap() = Some(result));
        device.memory().map_async(buffer, mode, 0, len, callback);
        drive(device, || seen.lock().unwrap().is_some());
        assert_eq!(seen.lock().unwrap().take(), Some(Ok(())), "map_async");
    }

    #[test]
    #[ignore = "opens the real EGL library; run alone with --ignored --exact"]
    fn counts_over_the_limit_run_nothing_on_a_real_context() {
        let (device, shading_language) = real_device();
        let layout = BindingLayout::new(vec![0]);
        let pipeline = device
            .create_compute_pipeline(ComputeRequest {
                input: PipelineInput::Wgsl {
                    source: MARK,
                    entry_point: "main",
                },
                layout: &layout,
                constants: &[],
                shading_language,
                capabilities: &Caps,
            })
            .expect("pipeline");

        device.ensure_indirect_check().expect("check program");
        let [x, y, z] = device
            .lock_indirect_check()
            .as_ref()
            .expect("created")
            .limits
            .map(|limit| limit.checked_add(1).expect("a limit below u32::MAX"));
        let memory = device.memory();
        let allocate = |len, usage| memory.allocate(len, usage).expect("allocate");
        // 16 バイトごとに 1 組。先頭は上限の内で、後は x・y・z の 1 つだけが上限 + 1 の組と、x が最大の組。
        const CASES: usize = 5;
        const LEN: u64 = 16 * CASES as u64;
        let words: [[u32; 4]; CASES] = [
            [2, 1, 1, 0],
            [x, 1, 1, 0],
            [1, y, 1, 0],
            [1, 1, z, 0],
            [u32::MAX, 1, 1, 0],
        ];
        let words = words.as_flattened();
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_ne_bytes()).collect();
        let mut source = allocate(LEN, BufferUsage::MAP_WRITE | BufferUsage::DOWNLOAD);
        map(&device, &source, MapMode::Write, LEN);
        memory
            .mapped_range_mut(&mut source, 0, LEN)
            .expect("write view")
            .copy_from_slice(&bytes)
            .expect("write");
        memory.unmap(&mut source).expect("unmap");
        let indirect = allocate(LEN, BufferUsage::INDIRECT | BufferUsage::UPLOAD);
        let marks: [_; CASES] =
            std::array::from_fn(|_| allocate(16, BufferUsage::STORAGE | BufferUsage::DOWNLOAD));
        let mut read = allocate(LEN, BufferUsage::UPLOAD | BufferUsage::MAP_READ);

        // 利用者のシェーダーが書き換える引数のバッファ。上限の内の組を入れ、2 回続けて間接の dispatch に使う。
        let rewriting_layout = BindingLayout::new(vec![0, 1]);
        let rewriting = device
            .create_compute_pipeline(ComputeRequest {
                input: PipelineInput::Wgsl {
                    source: MARK_AND_REWRITE,
                    entry_point: "main",
                },
                layout: &rewriting_layout,
                constants: &[],
                shading_language,
                capabilities: &Caps,
            })
            .expect("pipeline");
        let shared = BufferUsage::INDIRECT | BufferUsage::STORAGE;
        let shared = allocate(16, shared | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD);
        let shared_marks: [_; 2] =
            std::array::from_fn(|_| allocate(16, BufferUsage::STORAGE | BufferUsage::DOWNLOAD));
        // コピーの元を、後の直接の dispatch が書く。
        let copied = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let copied = allocate(16, copied);
        let mut shared_read = allocate(80, BufferUsage::UPLOAD | BufferUsage::MAP_READ);

        let queue = device.queue();
        let mut encoder = queue.create_encoder();
        memory
            .copy_buffer_to_buffer(&mut encoder, &source, 0, &indirect, 0, LEN)
            .expect("copy the counts");
        for (mark, offset) in marks.iter().zip((0..).step_by(16)) {
            device
                .record_compute_dispatch_indirect(
                    &mut encoder,
                    &pipeline,
                    &[Binding::new(0, mark, 0)],
                    &[],
                    &indirect,
                    offset,
                    [1; 3],
                    &[],
                    &DispatchOptions::new(),
                    &Caps,
                )
                .expect("record");
        }
        memory
            .copy_buffer_to_buffer(&mut encoder, &source, 0, &shared, 0, 16)
            .expect("copy the shared counts");
        for mark in &shared_marks {
            device
                .record_compute_dispatch_indirect(
                    &mut encoder,
                    &rewriting,
                    &[Binding::new(0, mark, 0), Binding::new(1, &shared, 0)],
                    &[],
                    &shared,
                    0,
                    [1; 3],
                    &[],
                    &DispatchOptions::new(),
                    &Caps,
                )
                .expect("record");
        }
        let results = [&shared_marks[0], &shared_marks[1], &shared];
        for (result, at) in results.into_iter().zip((0..).step_by(16)) {
            memory
                .copy_buffer_to_buffer(&mut encoder, result, 0, &shared_read, at, 16)
                .expect("copy the shared results");
        }
        memory
            .copy_buffer_to_buffer(&mut encoder, &source, 0, &copied, 0, 16)
            .expect("copy the initial words");
        memory
            .copy_buffer_to_buffer(&mut encoder, &copied, 0, &shared_read, 48, 16)
            .expect("copy before the dispatch");
        device
            .record_compute_dispatch(
                &mut encoder,
                &pipeline,
                &[Binding::new(0, &copied, 0)],
                &[],
                [2, 1, 1],
                [1; 3],
                &[],
                &DispatchOptions::new(),
            )
            .expect("record");
        memory
            .copy_buffer_to_buffer(&mut encoder, &copied, 0, &shared_read, 64, 16)
            .expect("copy after the dispatch");
        for (mark, at) in marks.iter().zip((0..).step_by(16)) {
            memory
                .copy_buffer_to_buffer(&mut encoder, mark, 0, &read, at, 16)
                .expect("copy the marks");
        }
        let token = queue.submit(encoder, &[]).expect("submit");
        drive(&device, || queue.poll(token) != CompletionState::Pending);
        assert_eq!(queue.poll(token), CompletionState::Complete);

        map(&device, &read, MapMode::Read, LEN);
        // 先頭の組だけが 2 つの workgroup を走らせる。
        let mut expected = [0u32; 4 * CASES];
        expected[..2].fill(1);
        let expected: Vec<u8> = expected
            .iter()
            .flat_map(|word| word.to_ne_bytes())
            .collect();
        assert_eq!(
            &*memory.mapped_range(&read, 0, LEN).expect("read view"),
            expected.as_slice()
        );
        memory.unmap(&mut read).expect("unmap");
        // 先の dispatch は書き換える前の数（2）だけ走り、書き換えた後の数を読む後の dispatch は何も走らない。
        // 後の 2 組は、直接の dispatch の前と後のコピー。前のコピーは、書く前の値のまま。
        map(&device, &shared_read, MapMode::Read, 80);
        let max = u32::MAX;
        let shared_words = [1, 1, 0, 0, 0, 0, 0, 0, max, max, max, 0];
        let copied_words = [2, 1, 1, 0, 1, 1, 1, 0];
        let expected: Vec<u8> = shared_words
            .iter()
            .chain(&copied_words)
            .flat_map(|word: &u32| word.to_ne_bytes())
            .collect();
        assert_eq!(
            &*memory.mapped_range(&shared_read, 0, 80).expect("read view"),
            expected.as_slice()
        );
        memory.unmap(&mut shared_read).expect("unmap");
    }
}
