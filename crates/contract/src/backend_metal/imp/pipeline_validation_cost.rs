//! シェーダーの検証の有無で、GPU の時間とパイプラインを作る時間を測る、device の要る試験（TASK-1571 のポインタ）。
//!
//! 投入するのは、確保した範囲の中だけを触る正しいカーネルだけ。腕は環境の違うプロセスに分け、1 つの子が 1 つの組を
//! 測って、結果を 1 行の JSON で出す。流す順・カーネル・書式は `validation_cost`、子プロセスの枠は `validation_child`。
//! 時間の大きさは合否にしない。出力が CPU の参照と違えば、結果の行を出さずに落ちる。

use super::super::validation_child::{
    child_command_with, has_only_the_variables, judge_line, print_done, print_step, run,
    watch_parent,
};
use super::super::validation_cost::{
    Arm, COST_MARK, CREATIONS, Cell, CostLine, FIXED_SALT, GROUP_THREADS, Kernel, Request,
    Submission, fresh_salt, gpu_ns, has_gpu_time, is_debug_build, is_plain_name,
};
use super::pipeline_validation_kinds::{ONE_AT_A_TIME, buffer, must, open_device};
use super::*;
use fandhe_silicon_core::execution::{Binding, PipelineShaderValidation};
use fandhe_silicon_core::hash::sha256_bytes;
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 子が測る組を渡す変数。無いとき `child` は何もしない。
const CELL: &str = "FS_TEST_VALIDATION_COST_CHILD";

/// 親の起動ごとの時刻（UTC の ns）を子へ渡す変数。
const LAUNCH: &str = "FS_TEST_VALIDATION_COST_LAUNCH";

/// 流す人の指定。足りないか debug のビルドなら、流し方を示す文で落とす。
fn require_request() -> Request {
    Request::from_lookup(|name| std::env::var_os(name), is_debug_build())
        .unwrap_or_else(|reason| panic!("{reason}"))
}

fn ns(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_nanos()).expect("the time fits in 64 bits")
}

fn since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is after the epoch")
}

