//! feature `test-support` の裏の試験用の device の queue で、`CommandQueue::dispatch_checked` の
//! 既定の本体を外の crate から公開のパスだけで呼ぶ統合テスト（TASK-569 のポインタ）。
//!
//! queue の上限が device の `limits()` と一致すること、確保したハンドルの大きさを超える束縛が
//! 先頭 `C4:` で、上限を 1 バイト超える宣言が先頭 `C8:` で拒否されること、通った入力では
//! `dispatch_ex` の結果がそのまま返ることを固定する。機材には触れない。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::capability_table::UNLISTED_FEATURE_QUERY;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, CommandQueue, ComputePipelineOptions, DType, DispatchOptions,
    OperandSpec, PipelineHandle, PipelineInput,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::stub_device::StubDeviceProvider;
use fandhe_silicon_core::thread_dispatch_key::THREAD_DISPATCH_KEYS;

const BACKENDS: [BackendKind; 3] = [BackendKind::Metal, BackendKind::Vulkan, BackendKind::Cuda];

/// 指定の `BackendKind` の試験用の device を作る。
fn device_for(backend: BackendKind) -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    })
    .expect("device")
}

/// 1 次元の宣言（stride 1・alignment 0）。
fn spec<'a>(slot: u32, dtype: DType, shape: &'a [u64]) -> OperandSpec<'a> {
    OperandSpec {
        slot,
        dtype,
        shape,
        stride: &[1],
        alignment: 0,
    }
}

/// 定数・共有メモリなしで `dispatch_checked` を呼ぶ。
fn run(
    q: &dyn CommandQueue,
    bindings: &[Binding<'_>],
    declared: &[OperandSpec<'_>],
) -> Result<(), ContractError> {
    let mut encoder = q.create_encoder();
    let pipeline = PipelineHandle::__backend_new(1, 1);
    q.dispatch_checked(
        &mut encoder,
        &pipeline,
        bindings,
        &[],
        declared,
        [1, 1, 1],
        [1, 1, 1],
        &[],
    )
}

/// 結果が `InvalidArgument` で、文言が `prefix` で始まることを確かめる。
fn assert_invalid_prefix(result: Result<(), ContractError>, prefix: &str) {
    assert!(
        matches!(&result, Err(ContractError::InvalidArgument(m)) if m.starts_with(prefix)),
        "expected InvalidArgument starting with {prefix:?}, got {result:?}"
    );
}

/// queue の上限は device の `limits()` と一致する（BIND-53）。
#[test]
fn stub_queue_max_buffer_bytes_matches_device_limits() {
    for backend in BACKENDS {
        let d = device_for(backend);
        assert_eq!(
            d.queue().max_buffer_bytes(),
            d.limits().max_buffer_bytes,
            "{backend:?}"
        );
    }
}

/// 確保した大きさを超える束縛は `C4:` で拒否される（BIND-53）。
#[test]
fn stub_queue_rejects_binding_larger_than_allocated_size_with_c4() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let buf = d
            .memory()
            .allocate(16, BufferUsage::STORAGE)
            .expect("allocate");
        {
            let bindings = [Binding::new(0, &buf, 0)];
            let declared = [spec(0, DType::F32, &[100])];
            assert_invalid_prefix(run(d.queue(), &bindings, &declared), "C4:");
        }
        d.memory().free(buf);
    }
}

/// 上限を 1 バイト超える宣言は `C8:` で拒否され、上限ちょうどは検査を通る（BIND-53）。
#[test]
fn stub_queue_rejects_one_byte_over_limit_with_c8() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let limit = d.limits().max_buffer_bytes;
        let over = limit.checked_add(1).expect("limit + 1");

        let over_shape = [over];
        let declared = [spec(0, DType::Bool, &over_shape)];
        assert_invalid_prefix(run(d.queue(), &[], &declared), "C8:");

        let exact_shape = [limit];
        let exact = [spec(0, DType::Bool, &exact_shape)];
        assert_eq!(
            run(d.queue(), &[], &exact),
            Err(ContractError::Unsupported {
                op: "dispatch_ex",
                backend
            })
        );
    }
}

/// 通った入力では `dispatch_ex` の結果がそのまま返る（BIND-53）。
#[test]
fn stub_queue_passes_through_dispatch_ex_result() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let q = d.queue();
        let buf = d
            .memory()
            .allocate(16, BufferUsage::STORAGE)
            .expect("allocate");
        {
            let bindings = [Binding::new(0, &buf, 0)];
            let declared = [spec(0, DType::F32, &[4])];
            let checked = run(q, &bindings, &declared);

            let mut encoder = q.create_encoder();
            let pipeline = PipelineHandle::__backend_new(1, 1);
            let direct = q.dispatch_ex(
                &mut encoder,
                &pipeline,
                &bindings,
                &[],
                [1, 1, 1],
                [1, 1, 1],
                &[],
            );
            assert_eq!(checked, direct);
        }
        d.memory().free(buf);
    }
}

/// C4 の容量はハンドルの大きさで決まる（BIND-53）。
#[test]
fn stub_queue_c4_uses_handle_size() {
    let d = device_for(BackendKind::Vulkan);
    let buf = BufferHandle::__backend_new(0, 1, 1, 4, BufferUsage::STORAGE);
    let bindings = [Binding::new(0, &buf, 0)];
    let declared = [spec(0, DType::F32, &[4])];
    assert_invalid_prefix(run(d.queue(), &bindings, &declared), "C4:");
}

