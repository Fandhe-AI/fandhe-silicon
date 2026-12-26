//! Vulkan の背後実装の上で、`dispatch_checked`・`check_bindings`・`dispatch_prechecked` の既定の本体を通る `dispatch_ex` の呼び出しを数える包みと、その試験（TASK-449 のポインタ）。
//!
//! 契約の crate の単体試験のビルドの中にだけ置く。device の部分は `device` module にあり、ignore 属性付き。
//! エラーは固定の英語の文言で、値を含めない。

use std::cell::Cell;

use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError, RetryPolicy};
use fandhe_silicon_core::execution::{
    Binding, CommandEncoder, CommandQueue, ConstantBinding, DType, GpuTiming,
    ImportedSemaphoreHandle, OperandSpec, PipelineHandle, SubmitToken, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::BufferHandle;

/// 内側の `CommandQueue` へ渡しつつ、`dispatch_ex` の呼び出しを数える包み。
///
/// `dispatch_checked`・`check_bindings`・`dispatch_prechecked` は上書きしない。既定の本体は自分の `dispatch_ex` を呼ぶので、
/// 数は、検査を通った `dispatch_checked` と、`dispatch_prechecked` の呼び出しの数になる。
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

    fn submit_with_residency_sets(
        &self,
        commands: Vec<CommandEncoder>,
        after: &[SubmitToken],
        wait: &[ImportedSemaphoreHandle],
        residency_sets: &[&fandhe_silicon_core::memory::ResidencySetHandle],
    ) -> Result<SubmitToken, ContractError> {
        self.inner
            .submit_with_residency_sets(commands, after, wait, residency_sets)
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

/// 16 バイトの `real` と存在しない `missing` を順に束縛し、違反の宣言を `check_bindings` と `dispatch_checked` の両方へ渡す。
///
/// 包み越しでも包まない queue でも、2 つの口が同じ全文の `InvalidArgument` を返し、`dispatch_ex` の数が増えないことを照らす。
fn assert_same_rejections(
    counting: &CountingQueue<'_>,
    pipeline: &PipelineHandle,
    real: &BufferHandle,
    missing: &BufferHandle,
) {
    let max = counting.max_buffer_bytes();
    let over = max
        .checked_add(1)
        .expect("max_buffer_bytes + 1 fits in u64");
    let (over_shape, max_shape) = ([over], [max]);
    let (whole, short) = ([0_u8; 8], [0_u8; 4]);
    let spec = |dtype, shape, alignment| OperandSpec {
        slot: 0,
        dtype,
        shape,
        stride: &[1],
        alignment,
    };
    // 束縛のハンドル・offset・slot 0 の宣言・定数の slot と中身・戻りの全文。
    let cases: [(_, _, _, _, &[u8], String); 9] = [
        (
            real,
            0,
            spec(DType::F32, &[100], 4),
            1,
            &whole,
            "C4: slot 0: required bytes (400) exceed remaining buffer capacity (16)".into(),
        ),
        (
            real,
            8,
            spec(DType::F32, &[4], 4),
            1,
            &whole,
            "C4: slot 0: required bytes (16) exceed remaining buffer capacity (8)".into(),
        ),
        (
            real,
            0,
            spec(DType::Bool, &max_shape, 0),
            1,
            &whole,
            format!("C4: slot 0: required bytes ({max}) exceed remaining buffer capacity (16)"),
        ),
        (
            real,
            0,
            spec(DType::Bool, &over_shape, 0),
            1,
            &whole,
            format!("C8: slot 0: required bytes ({over}) exceed max_buffer_bytes ({max})"),
        ),
        (
            missing,
            0,
            spec(DType::F32, &[0], 4),
            1,
            &whole,
            "C8: slot 0: shape contains a zero-length dimension".into(),
        ),
        (
            missing,
            0,
            spec(DType::F32, &[u64::MAX], 4),
            1,
            &whole,
            "C8: slot 0: required byte size overflows u64".into(),
        ),
        (
            missing,
            4,
            spec(DType::F32, &[1], 16),
            1,
            &whole,
            "C5: slot 0: offset (4) is not a multiple of alignment (16)".into(),
        ),
        (
            missing,
            0,
            spec(DType::F32, &[4], 4),
            1,
            &short,
            "C6: slot 1: constant byte length (4) differs from expected bytes (8)".into(),
        ),
        (
            missing,
            0,
            spec(DType::F32, &[4], 4),
            5,
            &whole,
            "C7: slot 5: constant slot is not declared".into(),
        ),
    ];
    for (buffer, offset, operand, slot, bytes, expected) in cases {
        let bindings = [Binding::new(0, buffer, offset)];
        let constants = [ConstantBinding::new(slot, bytes)];
        let declared = [operand, CONSTANT_SPEC];
        let expected = ContractError::InvalidArgument(expected);
        for queue in [counting as &dyn CommandQueue, counting.inner] {
            let checked = queue.check_bindings(pipeline, &bindings, &constants, &declared);
            assert_eq!(checked.err().as_ref(), Some(&expected));
            let mut encoder = queue.create_encoder();
            let dispatched = queue.dispatch_checked(
                &mut encoder,
                pipeline,
                &bindings,
                &constants,
                &declared,
                [1, 1, 1],
                [1, 1, 1],
                &[],
            );
            assert_eq!(dispatched, Err(expected.clone()));
        }
        assert_eq!(counting.calls(), 0);
    }
}

/// slot 1 に渡す 8 バイトの定数の宣言。
const CONSTANT_SPEC: OperandSpec<'static> = OperandSpec {
    slot: 1,
    dtype: DType::U32,
    shape: &[2],
    stride: &[1],
    alignment: 0,
};

/// `sizes` バイトの 2 つのバッファを、後ろの slot を先に束縛して `check_bindings` に渡し、組が持つ値を照らす。
///
/// 容量は束縛の並びの順にバッファの大きさ、上限は queue の `max_buffer_bytes`、device の識別子はパイプラインのもの。
/// `dispatch_ex` は呼ばれない。
fn assert_checked_values(
    counting: &CountingQueue<'_>,
    pipeline: &PipelineHandle,
    buffers: [&BufferHandle; 2],
    sizes: [u64; 2],
) {
    let bindings = [
        Binding::new(2, buffers[1], 0),
        Binding::new(0, buffers[0], 8),
    ];
    let bytes = [0_u8; 8];
    let constants = [ConstantBinding::new(1, &bytes)];
    let operand = |slot| OperandSpec {
        slot,
        dtype: DType::F32,
        shape: &[2],
        stride: &[1],
        alignment: 4,
    };
    let declared = [operand(0), CONSTANT_SPEC, operand(2)];
    for queue in [counting as &dyn CommandQueue, counting.inner] {
        let checked = queue
            .check_bindings(pipeline, &bindings, &constants, &declared)
            .unwrap_or_else(|_| panic!("check_bindings failed"));
        assert_eq!(checked.__backend_capacity(0), Some(sizes[1]));
        assert_eq!(checked.__backend_capacity(1), Some(sizes[0]));
        assert_eq!(checked.__backend_capacity(2), None);
        assert_eq!(
            checked.__backend_max_buffer_bytes(),
            queue.max_buffer_bytes()
        );
        assert_eq!(
            checked.__backend_device_id(),
            pipeline.__backend_device_id()
        );
    }
    assert_eq!(counting.calls(), 0);
}

#[cfg(test)]
mod pure_tests {
    use fandhe_silicon_core::memory::BufferUsage;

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

        fn submit_with_residency_sets(
            &self,
            commands: Vec<CommandEncoder>,
            after: &[SubmitToken],
            wait: &[ImportedSemaphoreHandle],
            residency_sets: &[&fandhe_silicon_core::memory::ResidencySetHandle],
        ) -> Result<SubmitToken, ContractError> {
            if residency_sets.is_empty() {
                return self.submit_many(commands, after, wait);
            }
            Err(ContractError::Unsupported {
                op: "submit_with_residency_sets",
                backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
            })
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

    #[test]
    fn counting_queue_counts_dispatch_ex_reached_through_a_checked_set() {
        let fake = Fake {
            calls: Cell::new(0),
        };
        let counting = CountingQueue::new(&fake);
        let pipeline = PipelineHandle::__backend_new(1, 7);
        let buffer = |id, size| BufferHandle::__backend_new(1, id, 7, size, BufferUsage::STORAGE);
        let (small, large, missing) = (buffer(1, 16), buffer(2, 64), buffer(u64::MAX, 64));
        assert_checked_values(&counting, &pipeline, [&small, &large], [16, 64]);
        assert_same_rejections(&counting, &pipeline, &small, &missing);
        assert_eq!(fake.calls.get(), 0);

        let bindings = [Binding::new(0, &small, 0)];
        let bytes = [0_u8; 8];
        let constants = [ConstantBinding::new(1, &bytes)];
        let declared = [
            OperandSpec {
                slot: 0,
                dtype: DType::F32,
                shape: &[4],
                stride: &[1],
                alignment: 4,
            },
            CONSTANT_SPEC,
        ];
        let checked = counting
            .check_bindings(&pipeline, &bindings, &constants, &declared)
            .expect("check_bindings");
        let mut encoder = counting.create_encoder();
        for calls in 1..=3 {
            assert_eq!(
                counting.dispatch_prechecked(&mut encoder, &checked, [1, 1, 1], [1, 1, 1], &[]),
                Ok(())
            );
            assert_eq!((counting.calls(), fake.calls.get()), (calls, calls));
        }
    }

    #[test]
    fn the_vulkan_backend_does_not_override_the_checked_set_operations() {
        let source = include_str!("backend_vulkan.rs");
        for name in ["fn check_bindings", "fn dispatch_prechecked"] {
            assert_eq!(
                source.matches(name).count(),
                0,
                "the Vulkan backend now overrides {name}; revisit the premise of this module (CountingQueue counts the dispatch_ex reached by the default body)"
            );
        }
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
    use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
    use fandhe_silicon_core::memory::BufferUsage;

    use super::*;
    use crate::backend_vulkan::VulkanDeviceProvider;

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

    /// 何もしない compute の入口 `k`（`LocalSize` は `[1, 1, 1]`）だけを持つ SPIR-V の語の列。バッファも定数も読み書きしない。
    const EMPTY_KERNEL: [u32; 34] = [
        0x0723_0203, // magic
        0x0001_0000, // version 1.0
        0,           // generator
        5,           // id bound
        0,           // schema
        0x0002_0011, // OpCapability
        1,           // Shader
        0x0003_000E, // OpMemoryModel
        0,           // Logical
        1,           // GLSL450
        0x0004_000F, // OpEntryPoint
        5,           // GLCompute
        3,           // %3
        0x0000_006B, // "k"
        0x0006_0010, // OpExecutionMode
        3,           // %3
        17,          // LocalSize
        1,
        1,
        1,
        0x0002_0013, // OpTypeVoid
        1,           // %1
        0x0003_0021, // OpTypeFunction
        2,           // %2
        1,           // returns %1
        0x0005_0036, // OpFunction
        1,           // result type %1
        3,           // result %3
        0,           // control none
        2,           // function type %2
        0x0002_00F8, // OpLabel
        4,           // %4
        0x0001_00FD, // OpReturn
        0x0001_0038, // OpFunctionEnd
    ];

    /// 失敗の値は出さず、固定の文言で panic する。
    fn ok<T>(step: &str, r: Result<T, ContractError>) -> T {
        r.unwrap_or_else(|_| panic!("{step} failed"))
    }

    /// slot 0〜2 を持つ何もしないパイプラインと、16・64 バイトのバッファを用意して `body` を呼び、最後にバッファを解放する。
    fn with_empty_kernel(body: impl FnOnce(&dyn Device, &PipelineHandle, &[BufferHandle; 2])) {
        let device = open_device();
        let compute = device.compute().expect("compute");
        let pipeline = ok(
            "create_pipeline",
            compute.create_pipeline(
                PipelineInput::SpirV {
                    words: &EMPTY_KERNEL,
                    entry_point: "k",
                },
                &BindingLayout::new(vec![0, 1, 2]),
            ),
        );
        let memory = device.memory();
        let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
        let buffers = [
            ok("allocate", memory.allocate(16, usage)),
            ok("allocate", memory.allocate(64, usage)),
        ];
        body(&*device, &pipeline, &buffers);
        for buffer in buffers {
            memory.free(buffer);
        }
    }

    /// `check_bindings` が返す組は、`allocate` した大きさ・device の上限・device の識別子を持つ。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn prechecked_set_keeps_the_allocated_sizes_and_the_device_limit() {
        within(|| {
            with_empty_kernel(|device, pipeline, buffers| {
                let counting = CountingQueue::new(device.queue());
                assert_eq!(
                    pipeline.__backend_device_id(),
                    buffers[0].__backend_device_id()
                );
                assert_checked_values(&counting, pipeline, [&buffers[0], &buffers[1]], [16, 64]);
            });
        });
    }

    /// 違反の宣言は、`check_bindings` と `dispatch_checked` が同じ全文の `InvalidArgument` で拒む。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn prechecked_rejections_equal_dispatch_checked_without_calling_dispatch_ex() {
        within(|| {
            with_empty_kernel(|device, pipeline, buffers| {
                let counting = CountingQueue::new(device.queue());
                let missing = missing_handle(&buffers[1]);
                assert_same_rejections(&counting, pipeline, &buffers[0], &missing);
                println!("dispatch-checked op=checked-set code=all dispatch_ex_calls=0");
            });
        });
    }

    /// 1 回照らした組を 2 回記録し、`dispatch_ex` が 1 回ずつ呼ばれて完了する。`dispatch_ex` の拒否は値のまま返る。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn prechecked_set_records_twice_and_completes() {
        within(|| {
            with_empty_kernel(|device, pipeline, buffers| {
                let counting = CountingQueue::new(device.queue());
                let bindings = [
                    Binding::new(0, &buffers[0], 0),
                    Binding::new(2, &buffers[1], 0),
                ];
                let bytes = [0_u8; 8];
                let constants = [ConstantBinding::new(1, &bytes)];
                let operand = |slot| OperandSpec {
                    slot,
                    dtype: DType::F32,
                    shape: &[1],
                    stride: &[1],
                    alignment: 4,
                };
                let declared = [operand(0), CONSTANT_SPEC, operand(2)];
                let checked = ok(
                    "check_bindings",
                    counting.check_bindings(pipeline, &bindings, &constants, &declared),
                );
                let mut encoder = counting.create_encoder();
                for calls in 1..=2 {
                    ok(
                        "dispatch_prechecked",
                        counting.dispatch_prechecked(
                            &mut encoder,
                            &checked,
                            [1, 1, 1],
                            [1, 1, 1],
                            &[],
                        ),
                    );
                    assert_eq!(counting.calls(), calls);
                }
                let refused =
                    counting.dispatch_prechecked(&mut encoder, &checked, [0, 1, 1], [1, 1, 1], &[]);
                assert_eq!(
                    refused,
                    Err(ContractError::InvalidArgument(
                        "dispatch_dims contains zero".into()
                    ))
                );
                assert_eq!(counting.calls(), 3);
                let token = ok("submit", counting.submit(encoder, &[]));
                ok(
                    "wait_blocking",
                    counting.wait_blocking(token, Some(Duration::from_secs(10))),
                );
            });
        });
    }

    /// 確保と違う大きさのハンドルの組は、使うときに拒まれる。同じ記録先には、正しい組を続けて記録できる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn prechecked_use_rejects_a_handle_size_that_differs_from_the_allocation() {
        within(|| {
            with_empty_kernel(|device, pipeline, buffers| {
                let counting = CountingQueue::new(device.queue());
                let bindings = [
                    Binding::new(0, &buffers[0], 0),
                    Binding::new(2, &buffers[1], 0),
                ];
                let bytes = [0_u8; 8];
                let constants = [ConstantBinding::new(1, &bytes)];
                let operand = |slot| OperandSpec {
                    slot,
                    dtype: DType::F32,
                    shape: &[1],
                    stride: &[1],
                    alignment: 4,
                };
                let declared = [operand(0), CONSTANT_SPEC, operand(2)];
                let mut encoder = counting.create_encoder();
                for (index, size) in [8, 64, u64::MAX].into_iter().enumerate() {
                    let resized = BufferHandle::__backend_new(
                        buffers[0].__backend_generation(),
                        buffers[0].__backend_id(),
                        buffers[0].__backend_device_id(),
                        size,
                        buffers[0].usage(),
                    );
                    let mut bindings = bindings;
                    bindings[0] = Binding::new(0, &resized, 0);
                    let checked = ok(
                        "check_bindings",
                        counting.check_bindings(pipeline, &bindings, &constants, &declared),
                    );
                    assert_eq!(checked.__backend_capacity(0), Some(size));
                    let used = counting.dispatch_prechecked(
                        &mut encoder,
                        &checked,
                        [1, 1, 1],
                        [1, 1, 1],
                        &[],
                    );
                    assert_eq!(
                        used,
                        Err(ContractError::InvalidArgument(
                            "buffer handle size does not match the buffer length".into()
                        ))
                    );
                    assert_eq!(counting.calls(), index + 1);
                }
                let checked = ok(
                    "check_bindings",
                    counting.check_bindings(pipeline, &bindings, &constants, &declared),
                );
                ok(
                    "dispatch_prechecked",
                    counting.dispatch_prechecked(&mut encoder, &checked, [1, 1, 1], [1, 1, 1], &[]),
                );
                let token = ok("submit", counting.submit(encoder, &[]));
                ok(
                    "wait_blocking",
                    counting.wait_blocking(token, Some(Duration::from_secs(10))),
                );
            });
        });
    }

    /// 別の device のパイプラインかバッファを持つ組は、使うときに `DeviceMismatch` で拒まれる。
    #[test]
    #[ignore = "requires a Vulkan device"]
    fn prechecked_use_rejects_a_pipeline_and_a_buffer_of_another_device() {
        within(|| {
            with_empty_kernel(|device, pipeline, buffers| {
                with_empty_kernel(|_, other_pipeline, other_buffers| {
                    let counting = CountingQueue::new(device.queue());
                    let bindings = [
                        Binding::new(0, &buffers[0], 0),
                        Binding::new(2, &buffers[1], 0),
                    ];
                    let bytes = [0_u8; 8];
                    let constants = [ConstantBinding::new(1, &bytes)];
                    let operand = |slot| OperandSpec {
                        slot,
                        dtype: DType::F32,
                        shape: &[1],
                        stride: &[1],
                        alignment: 4,
                    };
                    let declared = [operand(0), CONSTANT_SPEC, operand(2)];
                    let mut encoder = counting.create_encoder();
                    let mut mixed = bindings;
                    mixed[0] = Binding::new(0, &other_buffers[0], 0);
                    for (pipeline, bindings) in [(other_pipeline, &bindings), (pipeline, &mixed)] {
                        let checked = ok(
                            "check_bindings",
                            counting.check_bindings(pipeline, bindings, &constants, &declared),
                        );
                        assert_eq!(
                            counting.dispatch_prechecked(
                                &mut encoder,
                                &checked,
                                [1, 1, 1],
                                [1, 1, 1],
                                &[],
                            ),
                            Err(ContractError::DeviceMismatch)
                        );
                    }
                    assert_eq!(counting.calls(), 2);
                });
            });
        });
    }
}
