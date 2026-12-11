//! Vulkan の背後実装の上で、`dispatch_checked` の既定の本体が `dispatch_ex` を呼ぶ回数を数える包みと、その試験（TASK-449 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。device の部分は `device` module にあり、ignore 属性付き。
//! エラーは固定の英語の文言で、値を含めない。

use std::cell::Cell;

use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use fandhe_silicon_core::execution::{
    Binding, CommandEncoder, CommandQueue, ConstantBinding, GpuTiming, ImportedSemaphoreHandle,
    PipelineHandle, SubmitToken, ThreadgroupMemory,
};

/// 内側の `CommandQueue` へ渡しつつ、`dispatch_ex` の呼び出しを数える包み。
///
/// `dispatch_checked` は上書きしない。既定の本体が検査を通したときだけ自分の `dispatch_ex` を呼ぶので、
/// 数は検査を通った呼び出しの数になる。
struct CountingQueue<'a> {
    inner: &'a dyn CommandQueue,
    calls: Cell<usize>,
}

impl<'a> CountingQueue<'a> {
    fn new(inner: &'a dyn CommandQueue) -> Self {
        Self {
            inner,
            calls: Cell::new(0),
        }
    }

    /// これまでの `dispatch_ex` の呼び出しの数。
    fn calls(&self) -> usize {
        self.calls.get()
    }
}