/// 総スレッド数の dispatch は既定の本体の返し、最大のスレッド数の問合せは device の背後実装を載せた返し（TASK-2040）。
#[test]
fn compute_threads_operations_are_refused() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let pipeline = PipelineHandle::__backend_new(1, 1);
        let q = d.queue();
        assert_eq!(
            q.dispatch_threads_ex(
                &mut q.create_encoder(),
                &pipeline,
                &[],
                &[],
                [7, 1, 1],
                [4, 1, 1],
                &[],
            ),
            Err(ContractError::UnsupportedExtensionDefault {
                op: "dispatch_threads_ex"
            })
        );
        assert_eq!(
            d.compute()
                .expect("compute")
                .pipeline_max_threads(&pipeline),
            Err(ContractError::Unsupported {
                op: "pipeline_max_threads",
                backend,
            })
        );
        for &key in THREAD_DISPATCH_KEYS {
            assert_eq!(d.query_ex(key), UNLISTED_FEATURE_QUERY, "{key:?}");
        }
    }
}

/// 検証の指定を受ける 2 つの作成は、`Default` だけが通る。
#[cfg(feature = "shader-validation")]
#[test]
fn shader_validation_is_refused_only_when_enabled() {
    use fandhe_silicon_core::execution::PipelineShaderValidation::{Default, Enabled};

    for backend in BACKENDS {
        let d = device_for(backend);
        let compute = d.compute().expect("compute");
        let input = || PipelineInput::Msl {
            source: "",
            entry_point: "main",
        };
        let layout = BindingLayout::new(vec![]);
        assert!(
            compute
                .create_pipeline_with_validation(input(), &layout, Default)
                .is_ok()
        );
        assert!(
            compute
                .create_pipeline_checked_with_validation(input(), &layout, &[], Default)
                .is_ok()
        );
        assert_refused(
            "create_pipeline_with_validation",
            compute
                .create_pipeline_with_validation(input(), &layout, Enabled)
                .map(drop),
        );
        assert_refused(
            "create_pipeline_checked_with_validation",
            compute
                .create_pipeline_checked_with_validation(input(), &layout, &[], Enabled)
                .map(drop),
        );
    }
}

/// 差し替えの 2 つの操作は、試験用の device では既定の本体の返しで、数は数えない（TASK-1771）。
#[cfg(feature = "hot-reload")]
#[test]
fn pipeline_replacements_are_refused() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let compute = d.compute().expect("compute");
        let input = || PipelineInput::Msl {
            source: "",
            entry_point: "main",
        };
        let mut pipeline = compute
            .create_pipeline(input(), &BindingLayout::new(vec![]))
            .expect("pipeline");
        let id = pipeline.__backend_id();
        assert_refused(
            "replace_pipeline",
            compute.replace_pipeline(&mut pipeline, input()),
        );
        assert_refused(
            "replace_pipeline_checked",
            compute.replace_pipeline_checked(&mut pipeline, input(), &[]),
        );
        assert_eq!(compute.pending_pipeline_release_count(), None);
        assert_eq!(pipeline.__backend_id(), id);
    }
}

/// 指定を受ける 5 つの操作は、試験用の device でも既定の本体の返し（TASK-2040）。
#[test]
fn operations_with_options_are_refused() {
    for backend in BACKENDS {
        let d = device_for(backend);
        let compute = d.compute().expect("compute");
        let input = || PipelineInput::Msl {
            source: "",
            entry_point: "main",
        };
        let layout = BindingLayout::new(vec![0]);
        for options in [true, false].map(ComputePipelineOptions::new) {
            assert_refused(
                "create_pipeline_with_options",
                compute
                    .create_pipeline_with_options(input(), &layout, &options)
                    .map(drop),
            );
            assert_refused(
                "create_pipeline_checked_with_options",
                compute
                    .create_pipeline_checked_with_options(input(), &layout, &[], &options)
                    .map(drop),
            );
        }
        let q = d.queue();
        let pipeline = PipelineHandle::__backend_new(1, 1);
        let checked = q.check_bindings(&pipeline, &[], &[], &[]).expect("checked");
        let (encoder, options) = (&mut q.create_encoder(), DispatchOptions::new());
        let one = [1, 1, 1];
        assert_refused(
            "dispatch_with_options",
            q.dispatch_with_options(encoder, &pipeline, &[], &[], one, one, &[], &options),
        );
        assert_refused(
            "dispatch_checked_with_options",
            q.dispatch_checked_with_options(
                encoder,
                &pipeline,
                &[],
                &[],
                &[],
                one,
                one,
                &[],
                &options,
            ),
        );
        assert_refused(
            "dispatch_prechecked_with_options",
            q.dispatch_prechecked_with_options(encoder, &checked, one, one, &[], &options),
        );
    }
}

#[track_caller]
fn assert_refused(op: &'static str, result: Result<(), ContractError>) {
    assert_eq!(
        result,
        Err(ContractError::UnsupportedExtensionDefault { op })
    );
}