fn bytes_of(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// 腕の指定で、`kernel` のパイプラインを 1 つ作る。
fn create(device: &MetalDevice, cell: Cell, salt: u32) -> (PipelineHandle, Duration) {
    let source = cell.kernel.source(salt);
    let layout = BindingLayout::new(vec![0, 1]);
    let validation = match cell.arm {
        Arm::Plain | Arm::Loaded => PipelineShaderValidation::Default,
        Arm::Enabled => PipelineShaderValidation::Enabled,
    };
    let started = Instant::now();
    let created = device.create_pipeline_with_validation(
        PipelineInput::Msl {
            source: &source,
            entry_point: cell.kernel.entry(),
        },
        &layout,
        validation,
    );
    let elapsed = started.elapsed();
    (must("create", created), elapsed)
}

/// 1 回投入して終わりを待つ。時間は、記録を終えた後の投入の直前から、待ちの戻りまで。
///
/// 期限つきの `wait_blocking` は、完了を 1 ms 間隔で確かめるので区間がその刻みになり、`gpu_timing` の時刻も
/// 残さない。期限なしで待ち、終わらない投入は子の期限（`watch_parent`）と親の期限（`run`）が止める。
fn submit(
    device: &MetalDevice,
    pipeline: &PipelineHandle,
    [src, dst]: [&BufferHandle; 2],
    groups: u32,
) -> Submission {
    let mut encoder = device.create_encoder();
    must(
        "dispatch",
        device.dispatch_ex(
            &mut encoder,
            pipeline,
            &[Binding::new(0, src, 0), Binding::new(1, dst, 0)],
            &[],
            [groups, 1, 1],
            [GROUP_THREADS, 1, 1],
            &[],
        ),
    );
    let started = Instant::now();
    let token = must("submit", device.submit(encoder, &[]));
    let waited = device.wait_blocking(token, None);
    let submit_complete = ns(started.elapsed());
    must("wait", waited);
    // 古い時刻から捨てられるので、次の投入の前に読む。
    let gpu = match device.gpu_timing(token) {
        GpuTiming::Available {
            start_seconds,
            end_seconds,
        } => gpu_ns(start_seconds, end_seconds),
        _ => None,
    };
    Submission {
        submit_complete,
        gpu,
    }
}

/// `cell` を測る。検証が腕のとおりでない device と、出力が参照と違う結果は断る。
fn measure(
    cell: Cell,
    request: Request,
    launch_unix_ns: u64,
    program_sha256: [u8; 32],
) -> CostLine {
    let Cell { kernel, arm, .. } = cell;
    print_step("open");
    let device = open_device(1 << 24);
    assert_eq!(
        device.pipeline_validation_enabled,
        arm != Arm::Plain,
        "the validation state of the process is not the one of the arm"
    );
    let device_name = device.device.name().to_string();
    assert!(is_plain_name(&device_name), "unexpected device name");
    let os = NSProcessInfo::processInfo().operatingSystemVersion();
    let os_version = format!(
        "{}.{}.{}",
        os.majorVersion, os.minorVersion, os.patchVersion
    );

    let started = since_epoch();
    print_step("create");
    let creations = (0..CREATIONS)
        .map(|index| {
            let salt = fresh_salt(started.as_nanos(), index);
            ns(create(&device, cell, salt).1)
        })
        .collect();

    let input = kernel.input();
    let input_bytes = bytes_of(&input);
    let src = buffer(&device, &input_bytes);
    let dst = buffer(&device, &vec![0; input_bytes.len()]);
    let (pipeline, _) = create(&device, cell, FIXED_SALT);
    print_step("submit");
    let groups = kernel.elements() / GROUP_THREADS;
    let submissions: Vec<Submission> = (0..request.counts.total())
        .map(|_| submit(&device, &pipeline, [&src, &dst], groups))
        .collect();
    let ended = since_epoch();
    assert!(
        has_gpu_time(&submissions),
        "no submission returned a GPU time"
    );

    print_step("compare");
    let output = must(
        "read back",
        device.download_blocking(&dst, 0, input_bytes.len() as u64),
    );
    let reference = bytes_of(&kernel.reference(FIXED_SALT, &input));
    assert!(
        output == reference,
        "the output differs from the CPU reference"
    );

    CostLine {
        cell,
        request,
        launch_unix_ns,
        release: !is_debug_build(),
        os_version,
        device_name,
        creations,
        submissions,
        kernel_sha256: sha256_bytes(kernel.source(FIXED_SALT).as_bytes()),
        input_sha256: sha256_bytes(&input_bytes),
        output_sha256: sha256_bytes(&output),
        program_sha256,
        started_unix_s: started.as_secs(),
        ended_unix_s: ended.as_secs(),
    }
}

/// 組を 1 つ測る子。守りを通らなければ落ちる。
#[test]
#[ignore = "touches the Metal device; started by the other tests of this module"]
fn child() {
    let Some(cell) = std::env::var_os(CELL) else {
        return;
    };
    let request = require_request();
    watch_parent(request.counts.self_limit());
    let cell = cell.to_str().and_then(Cell::parse).expect("cell");
    assert!(
        has_only_the_variables(cell.arm.variables(), std::env::vars_os()),
        "the environment of the child is not the one of the arm"
    );
    let launch = std::env::var(LAUNCH).expect("launch");
    let launch = launch.parse().expect("launch");
    let program = std::fs::read(std::env::current_exe().expect("current_exe")).expect("program");
    let program_sha256 = sha256_bytes(&program);
    drop(program);
    let line = measure(cell, request, launch, program_sha256);
    println!("{COST_MARK}{line}");
    print_done();
}

/// `kernel` の組を決まった順に 1 つずつ子で測り、結果の行を出す。落ちた子があれば、そこで止める。
fn run_kernel(kernel: Kernel) {
    let request = require_request();
    let _guard = ONE_AT_A_TIME
        .lock()
        .expect("an earlier child did not pass its guards");
    let (_, module) = module_path!().split_once("::").expect("module path");
    let launch = ns(since_epoch()).to_string();
    for cell in Cell::plan(kernel) {
        let id = cell.id();
        let test = format!("{module}::child");
        let mut command =
            child_command_with(cell.arm.variables(), &test, CELL, &id).expect("current_exe");
        command.env(LAUNCH, &launch);
        // 標準エラーには伏せていない文が出うるので、出力に写さない。
        command.stderr(Stdio::null());
        let finished = run(command, request.counts.child_limit()).expect("run the child");
        match judge_line(&finished, COST_MARK) {
            Ok(line) => println!("{line}"),
            Err(reason) => panic!("{id}: {reason}"),
        }
    }
}

#[test]
#[ignore = "touches the Metal device and measures time; needs Apple6 and macOS 15 or later"]
fn cost_1_memory() {
    run_kernel(Kernel::Memory);
}

#[test]
#[ignore = "touches the Metal device and measures time; needs Apple6 and macOS 15 or later"]
fn cost_2_arithmetic() {
    run_kernel(Kernel::Arithmetic);
}
