//! CUDA の device の上で、`UNIFORM` を申告したバッファをカーネルのポインタ引数として渡して走らせ、
//! 出力を CPU の参照と比べる device の要る試験（TASK-1812 のポインタ）。
//! `STORAGE` を欠く束縛はカーネルが走る前に拒まれることも確かめる。
//! 契約の crate の単体試験のビルドの中にだけ置き、どの試験も ignore 属性付き。失敗の文言は固定の英語で値を含めない。

use std::sync::mpsc;
use std::time::Duration;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineHandle, PipelineInput};
use fandhe_silicon_core::memory::BufferUsage;

use crate::backend_cuda::CudaDeviceProvider;
use crate::dispatch_flow::{self, RunError, error_kind};

/// device の部分（device の作成から最後の解放まで）の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// 入口名。
const ENTRY: &str = "add_one";

/// ブロックの添字が要素の添字になる加算。グリッドは要素数ちょうどで、範囲の引数は持たない。
const SOURCE: &str = r#"extern "C" __global__ void add_one(const unsigned int* input, unsigned int* output) { unsigned int i = blockIdx.x; output[i] = input[i] + 1u; }"#;

/// 要素数。
const LEN: usize = 64;

/// `body` を別のスレッドで流し、`LIMIT` を過ぎたら失敗とする。`body` の panic はそのまま送り直す。
fn within(body: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        body();
        let _ = sender.send(());
    });
    match receiver.recv_timeout(LIMIT) {
        Ok(()) => {
            let _ = handle.join();
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            if let Err(payload) = handle.join() {
                std::panic::resume_unwind(payload);
            }
            panic!("the test body ended without reporting");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => {
            panic!("the test body did not end within {LIMIT:?}")
        }
    }
}

fn open_device() -> Result<Box<dyn Device>, RunError> {
    dispatch_flow::open_device::<CudaDeviceProvider>(BackendKind::Cuda)
}

/// 失敗の値を種類の語に写して panic する。値は出さない。
fn ok<T>(step: &str, r: Result<T, ContractError>) -> T {
    r.unwrap_or_else(|e| panic!("{step} failed: {}", error_kind(&e)))
}

fn u32_bytes(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn bytes_u32(bytes: &[u8]) -> Vec<u32> {
    let (chunks, _) = bytes.as_chunks::<4>();
    chunks.iter().map(|c| u32::from_ne_bytes(*c)).collect()
}

/// 決まった入力の列。最後の要素は桁あふれの折り返しを含める。
fn input_values() -> Vec<u32> {
    let mut v: Vec<u32> = (0..LEN as u32)
        .map(|i| i.wrapping_mul(2_654_435_761))
        .collect();
    v[LEN - 1] = u32::MAX;
    v
}

/// 期待。device の経路とは別に、CPU の計算だけから作る。
fn cpu_reference(input: &[u32]) -> Vec<u32> {
    input.iter().map(|v| v.wrapping_add(1)).collect()
}

fn pipeline(device: &dyn Device) -> PipelineHandle {
    let compute = device.compute().expect("compute");
    ok(
        "create_pipeline",
        compute.create_pipeline(
            PipelineInput::CudaC {
                source: SOURCE,
                entry_point: ENTRY,
            },
            &BindingLayout::new(vec![0, 1]),
        ),
    )
}

/// `UNIFORM` を申告した入力を slot 0 に束縛して走らせると、出力が CPU の参照とビットで一致し、入力は変わらない。
#[test]
#[ignore = "requires a CUDA device"]
fn a_uniform_declared_buffer_passed_as_a_kernel_argument_matches_the_cpu_reference() {
    within(|| {
        let device = open_device().unwrap_or_else(|e| panic!("{e}"));
        let p = pipeline(device.as_ref());
        let memory = device.memory();
        let bytes = (LEN * 4) as u64;
        let input = ok(
            "allocate",
            memory.allocate(
                bytes,
                BufferUsage::STORAGE
                    | BufferUsage::UNIFORM
                    | BufferUsage::UPLOAD
                    | BufferUsage::DOWNLOAD,
            ),
        );
        let output = ok(
            "allocate",
            memory.allocate(
                bytes,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            ),
        );
        let values = input_values();
        ok("upload", memory.upload(&input, 0, &u32_bytes(&values)));
        assert!(input.usage().contains(BufferUsage::UNIFORM));

        let queue = device.queue();
        let mut enc = queue.create_encoder();
        ok(
            "dispatch",
            queue.dispatch(
                &mut enc,
                &p,
                &[Binding::new(0, &input, 0), Binding::new(1, &output, 0)],
                [LEN as u32, 1, 1],
            ),
        );
        let token = ok("submit", queue.submit(enc, &[]));
        ok(
            "wait_blocking",
            queue.wait_blocking(token, Some(Duration::from_secs(10))),
        );

        let out = ok("download", memory.download_blocking(&output, 0, bytes));
        assert_eq!(bytes_u32(&out), cpu_reference(&values));
        let back = ok("download", memory.download_blocking(&input, 0, bytes));
        assert_eq!(bytes_u32(&back), values);
        memory.free(input);
        memory.free(output);
    });
}

/// `STORAGE` を欠く束縛は `dispatch` が `InvalidArgument` で拒み、積まれたものが無いので出力はゼロのままになる。
#[test]
#[ignore = "requires a CUDA device"]
fn a_storage_binding_without_storage_is_rejected_before_any_kernel_runs() {
    within(|| {
        let device = open_device().unwrap_or_else(|e| panic!("{e}"));
        let p = pipeline(device.as_ref());
        let memory = device.memory();
        let bytes = (LEN * 4) as u64;
        let input = ok(
            "allocate",
            memory.allocate(
                bytes,
                BufferUsage::UNIFORM | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            ),
        );
        let output = ok(
            "allocate",
            memory.allocate(
                bytes,
                BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
            ),
        );
        let values = input_values();
        let zeros = vec![0u32; LEN];
        ok("upload", memory.upload(&input, 0, &u32_bytes(&values)));
        ok("upload", memory.upload(&output, 0, &u32_bytes(&zeros)));

        let queue = device.queue();
        let mut enc = queue.create_encoder();
        let r = queue.dispatch(
            &mut enc,
            &p,
            &[Binding::new(0, &input, 0), Binding::new(1, &output, 0)],
            [LEN as u32, 1, 1],
        );
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
        let token = ok("submit", queue.submit(enc, &[]));
        ok(
            "wait_blocking",
            queue.wait_blocking(token, Some(Duration::from_secs(10))),
        );

        let out = ok("download", memory.download_blocking(&output, 0, bytes));
        assert_eq!(bytes_u32(&out), zeros);
        let back = ok("download", memory.download_blocking(&input, 0, bytes));
        assert_eq!(bytes_u32(&back), values);
        memory.free(input);
        memory.free(output);
    });
}