impl CommandQueue for CountingQueue<'_> {
    fn create_encoder(&self) -> CommandEncoder {
        self.inner.create_encoder()
    }

    fn submit(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.inner.submit(commands, wait)
    }

    fn submit_many(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.inner.submit_many(commands, after, wait)
    }

    fn poll(&self, token: SubmitToken) -> CompletionState {
        self.inner.poll(token)
    }

    fn on_complete(&self, token: SubmitToken, callback: Box<dyn FnOnce(CompletionState) + Send>) {
        self.inner.on_complete(token, callback);
    }

    fn wait_blocking(
        &self,
        token: SubmitToken,
        timeout: Option<std::time::Duration>,
    ) -> Result<(), ContractError> {
        self.inner.wait_blocking(token, timeout)
    }

    fn poll_ex(&self, token: SubmitToken) -> CompletionStateEx {
        self.inner.poll_ex(token)
    }

    fn submit_ex(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        retry: RetryPolicy,
    ) -> Result<SubmitToken, ContractError> {
        self.inner.submit_ex(commands, wait, retry)
    }

    #[cfg(feature = "ext-interop")]
    fn submit_exportable(
        &self,
        commands: CommandEncoder,
        wait: &[ImportedSemaphoreHandle],
        exportable: bool,
    ) -> Result<SubmitToken, ContractError> {
        self.inner.submit_exportable(commands, wait, exportable)
    }

    fn gpu_timing(&self, token: SubmitToken) -> GpuTiming {
        self.inner.gpu_timing(token)
    }

    fn dispatch_ex(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        consts: &[ConstantBinding<'_>],
        dispatch_dims: [u32; 3],
        threads_per_threadgroup: [u32; 3],
        threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<(), ContractError> {
        self.calls.set(self.calls.get() + 1);
        self.inner.dispatch_ex(
            encoder,
            pipeline,
            bindings,
            consts,
            dispatch_dims,
            threads_per_threadgroup,
            threadgroup_memory,
        )
    }

    fn dispatch(
        &self,
        encoder: &mut CommandEncoder,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        dispatch_dims: [u32; 3],
    ) -> Result<(), ContractError> {
        self.inner
            .dispatch(encoder, pipeline, bindings, dispatch_dims)
    }

    fn max_buffer_bytes(&self) -> u64 {
        self.inner.max_buffer_bytes()
    }
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::execution::{DType, OperandSpec};
    use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};

    use super::*;

    /// `dispatch_ex` の回数を持つ偽の queue。`dispatch_checked` は上書きしない。
    struct Fake {
        calls: Cell<usize>,
    }

    impl CommandQueue for Fake {
        fn create_encoder(&self) -> CommandEncoder {
            CommandEncoder::__backend_new(1, None)
        }
        fn submit(
            &self,
            _c: CommandEncoder,
            _w: &[ImportedSemaphoreHandle],
        ) -> Result<SubmitToken, ContractError> {
            Ok(SubmitToken::__backend_new(0, 0, 0))
        }
        fn submit_many(
            &self,
            _c: Vec<CommandEncoder>,
            _a: &[SubmitToken],
            _w: &[ImportedSemaphoreHandle],
        ) -> Result<SubmitToken, ContractError> {
            Ok(SubmitToken::__backend_new(0, 0, 0))
        }
        fn poll(&self, _t: SubmitToken) -> CompletionState {
            CompletionState::Complete
        }
        fn on_complete(&self, _t: SubmitToken, cb: Box<dyn FnOnce(CompletionState) + Send>) {
            cb(CompletionState::Complete);
        }
        fn wait_blocking(
            &self,
            _t: SubmitToken,
            _o: Option<std::time::Duration>,
        ) -> Result<(), ContractError> {
            Ok(())
        }
        fn dispatch_ex(
            &self,
            _e: &mut CommandEncoder,
            _p: &PipelineHandle,
            _b: &[Binding<'_>],
            _c: &[ConstantBinding<'_>],
            _d: [u32; 3],
            _t: [u32; 3],
            _m: &[ThreadgroupMemory],
        ) -> Result<(), ContractError> {
            self.calls.set(self.calls.get() + 1);
            Ok(())
        }
        fn max_buffer_bytes(&self) -> u64 {
            4000
        }
    }

    /// 宣言 1 件（slot 0・`F32`）で `dispatch_checked` を 1 回呼ぶ。
    fn call(queue: &dyn CommandQueue, shape: &[u64]) -> Result<(), ContractError> {
        let mut encoder = queue.create_encoder();
        let pipeline = PipelineHandle::__backend_new(1, 1);
        let buffer = BufferHandle::__backend_new(1, 1, 1, 16, BufferUsage::STORAGE);
        let bindings = [Binding::new(0, &buffer, 0)];
        let declared = [OperandSpec {
            slot: 0,
            dtype: DType::F32,
            shape,
            stride: &[1],
            alignment: 0,
        }];
        queue.dispatch_checked(
            &mut encoder,
            &pipeline,
            &bindings,
            &[],
            &declared,
            [1, 1, 1],
            [1, 1, 1],
            &[],
        )
    }

    #[test]
    fn counting_queue_counts_dispatch_ex_reached_through_the_default_body() {
        let fake = Fake {
            calls: Cell::new(0),
        };
        let counting = CountingQueue::new(&fake);
        // 拒まれる宣言は `dispatch_ex` に届かない。
        assert!(matches!(
            call(&counting, &[0]),
            Err(ContractError::InvalidArgument(_))
        ));
        assert_eq!((counting.calls(), fake.calls.get()), (0, 0));
        // 通る宣言は 1 回だけ届く。
        assert_eq!(call(&counting, &[4]), Ok(()));
        assert_eq!((counting.calls(), fake.calls.get()), (1, 1));

        let fake = Fake {
            calls: Cell::new(0),
        };
        let counting = CountingQueue::new(&fake);
        assert_eq!(call(&counting, &[4]), Ok(()));
        assert_eq!(call(&counting, &[4]), Ok(()));
        assert_eq!((counting.calls(), fake.calls.get()), (2, 2));
    }

    #[test]
    fn the_vulkan_backend_does_not_override_dispatch_checked() {
        let source = include_str!("backend_vulkan.rs");
        assert_eq!(
            source.matches("fn dispatch_checked").count(),
            0,
            "the Vulkan backend now overrides dispatch_checked; revisit the premise of this module (CountingQueue counts the dispatch_ex reached by the default body)"
        );
    }
}

/// device に触る部分と、それを使う ignore 属性付きの試験。
mod device {
    use std::sync::mpsc;
    use std::time::Duration;

    use fandhe_silicon_core::capability::BackendKind;
    use fandhe_silicon_core::device::{
        Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
    };
    use fandhe_silicon_core::execution::{DType, OperandSpec};
    use fandhe_silicon_core::memory::BufferUsage;

    use super::*;
    use crate::backend_vulkan::VulkanDeviceProvider;
    use fandhe_silicon_core::memory::BufferHandle;

    /// device の部分（device の作成から最後の解放まで）の上限。
    const LIMIT: Duration = Duration::from_secs(60);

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

    /// 失敗の値は出さず、固定の文言で panic する。
    fn open_device() -> Box<dyn Device> {
        match VulkanDeviceProvider::request(DeviceRequest {
            backend: BackendKind::Vulkan,
            profile: Profile::ComputeOnly,
            ownership: DeviceOwnership::ProductIndependent,
        }) {
            Ok(device) => device,
            Err(_) => panic!("the Vulkan device request failed"),
        }
    }

    /// 検査の拒否（先頭が `C` と数字の `InvalidArgument`）かどうか。
    fn is_check_rejection(result: &Result<(), ContractError>) -> bool {
        match result {
            Err(ContractError::InvalidArgument(message)) => {
                let mut chars = message.chars();
                chars.next() == Some('C') && chars.next().is_some_and(|c| c.is_ascii_digit())
            }
            _ => false,
        }
    }

    /// 検査を通る宣言が `dispatch_ex` へちょうど 1 回届き、検査の拒否にならない。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_valid_declaration_reaches_dispatch_ex_exactly_once() {
        within(|| {
            let device = open_device();
            let memory = device.memory();
            let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
            let buffer = memory
                .allocate(16, usage)
                .unwrap_or_else(|_| panic!("allocate failed"));
            let pipeline = PipelineHandle::__backend_new(1, 1);
            let declared = [OperandSpec {
                slot: 0,
                dtype: DType::F32,
                shape: &[4],
                stride: &[1],
                alignment: 4,
            }];
            let counting = CountingQueue::new(device.queue());
            let mut encoder = counting.create_encoder();
            {
                let bindings = [Binding::new(0, &buffer, 0)];
                let result = counting.dispatch_checked(
                    &mut encoder,
                    &pipeline,
                    &bindings,
                    &[],
                    &declared,
                    [1, 1, 1],
                    [1, 1, 1],
                    &[],
                );
                let calls = counting.calls();
                println!("dispatch-checked op=valid dispatch_ex_calls={calls}");
                assert_eq!(calls, 1);
                assert!(!is_check_rejection(&result));
            }
            drop(encoder);
            memory.free(buffer);
        });
    }

    /// 拒否される宣言が、包み越しでも包まない queue でも同じ `InvalidArgument` で返り、包みの数が 0 のままであることを照らす。
    fn assert_rejected(
        device: &dyn Device,
        counting: &CountingQueue<'_>,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        constants: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
        expected: &str,
    ) {
        let mut encoder = counting.create_encoder();
        let result = counting.dispatch_checked(
            &mut encoder,
            pipeline,
            bindings,
            constants,
            declared,
            [1, 1, 1],
            [16, 16, 1],
            &[],
        );
        assert_eq!(result, Err(ContractError::InvalidArgument(expected.into())));
        assert_eq!(counting.calls(), 0);
        let plain = device.queue();
        let mut plain_encoder = plain.create_encoder();
        let plain_result = plain.dispatch_checked(
            &mut plain_encoder,
            pipeline,
            bindings,
            constants,
            declared,
            [1, 1, 1],
            [16, 16, 1],
            &[],
        );
        assert_eq!(plain_result, result);
        drop(plain_encoder);
        drop(encoder);
    }

    /// 検査を通る宣言が包み越しに `dispatch_ex` へ 1 回届き、検査の拒否にならないことを照らす。
    fn pass_once(
        counting: &CountingQueue<'_>,
        pipeline: &PipelineHandle,
        bindings: &[Binding<'_>],
        constants: &[ConstantBinding<'_>],
        declared: &[OperandSpec<'_>],
    ) {
        let mut encoder = counting.create_encoder();
        let result = counting.dispatch_checked(
            &mut encoder,
            pipeline,
            bindings,
            constants,
            declared,
            [1, 1, 1],
            [16, 16, 1],
            &[],
        );
        assert_eq!(counting.calls(), 1);
        assert!(!is_check_rejection(&result));
        drop(encoder);
    }

    /// 16 バイトのバッファを slot 0 に束縛して `body` を呼び、最後にバッファを解放する。
    fn with_small_buffer(
        body: impl FnOnce(&dyn Device, &CountingQueue<'_>, &PipelineHandle, &[Binding<'_>]),
    ) {
        let device = open_device();
        let memory = device.memory();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffer = memory
            .allocate(16, usage)
            .unwrap_or_else(|_| panic!("allocate failed"));
        let pipeline = PipelineHandle::__backend_new(1, 1);
        let counting = CountingQueue::new(device.queue());
        {
            let bindings = [Binding::new(0, &buffer, 0)];
            body(&*device, &counting, &pipeline, &bindings);
        }
        memory.free(buffer);
    }

    /// 容量 16 バイトの束縛に 400 バイトの宣言を当てると C4 で拒まれる。
    // TASK-449・BIND-53
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_c4_rejects_a_binding_smaller_than_the_declared_bytes() {
        within(|| {
            with_small_buffer(|device, counting, pipeline, bindings| {
                let declared = [OperandSpec {
                    slot: 0,
                    dtype: DType::F32,
                    shape: &[100],
                    stride: &[1],
                    alignment: 4,
                }];
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    bindings,
                    &[],
                    &declared,
                    "C4: slot 0: required bytes (400) exceed remaining buffer capacity (16)",
                );
                println!("dispatch-checked op=operand code=C4 dispatch_ex_calls=0");
                let valid = [OperandSpec {
                    slot: 0,
                    dtype: DType::F32,
                    shape: &[4],
                    stride: &[1],
                    alignment: 4,
                }];
                pass_once(counting, pipeline, bindings, &[], &valid);
            });
        });
    }

    /// 必要バイト数が `max_buffer_bytes` を 1 バイト超える宣言は C8 で拒まれる。
    // TASK-449・BIND-53
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_c8_rejects_a_declaration_one_byte_over_max_buffer_bytes() {
        within(|| {
            with_small_buffer(|device, counting, pipeline, bindings| {
                let max = counting.max_buffer_bytes();
                assert_eq!(max, device.queue().max_buffer_bytes());
                let over = [max
                    .checked_add(1)
                    .expect("max_buffer_bytes + 1 fits in u64")];
                let declared = [OperandSpec {
                    slot: 0,
                    dtype: DType::Bool,
                    shape: &over,
                    stride: &[1],
                    alignment: 0,
                }];
                let expected = format!(
                    "C8: slot 0: required bytes ({}) exceed max_buffer_bytes ({max})",
                    over[0]
                );
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    bindings,
                    &[],
                    &declared,
                    &expected,
                );
                println!("dispatch-checked op=operand code=C8 dispatch_ex_calls=0");
                let valid = [OperandSpec {
                    slot: 0,
                    dtype: DType::F32,
                    shape: &[4],
                    stride: &[1],
                    alignment: 4,
                }];
                pass_once(counting, pipeline, bindings, &[], &valid);
            });
        });
    }

    /// 必要バイト数がちょうど `max_buffer_bytes` の宣言は C8 を通り、容量 16 バイトの束縛に対して C4 で拒まれる。
    // TASK-449・BIND-53
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_c8_accepts_a_declaration_of_exactly_max_buffer_bytes_and_c4_stops_it() {
        within(|| {
            with_small_buffer(|device, counting, pipeline, bindings| {
                let max = counting.max_buffer_bytes();
                let exact = [max];
                let declared = [OperandSpec {
                    slot: 0,
                    dtype: DType::Bool,
                    shape: &exact,
                    stride: &[1],
                    alignment: 0,
                }];
                let expected = format!(
                    "C4: slot 0: required bytes ({max}) exceed remaining buffer capacity (16)"
                );
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    bindings,
                    &[],
                    &declared,
                    &expected,
                );
                println!("dispatch-checked op=operand code=C4-at-max dispatch_ex_calls=0");
                let valid = [OperandSpec {
                    slot: 0,
                    dtype: DType::F32,
                    shape: &[4],
                    stride: &[1],
                    alignment: 4,
                }];
                pass_once(counting, pipeline, bindings, &[], &valid);
            });
        });
    }

    /// ネイティブ順のバイト列にした `u32` の並び。
    fn u32_bytes(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_ne_bytes()).collect()
    }

    /// GEMM の宣言。slot 0〜2 は `F32` の行列（stride `[2, 1]`・alignment 4）、slot 3 は `U32` の `[3]`。
    fn declared<'a>(
        a_shape: &'a [u64],
        b_shape: &'a [u64],
        c_shape: &'a [u64],
    ) -> [OperandSpec<'a>; 4] {
        let matrix = |slot, shape| OperandSpec {
            slot,
            dtype: DType::F32,
            shape,
            stride: &[2, 1],
            alignment: 4,
        };
        [
            matrix(0, a_shape),
            matrix(1, b_shape),
            matrix(2, c_shape),
            OperandSpec {
                slot: 3,
                dtype: DType::U32,
                shape: &[3],
                stride: &[1],
                alignment: 0,
            },
        ]
    }

    /// `h` の世代・device・大きさ・用途を継ぎ、識別子だけを表に無い値にしたハンドル。
    fn missing_handle(h: &BufferHandle) -> BufferHandle {
        BufferHandle::__backend_new(
            h.__backend_generation(),
            u64::MAX,
            h.__backend_device_id(),
            h.size(),
            h.usage(),
        )
    }

    /// 64 バイトのバッファを 3 つ確保して `body` を呼び、最後に解放する。
    fn with_gemm(
        body: impl FnOnce(&dyn Device, &CountingQueue<'_>, &PipelineHandle, &[BufferHandle; 3]),
    ) {
        let device = open_device();
        let memory = device.memory();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let alloc = || {
            memory
                .allocate(64, usage)
                .unwrap_or_else(|_| panic!("allocate failed"))
        };
        let buffers = [alloc(), alloc(), alloc()];
        let pipeline = PipelineHandle::__backend_new(1, 1);
        {
            let counting = CountingQueue::new(device.queue());
            body(&*device, &counting, &pipeline, &buffers);
        }
        for buffer in buffers {
            memory.free(buffer);
        }
    }

    /// 陽性対照: 同じ存在しないハンドルを slot 0 に束縛した M=1 の宣言は共通の層を通って `dispatch_ex` が 1 回呼ばれ、
    /// 検査の拒否にならない。
    fn reach_inner_once(
        counting: &CountingQueue<'_>,
        pipeline: &PipelineHandle,
        missing: &BufferHandle,
        buffers: &[BufferHandle; 3],
    ) {
        let bindings = [
            Binding::new(0, missing, 0),
            Binding::new(1, &buffers[1], 0),
            Binding::new(2, &buffers[2], 0),
        ];
        let dims = u32_bytes(&[1, 2, 2]);
        let constants = [ConstantBinding::new(3, &dims)];
        let decl = declared(&[1, 2], &[2, 2], &[1, 2]);
        pass_once(counting, pipeline, &bindings, &constants, &decl);
    }

    /// 存在しないハンドルを束縛した行数 0 の宣言は C8 で拒まれ、`dispatch_ex` が呼ばれない。
    // TASK-449・BIND-51
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_c8_rejects_a_zero_row_declaration_bound_to_a_missing_buffer_handle() {
        within(|| {
            with_gemm(|device, counting, pipeline, buffers| {
                let m = missing_handle(&buffers[0]);
                let bindings = [
                    Binding::new(0, &m, 0),
                    Binding::new(1, &buffers[1], 0),
                    Binding::new(2, &buffers[2], 0),
                ];
                let dims = u32_bytes(&[0, 2, 2]);
                let constants = [ConstantBinding::new(3, &dims)];
                let decl = declared(&[0, 2], &[2, 2], &[0, 2]);
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &bindings,
                    &constants,
                    &decl,
                    "C8: slot 0: shape contains a zero-length dimension",
                );
                println!("dispatch-checked op=gemm-m0 code=C8 dispatch_ex_calls=0");
                reach_inner_once(counting, pipeline, &m, buffers);
            });
        });
    }

    /// 存在しないハンドルを束縛した offset が alignment の倍数でない宣言は C5 で拒まれ、`dispatch_ex` が呼ばれない。
    // TASK-449・BIND-53
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_c5_rejects_a_misaligned_offset_bound_to_a_missing_buffer_handle() {
        within(|| {
            with_gemm(|device, counting, pipeline, buffers| {
                let m = missing_handle(&buffers[0]);
                let bindings = [
                    Binding::new(0, &m, 4),
                    Binding::new(1, &buffers[1], 0),
                    Binding::new(2, &buffers[2], 0),
                ];
                let dims = u32_bytes(&[1, 2, 2]);
                let constants = [ConstantBinding::new(3, &dims)];
                let mut decl = declared(&[1, 2], &[2, 2], &[1, 2]);
                decl[0].alignment = 16;
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &bindings,
                    &constants,
                    &decl,
                    "C5: slot 0: offset (4) is not a multiple of alignment (16)",
                );
                println!("dispatch-checked op=c5 code=C5 dispatch_ex_calls=0");
                reach_inner_once(counting, pipeline, &m, buffers);
            });
        });
    }

    /// 存在しないハンドルを束縛しても、定数の長さが宣言と違えば C6 で拒まれ、`dispatch_ex` が呼ばれない。
    // TASK-449・BIND-53
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_c6_rejects_a_constant_length_mismatch_with_a_missing_buffer_handle() {
        within(|| {
            with_gemm(|device, counting, pipeline, buffers| {
                let m = missing_handle(&buffers[0]);
                let bindings = [
                    Binding::new(0, &m, 0),
                    Binding::new(1, &buffers[1], 0),
                    Binding::new(2, &buffers[2], 0),
                ];
                let decl = declared(&[1, 2], &[2, 2], &[1, 2]);
                let short = u32_bytes(&[1, 2]);
                let long = u32_bytes(&[1, 2, 2, 2]);
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &bindings,
                    &[ConstantBinding::new(3, &short)],
                    &decl,
                    "C6: slot 3: constant byte length (8) differs from expected bytes (12)",
                );
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &bindings,
                    &[ConstantBinding::new(3, &long)],
                    &decl,
                    "C6: slot 3: constant byte length (16) differs from expected bytes (12)",
                );
                println!("dispatch-checked op=c6 code=C6 dispatch_ex_calls=0");
                reach_inner_once(counting, pipeline, &m, buffers);
            });
        });
    }

    /// 存在しないハンドルを束縛しても、宣言に無い slot や重ねての受け渡しは C7 で拒まれ、`dispatch_ex` が呼ばれない。
    // TASK-449・BIND-53
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_c7_rejects_undeclared_and_repeated_slots_with_a_missing_buffer_handle() {
        within(|| {
            with_gemm(|device, counting, pipeline, buffers| {
                let m = missing_handle(&buffers[0]);
                let decl = declared(&[1, 2], &[2, 2], &[1, 2]);
                let dims = u32_bytes(&[1, 2, 2]);
                let base = [
                    Binding::new(0, &m, 0),
                    Binding::new(1, &buffers[1], 0),
                    Binding::new(2, &buffers[2], 0),
                ];
                fn with_extra<'a>(base: &[Binding<'a>], extra: Binding<'a>) -> Vec<Binding<'a>> {
                    let mut v = base.to_vec();
                    v.push(extra);
                    v
                }
                let one = [ConstantBinding::new(3, &dims)];
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &with_extra(&base, Binding::new(5, &m, 0)),
                    &one,
                    &decl,
                    "C7: slot 5: binding slot is not declared",
                );
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &with_extra(&base, Binding::new(0, &m, 0)),
                    &one,
                    &decl,
                    "C7: slot 0: binding slot is passed more than once",
                );
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &base,
                    &[
                        ConstantBinding::new(3, &dims),
                        ConstantBinding::new(6, &dims),
                    ],
                    &decl,
                    "C7: slot 6: constant slot is not declared",
                );
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &base,
                    &[
                        ConstantBinding::new(3, &dims),
                        ConstantBinding::new(3, &dims),
                    ],
                    &decl,
                    "C7: slot 3: constant slot is passed more than once",
                );
                println!("dispatch-checked op=c7 code=C7 dispatch_ex_calls=0");
                reach_inner_once(counting, pipeline, &m, buffers);
            });
        });
    }

    /// 存在しないハンドルを束縛しても、必要バイト数が `u64` であふれる宣言は C8 で拒まれ、`dispatch_ex` が呼ばれない。
    // TASK-449・BIND-53
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn operand_c8_rejects_an_overflowing_size_bound_to_a_missing_buffer_handle() {
        within(|| {
            with_gemm(|device, counting, pipeline, buffers| {
                let m = missing_handle(&buffers[0]);
                let bindings = [
                    Binding::new(0, &m, 0),
                    Binding::new(1, &buffers[1], 0),
                    Binding::new(2, &buffers[2], 0),
                ];
                let dims = u32_bytes(&[1, 2, 2]);
                let constants = [ConstantBinding::new(3, &dims)];
                let decl = declared(&[u64::MAX, 2], &[2, 2], &[1, 2]);
                assert_rejected(
                    device,
                    counting,
                    pipeline,
                    &bindings,
                    &constants,
                    &decl,
                    "C8: slot 0: required byte size overflows u64",
                );
                println!("dispatch-checked op=c8-overflow code=C8 dispatch_ex_calls=0");
                reach_inner_once(counting, pipeline, &m, buffers);
            });
        });
    }
}
