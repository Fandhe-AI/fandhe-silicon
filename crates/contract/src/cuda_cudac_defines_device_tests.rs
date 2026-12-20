//! CUDA の device の上で、`CudaCWithOptions` に渡した定数の定義がカーネルの出力の値に届くことを確かめる試験（TASK-1679 のポインタ）。
//! device の要る試験だけが ignore 属性付きで、ソースと期待を確かめる純粋な試験は CI で流れる。
//! 契約の crate の単体試験のビルドの中にだけ置く。失敗の文言は固定の英語で値・ログを含めない。

use std::sync::mpsc;
use std::time::Duration;

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CudaCOptions, CudaDefine, FunctionConstantValue, PipelineInput,
};
use fandhe_silicon_core::memory::BufferUsage;

use crate::backend_cuda::CudaDeviceProvider;
use crate::dispatch_flow::{self, RunError, error_kind};

/// device の部分（device の作成から最後の解放まで）の上限。
const LIMIT: Duration = Duration::from_secs(60);

/// 入口名。ソースの中でほかの語の部分文字列にならない名前にする。
pub(crate) const ENTRY: &str = "defines_probe";

/// 出力の語数。
pub(crate) const WORDS: usize = 6;

/// 定義した 5 つのマクロの値を、スレッド 0 だけが `out[0..6]` に書くソース。`#include` は置かない。
pub(crate) const SOURCE: &str = r#"extern "C" __global__ void defines_probe(unsigned int* out) {
    if (threadIdx.x != 0 || blockIdx.x != 0) {
        return;
    }
    constexpr unsigned int K = U_VAL * 2u;
    out[0] = U_VAL;
    out[1] = (unsigned int)(I_VAL);
    out[2] = __float_as_uint(F_VAL);
#if B_VAL
    out[3] = 1u;
#else
    out[3] = 0u;
#endif
#ifdef FLAG
    out[4] = 1u;
#else
    out[4] = 0u;
#endif
    out[5] = K;
}
"#;

/// 定義の組。`flag` が `None` のときは `FLAG` を渡さない。
pub(crate) struct DefineSet {
    u: u32,
    i: i32,
    f: f32,
    b: bool,
    flag: Option<bool>,
}

/// 定義の組 A（`FLAG` を渡す）。
pub(crate) const SET_A: DefineSet = DefineSet {
    u: 16,
    i: -5,
    f: -1.5,
    b: true,
    flag: Some(false),
};

/// 定義の組 B（`FLAG` を渡さない）。
pub(crate) const SET_B: DefineSet = DefineSet {
    u: u32::MAX,
    i: i32::MIN,
    f: 0.1,
    b: false,
    flag: None,
};

impl DefineSet {
    /// `with_defines` に渡す定義の列。
    pub(crate) fn defines(&self) -> Vec<CudaDefine<'static>> {
        let mut v = vec![
            CudaDefine {
                name: "U_VAL",
                value: FunctionConstantValue::U32(self.u),
            },
            CudaDefine {
                name: "I_VAL",
                value: FunctionConstantValue::I32(self.i),
            },
            CudaDefine {
                name: "F_VAL",
                value: FunctionConstantValue::F32(self.f),
            },
            CudaDefine {
                name: "B_VAL",
                value: FunctionConstantValue::Bool(self.b),
            },
        ];
        if let Some(flag) = self.flag {
            v.push(CudaDefine {
                name: "FLAG",
                value: FunctionConstantValue::Bool(flag),
            });
        }
        v
    }

    /// カーネルが書くはずの 6 語。値から Rust の側で組む。
    pub(crate) fn expected(&self) -> [u32; WORDS] {
        [
            self.u,
            self.i as u32,
            self.f.to_bits(),
            u32::from(self.b),
            u32::from(self.flag.is_some()),
            self.u.wrapping_mul(2),
        ]
    }
}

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

/// ソースは入口をちょうど 1 つ宣言し、`#include` を持たず、5 つのマクロ名を使う。
#[test]
fn the_source_declares_one_entry_and_no_include() {
    assert_eq!(SOURCE.matches(ENTRY).count(), 1);
    assert!(!SOURCE.contains("#include"));
    for name in ["U_VAL", "I_VAL", "F_VAL", "B_VAL", "FLAG"] {
        assert!(SOURCE.contains(name));
    }
}

/// 期待の 6 語は、定義の値から手で置いた数と一致する。
#[test]
fn expected_words_follow_the_defines() {
    assert_eq!(SET_A.expected(), [16, 0xFFFF_FFFB, 0xBFC0_0000, 1, 1, 32]);
    assert_eq!(
        SET_B.expected(),
        [u32::MAX, 0x8000_0000, 0x3DCC_CCCD, 0, 0, 0xFFFF_FFFE]
    );
    assert_eq!(SET_A.defines().len(), 5);
    assert_eq!(SET_B.defines().len(), 4);
}

// ART-135
/// 定義の組 A・B のそれぞれで、渡した定数の値がカーネルの出力の 6 語にビットで一致して届く。
#[test]
#[ignore = "requires a CUDA device"]
fn defines_reach_the_kernel_values() {
    within(|| {
        let device = open_device().unwrap_or_else(|e| panic!("{e}"));
        let compute = device.compute().expect("compute");
        let memory = device.memory();
        let queue = device.queue();
        let bytes = (WORDS * 4) as u64;
        for set in [&SET_A, &SET_B] {
            let defines = set.defines();
            let p = ok(
                "create_pipeline",
                compute.create_pipeline(
                    PipelineInput::CudaCWithOptions {
                        source: SOURCE,
                        entry_point: ENTRY,
                        options: CudaCOptions::new().with_defines(&defines),
                    },
                    &BindingLayout::new(vec![0]),
                ),
            );
            let out = ok(
                "allocate",
                memory.allocate(
                    bytes,
                    BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
                ),
            );
            ok(
                "upload",
                memory.upload(&out, 0, &u32_bytes(&[0xA5A5_A5A5; WORDS])),
            );
            let mut enc = queue.create_encoder();
            ok(
                "dispatch",
                queue.dispatch(&mut enc, &p, &[Binding::new(0, &out, 0)], [1, 1, 1]),
            );
            let token = ok("submit", queue.submit(enc, &[]));
            ok(
                "wait_blocking",
                queue.wait_blocking(token, Some(Duration::from_secs(10))),
            );
            let got = ok("download", memory.download_blocking(&out, 0, bytes));
            assert_eq!(bytes_u32(&got), set.expected());
            memory.free(out);
        }
    });
}

// ART-135
/// 名前が空の定義は、コンパイルの前に `create_pipeline` が `InvalidArgument` で拒む。
#[test]
#[ignore = "requires a CUDA device"]
fn invalid_define_is_rejected_before_compiling() {
    within(|| {
        let device = open_device().unwrap_or_else(|e| panic!("{e}"));
        let compute = device.compute().expect("compute");
        let defines = [CudaDefine {
            name: "",
            value: FunctionConstantValue::U32(1),
        }];
        let r = compute.create_pipeline(
            PipelineInput::CudaCWithOptions {
                source: SOURCE,
                entry_point: ENTRY,
                options: CudaCOptions::new().with_defines(&defines),
            },
            &BindingLayout::new(vec![0]),
        );
        assert!(matches!(r, Err(ContractError::InvalidArgument(_))));
    });
}
