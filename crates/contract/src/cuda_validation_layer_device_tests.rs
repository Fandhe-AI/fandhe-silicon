//! 検証の層の有無で CUDA の device の値を比べる試験（TASK-1566 のポインタ）。
//!
//! 同じメモリ・キュー・計算の投入・問合せの組の呼び出しの列を層なしと層つきの device へ流して値を比べ、
//! 誤用が層つきのときは中の device より先に拒まれ、層の `Err` が開いた範囲へ 1 件入ることを確かめる。
//! 契約の crate の単体試験のビルドの中にだけ置き、device の要る試験はすべて `#[ignore]` 付き。
//! 部品とその試験は、この module を含むビルドの条件（`lib.rs` の cfg）を満たすときに流れる。

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::SubmitToken;
use fandhe_silicon_core::memory::BufferHandle;

/// `ContractError` の variant の名前だけを取り出す。中の文字列と欄は落とす。
fn variant_name(e: &ContractError) -> String {
    format!("{e:?}")
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

/// 比べる値の見せ方。handle・識別子・トークンの数値は `None` にして落とす。
trait Shown {
    fn shown(&self) -> Option<String>;
}

impl Shown for () {
    fn shown(&self) -> Option<String> {
        None
    }
}

impl Shown for Vec<u8> {
    fn shown(&self) -> Option<String> {
        Some(format!("{self:?}"))
    }
}

impl Shown for usize {
    fn shown(&self) -> Option<String> {
        Some(format!("{self}"))
    }
}

impl Shown for BufferHandle {
    fn shown(&self) -> Option<String> {
        None
    }
}

impl Shown for SubmitToken {
    fn shown(&self) -> Option<String> {
        None
    }
}

/// 呼び出しの結果を、成否・`Err` の種類・読み戻したバイト列だけを残した 1 行にする。
fn outcome<T: Shown>(label: &str, result: &Result<T, ContractError>) -> String {
    match result {
        Ok(v) => match v.shown() {
            Some(s) => format!("{label}: Ok {s}"),
            None => format!("{label}: Ok"),
        },
        Err(e) => format!("{label}: Err {}", variant_name(e)),
    }
}

#[cfg(test)]
mod pure_tests {
    use super::*;

    #[test]
    fn outcome_keeps_the_variant_and_bytes_and_drops_ids_and_messages() {
        let usage = fandhe_silicon_core::memory::BufferUsage::UPLOAD;
        let a = Ok(BufferHandle::__backend_new(1, 10, 100, 16, usage));
        let b = Ok(BufferHandle::__backend_new(2, 20, 200, 16, usage));
        assert_eq!(outcome("allocate", &a), outcome("allocate", &b));

        let m1: Result<(), ContractError> = Err(ContractError::InvalidArgument("one".into()));
        let m2: Result<(), ContractError> = Err(ContractError::InvalidArgument("two".into()));
        let v: Result<(), ContractError> = Err(ContractError::ValidationFailed("one".into()));
        assert_eq!(outcome("op", &m1), outcome("op", &m2));
        assert_ne!(outcome("op", &m1), outcome("op", &v));
        assert_eq!(variant_name(&ContractError::Timeout), "Timeout");

        let x: Result<Vec<u8>, ContractError> = Ok(vec![1, 2, 3]);
        let y: Result<Vec<u8>, ContractError> = Ok(vec![1, 2, 4]);
        assert_ne!(outcome("read", &x), outcome("read", &y));
        assert!(outcome("read", &x).contains("[1, 2, 3]"));
    }
}

mod device {
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Duration;

    use super::{outcome, variant_name};
    use crate::backend_cuda::CudaDeviceProvider;
    use crate::dispatch_flow;
    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::Device;
    use fandhe_silicon_core::error::ContractError;
    use fandhe_silicon_core::error_scope::{ErrorFilter, ErrorScopes};
    use fandhe_silicon_core::execution::{Binding, BindingLayout, PipelineHandle, PipelineInput};
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};
    use fandhe_silicon_core::validation_layer::ValidationLayer;

    const LIMIT: Duration = Duration::from_secs(60);
    /// 確保で使う、読み書きと計算の全部の用途。
    fn all() -> BufferUsage {
        BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD
    }

    /// 本体を別のスレッドで流し、上限の時間で打ち切る。device は本体の中で作る。
    /// 打ち切ったときは子のスレッドと device を残して panic する（試験の process ごと終わる前提）。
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

    fn new_device() -> Box<dyn Device> {
        dispatch_flow::open_device::<CudaDeviceProvider>(BackendKind::Cuda)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    fn layered() -> Box<dyn Device> {
        Box::new(ValidationLayer::new(new_device()))
    }

    type Fetched = Arc<Mutex<Vec<Result<Vec<u8>, ContractError>>>>;

    /// `download_async` を呼び、返った直後に受け取った結果を取り出す。
    fn fetch_async(
        device: &dyn Device,
        buffer: &BufferHandle,
        offset: u64,
        len: u64,
    ) -> Vec<Result<Vec<u8>, ContractError>> {
        let slot: Fetched = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&slot);
        device.memory().download_async(
            buffer,
            offset,
            len,
            Box::new(move |r| sink.lock().unwrap().push(r)),
        );
        std::mem::take(&mut *slot.lock().unwrap())
    }

    fn pattern() -> Vec<u8> {
        (0..64u8).collect()
    }

    /// `correct_run` が返す行の数。段を足し引きしたらここも直す。
    const CORRECT_RUN_LINES: usize = 17;

    /// 正しいメモリとキューの操作の列を流し、段ごとの結果を行にして返す。
    fn correct_run(device: &dyn Device) -> Vec<String> {
        let mut log = Vec::new();
        let memory = device.memory();
        let queue = device.queue();

        let a = memory.allocate(64, all());
        log.push(outcome("allocate a", &a));
        let t = memory.allocate(64, all());
        log.push(outcome("allocate t", &t));
        let r = memory.allocate(64, BufferUsage::DOWNLOAD);
        log.push(outcome("allocate r", &r));
        let w = memory.allocate(64, BufferUsage::UPLOAD);
        log.push(outcome("allocate w", &w));
        let (a, t, r, w) = (a.unwrap(), t.unwrap(), r.unwrap(), w.unwrap());

        log.push(outcome("upload a", &memory.upload(&a, 0, &pattern())));
        log.push(outcome("upload t", &memory.upload(&t, 0, &[0xA5; 64])));
        log.push(outcome("upload w", &memory.upload(&w, 0, &[3; 16])));

        let back = memory.download_blocking(&a, 0, 64);
        assert_eq!(back.as_deref(), Ok(pattern().as_slice()));
        log.push(outcome("download a", &back));
        let only: Result<usize, ContractError> =
            memory.download_blocking(&r, 0, 16).map(|v| v.len());
        log.push(outcome("download r", &only));

        let got = fetch_async(device, &a, 8, 16);
        log.push(format!("async callbacks: {}", got.len()));
        assert_eq!(got.len(), 1);
        for g in &got {
            log.push(outcome("async a", g));
        }
        assert_eq!(got[0].as_deref(), Ok(&pattern()[8..24]));

        let mut enc = queue.create_encoder();
        log.push(outcome(
            "copy a to t",
            &memory.copy_buffer_to_buffer(&mut enc, &a, 0, &t, 16, 16),
        ));
        log.push(outcome(
            "clear t",
            &memory.clear_buffer(&mut enc, &t, 32, 16),
        ));
        log.push(outcome(
            "copy r to w",
            &memory.copy_buffer_to_buffer(&mut enc, &r, 0, &w, 0, 16),
        ));
        let token = queue.submit(enc, &[]);
        log.push(outcome("submit", &token));
        let waited = queue.wait_blocking(token.unwrap(), Some(LIMIT));
        log.push(outcome("wait", &waited));

        let after = memory.download_blocking(&t, 0, 64);
        let bytes = after.as_ref().expect("read t");
        assert_eq!(&bytes[0..16], &[0xA5; 16]);
        assert_eq!(&bytes[16..32], &pattern()[0..16]);
        assert_eq!(&bytes[32..48], &[0; 16]);
        assert_eq!(&bytes[48..64], &[0xA5; 16]);
        log.push(outcome("download t", &after));

        memory.free(a);
        memory.free(t);
        memory.free(r);
        memory.free(w);
        log
    }

    // ERR-78
    #[test]
    #[ignore = "requires a CUDA device"]
    fn correct_memory_calls_return_the_same_values_with_and_without_the_layer() {
        within(|| {
            let bare = correct_run(&*new_device());
            let layer = correct_run(&*layered());
            assert_eq!(bare.len(), CORRECT_RUN_LINES);
            assert_eq!(bare, layer);
        });
    }

    /// 拒否の形を照らす。層なしは常時の検査の `InvalidArgument`、層つきは操作の名前で始まる `ValidationFailed`。
    fn assert_rejected(e: &ContractError, is_layered: bool, op: &str) {
        if is_layered {
            match e {
                ContractError::ValidationFailed(m) => {
                    assert!(m.starts_with(&format!("{op}: ")), "{m}")
                }
                other => panic!(
                    "{op}: expected ValidationFailed, got {}",
                    variant_name(other)
                ),
            }
        } else {
            assert!(
                matches!(e, ContractError::InvalidArgument(_)),
                "{op}: {}",
                variant_name(e)
            );
        }
    }

    fn misuse_run(device: &dyn Device, is_layered: bool) -> String {
        let memory = device.memory();
        let queue = device.queue();

        // upload: 先が DOWNLOAD だけ。拒まれた後も中身は変わらない。
        let dst = memory.allocate(64, BufferUsage::DOWNLOAD).unwrap();
        let before = memory.download_blocking(&dst, 0, 64).unwrap();
        let e = memory.upload(&dst, 0, &[7; 16]).unwrap_err();
        assert_rejected(&e, is_layered, "upload");
        assert_eq!(memory.download_blocking(&dst, 0, 64).unwrap(), before);
        memory.free(dst);

        // 解放後の handle への upload: 層は用途を覚えていない handle を照らさず中へ渡す。
        // そのため層の有無で同じ種類の Err が返る。
        let live = memory.allocate(64, all()).unwrap();
        let stale = BufferHandle::__backend_new(
            live.__backend_generation(),
            live.__backend_id(),
            live.__backend_device_id(),
            64,
            all(),
        );
        memory.free(live);
        let e = memory.upload(&stale, 0, &[1; 4]).unwrap_err();
        let stale_kind = variant_name(&e);

        // download_blocking: 元が UPLOAD だけ。
        let src = memory.allocate(64, BufferUsage::UPLOAD).unwrap();
        let e = memory.download_blocking(&src, 0, 16).unwrap_err();
        assert_rejected(&e, is_layered, "download_blocking");

        // download_async: callback が呼び出しの中で 1 回、Err で呼ばれる。
        let mut got = fetch_async(device, &src, 0, 16);
        assert_eq!(got.len(), 1);
        let e = got.remove(0).unwrap_err();
        assert_rejected(&e, is_layered, "download_async");

        // copy の元の誤用: 拒まれた直後に、同じ記録先へ正しいコピーを足して投入できる。
        let good = memory.allocate(64, all()).unwrap();
        let sink = memory.allocate(64, all()).unwrap();
        memory.upload(&good, 0, &[0x22; 64]).unwrap();
        memory.upload(&sink, 0, &pattern()).unwrap();
        let mut enc = queue.create_encoder();
        let e = memory
            .copy_buffer_to_buffer(&mut enc, &src, 0, &sink, 0, 16)
            .unwrap_err();
        assert_rejected(&e, is_layered, "copy_buffer_to_buffer");
        memory
            .copy_buffer_to_buffer(&mut enc, &good, 0, &sink, 32, 16)
            .unwrap();
        let token = queue.submit(enc, &[]).unwrap();
        queue.wait_blocking(token, Some(LIMIT)).unwrap();
        let bytes = memory.download_blocking(&sink, 0, 64).unwrap();
        assert_eq!(&bytes[0..16], &pattern()[0..16]);
        assert_eq!(&bytes[32..48], &[0x22; 16]);
        memory.free(src);
        memory.free(sink);

        // copy の先の誤用: 先が DOWNLOAD だけ。拒否の前後で中身が変わらない。
        let bad_dst = memory.allocate(64, BufferUsage::DOWNLOAD).unwrap();
        let before = memory.download_blocking(&bad_dst, 0, 64).unwrap();
        let mut enc = queue.create_encoder();
        let e = memory
            .copy_buffer_to_buffer(&mut enc, &good, 0, &bad_dst, 0, 16)
            .unwrap_err();
        assert_rejected(&e, is_layered, "copy_buffer_to_buffer");
        let token = queue.submit(enc, &[]).unwrap();
        queue.wait_blocking(token, Some(LIMIT)).unwrap();
        assert_eq!(memory.download_blocking(&bad_dst, 0, 64).unwrap(), before);
        memory.free(bad_dst);
        memory.free(good);
        stale_kind
    }

    // ERR-78
    #[test]
    #[ignore = "requires a CUDA device"]
    fn memory_misuse_is_rejected_before_the_inner_device() {
        within(|| {
            let bare = misuse_run(&*new_device(), false);
            let layer = misuse_run(&*layered(), true);
            assert_eq!(bare, layer);
        });
    }

    // ERR-78
    #[test]
    #[ignore = "requires a CUDA device"]
    fn layer_is_checked_before_the_always_on_checks_on_the_device() {
        within(|| {
            for is_layered in [false, true] {
                let device = if is_layered { layered() } else { new_device() };
                let dst = device.memory().allocate(16, BufferUsage::DOWNLOAD).unwrap();
                let e = device.memory().upload(&dst, 8, &[0u8; 16]).unwrap_err();
                assert_rejected(&e, is_layered, "upload");
                device.memory().free(dst);
            }
        });
    }

    const ENTRY: &str = "add_one";
    const KERNEL: &str = r#"extern "C" __global__ void add_one(const unsigned int* input, unsigned int* output) { unsigned int i = blockIdx.x; output[i] = input[i] + 1u; }"#;
    const ELEMENTS: u32 = 64;
    const OUT_BYTES: u64 = ELEMENTS as u64 * 4;

    fn to_bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// 入力。最後の要素は桁あふれの折り返しを含める。
    fn add_input_words() -> Vec<u32> {
        let mut v: Vec<u32> = (0..ELEMENTS).collect();
        v[ELEMENTS as usize - 1] = u32::MAX;
        v
    }

    fn add_input() -> Vec<u8> {
        to_bytes(&add_input_words())
    }

    /// 期待。device の経路とは別に、CPU の計算だけから作る。
    fn add_expected() -> Vec<u8> {
        to_bytes(
            &add_input_words()
                .iter()
                .map(|x| x.wrapping_add(1))
                .collect::<Vec<_>>(),
        )
    }

    fn add_pipeline(device: &dyn Device) -> Result<PipelineHandle, ContractError> {
        device.compute().expect("compute").create_pipeline(
            PipelineInput::CudaC {
                source: KERNEL,
                entry_point: ENTRY,
            },
            &BindingLayout::new(vec![0, 1]),
        )
    }

    fn unit<T>(r: &Result<T, ContractError>) -> Result<(), ContractError> {
        r.as_ref().map(|_| ()).map_err(Clone::clone)
    }

    /// `dispatch_run` が返す行の数。段を足し引きしたらここも直す。
    const DISPATCH_RUN_LINES: usize = 7;

    /// 計算の投入を含む正しい列を流し、段ごとの結果と出力のバイト列を行にして返す。
    fn dispatch_run(device: &dyn Device) -> Vec<String> {
        let mut log = Vec::new();
        let memory = device.memory();
        let queue = device.queue();

        let pipeline = add_pipeline(device);
        log.push(outcome("create pipeline", &unit(&pipeline)));
        let pipeline = pipeline.unwrap();
        let src = memory.allocate(OUT_BYTES, all()).unwrap();
        let dst = memory.allocate(OUT_BYTES, all()).unwrap();
        log.push(outcome("upload src", &memory.upload(&src, 0, &add_input())));
        log.push(outcome(
            "upload dst",
            &memory.upload(&dst, 0, &[0; OUT_BYTES as usize]),
        ));

        let mut enc = queue.create_encoder();
        log.push(outcome(
            "dispatch",
            &queue.dispatch(
                &mut enc,
                &pipeline,
                &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                [ELEMENTS, 1, 1],
            ),
        ));
        let token = queue.submit(enc, &[]);
        log.push(outcome("submit", &token));
        log.push(outcome(
            "wait",
            &queue.wait_blocking(token.unwrap(), Some(LIMIT)),
        ));
        let out = memory.download_blocking(&dst, 0, OUT_BYTES);
        assert_eq!(out.as_deref(), Ok(add_expected().as_slice()));
        log.push(outcome("download dst", &out));
        memory.free(src);
        memory.free(dst);
        log
    }

    // ERR-78
    #[test]
    #[ignore = "requires a CUDA device"]
    fn correct_dispatch_returns_the_same_output_with_and_without_the_layer() {
        within(|| {
            let bare = dispatch_run(&*new_device());
            let layer = dispatch_run(&*layered());
            assert_eq!(bare.len(), DISPATCH_RUN_LINES);
            assert_eq!(bare, layer);
        });
    }

    /// `STORAGE` の無い出力を束ねた投入を拒ませ、同じ記録先へ正しい投入を足して出力を確かめる。
    fn dispatch_misuse_run(device: &dyn Device, is_layered: bool) {
        let memory = device.memory();
        let queue = device.queue();
        let pipeline = add_pipeline(device).unwrap();
        let src = memory.allocate(OUT_BYTES, all()).unwrap();
        let dst = memory.allocate(OUT_BYTES, all()).unwrap();
        let bad = memory
            .allocate(OUT_BYTES, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
            .unwrap();
        memory.upload(&src, 0, &add_input()).unwrap();
        memory.upload(&dst, 0, &[0; OUT_BYTES as usize]).unwrap();
        let marks: Vec<u8> = (0..OUT_BYTES as usize).map(|i| (i % 251) as u8).collect();
        memory.upload(&bad, 0, &marks).unwrap();

        let mut enc = queue.create_encoder();
        let e = queue
            .dispatch(
                &mut enc,
                &pipeline,
                &[Binding::new(0, &src, 0), Binding::new(1, &bad, 0)],
                [ELEMENTS, 1, 1],
            )
            .unwrap_err();
        assert_rejected(&e, is_layered, "dispatch");
        queue
            .dispatch(
                &mut enc,
                &pipeline,
                &[Binding::new(0, &src, 0), Binding::new(1, &dst, 0)],
                [ELEMENTS, 1, 1],
            )
            .unwrap();
        let token = queue.submit(enc, &[]).unwrap();
        queue.wait_blocking(token, Some(LIMIT)).unwrap();
        assert_eq!(
            memory.download_blocking(&dst, 0, OUT_BYTES).unwrap(),
            add_expected()
        );
        assert_eq!(memory.download_blocking(&bad, 0, OUT_BYTES).unwrap(), marks);
        memory.free(src);
        memory.free(dst);
        memory.free(bad);
    }

    // ERR-78
    #[test]
    #[ignore = "requires a CUDA device"]
    fn dispatch_misuse_is_rejected_and_the_encoder_stays_usable() {
        within(|| {
            dispatch_misuse_run(&*new_device(), false);
            dispatch_misuse_run(&*layered(), true);
        });
    }

    /// 組の作成・誤用の拒否・正しい解決の結果を行にして返す。値は長さだけを残す。
    fn query_run(device: &dyn Device, is_layered: bool) -> Vec<String> {
        let mut log = Vec::new();
        let ops = device.query_sets().expect("query_sets");
        let set = ops.create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, 2));
        log.push(outcome("create query set", &unit(&set)));
        let set = set.unwrap_or_else(|e| panic!("create_query_set: {}", variant_name(&e)));
        let memory = device.memory();
        let queue = device.queue();
        let bad = memory
            .allocate(256, BufferUsage::UPLOAD | BufferUsage::DOWNLOAD)
            .unwrap();
        let good = memory
            .allocate(
                256,
                BufferUsage::QUERY_RESOLVE | BufferUsage::DOWNLOAD | BufferUsage::UPLOAD,
            )
            .unwrap();
        let marks: Vec<u8> = (0..=255u8).collect();
        memory.upload(&bad, 0, &marks).unwrap();
        memory.upload(&good, 0, &[0; 256]).unwrap();

        let mut enc = queue.create_encoder();
        ops.write_timestamp(&mut enc, &set, 0).unwrap();
        ops.write_timestamp(&mut enc, &set, 1).unwrap();
        let e = ops
            .resolve_query_set(&mut enc, &set, 0, 2, &bad, 0)
            .unwrap_err();
        assert_rejected(&e, is_layered, "resolve_query_set");
        ops.resolve_query_set(&mut enc, &set, 0, 2, &good, 0)
            .unwrap();
        let token = queue.submit(enc, &[]);
        log.push(outcome("submit", &token));
        let waited = queue.wait_blocking(token.unwrap(), Some(LIMIT));
        log.push(outcome("wait", &waited));
        // 層の有無で同じエラーが返っても通らないよう、正常な解決の成功を直接確かめる。
        assert!(waited.is_ok(), "wait: {:?}", waited.as_ref().err());
        let read = memory.download_blocking(&good, 0, 256).map(|v| v.len());
        log.push(outcome("download good", &read));
        assert_eq!(read.as_ref().ok(), Some(&256), "download good");
        assert_eq!(memory.download_blocking(&bad, 0, 256).unwrap(), marks);
        ops.destroy(set);
        memory.free(bad);
        memory.free(good);
        log
    }

    // ERR-78
    #[test]
    #[ignore = "requires a CUDA device"]
    fn query_resolve_misuse_is_rejected_before_the_inner_device() {
        within(|| {
            let bare = query_run(&*new_device(), false);
            let layer = query_run(&*layered(), true);
            assert_eq!(bare, layer);
        });
    }

    // ERR-78
    #[test]
    #[ignore = "requires a CUDA device"]
    fn the_layer_error_enters_the_open_scope_once_on_the_device() {
        within(|| {
            let layer = ValidationLayer::new(new_device());
            let dst = layer.memory().allocate(64, BufferUsage::DOWNLOAD).unwrap();
            let starts_with_upload = |e: &ContractError| matches!(e, ContractError::ValidationFailed(m) if m.starts_with("upload: "));

            let scope = layer
                .inner()
                .errors()
                .push_error_scope(ErrorFilter::Validation);
            let e = layer.memory().upload(&dst, 0, &[7; 16]).unwrap_err();
            assert!(starts_with_upload(&e), "{}", variant_name(&e));
            // 件数 0 は、範囲に入ったのが層の `Err` の 1 件だけで、中の包みの写しが無いことを示す。
            assert_eq!(scope.suppressed_count(), 0);
            let recorded = scope.pop().unwrap();
            assert!(
                recorded.as_ref().is_some_and(starts_with_upload),
                "{recorded:?}"
            );

            let e = layer.memory().upload(&dst, 0, &[7; 16]).unwrap_err();
            assert!(starts_with_upload(&e), "{}", variant_name(&e));
            let later = layer
                .inner()
                .errors()
                .push_error_scope(ErrorFilter::Validation);
            assert_eq!(later.pop(), Ok(None));
            layer.memory().free(dst);
        });
    }
}
