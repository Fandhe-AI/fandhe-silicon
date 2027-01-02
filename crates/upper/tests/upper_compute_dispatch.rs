//! 上の層のパイプライン・束縛の組・パスの 3 つの段と dispatch を、呼び出しを記録する試験用の device の上で確かめる統合テスト（TASK-2386）。
//!
//! 公開のパスだけを使う。プロセスの環境は読まず、設定は `RunSetting::from_lookup` へ渡す。未設定の段で dispatch を呼べないことは `src/pass.rs` の doctest が確かめる。

mod common;

use std::cell::{Cell, RefCell};
use std::ffi::OsString;

use common::{Call, Overrides, Recorder, dispatch_args};
use fandhe_silicon_core::device::Device;
use fandhe_silicon_core::dispatch_inputs::{DISPATCH_INPUTS, ExpectedCheck};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    Binding, BindingLayout, ComputeOps, ConstantBinding, DType, OperandSpec, PipelineHandle,
    PipelineInput, ThreadgroupMemory,
};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::test_frame::{
    COMBINATION_ENV, Declaration, Label, MachineCombination, NotRunReason, RunResult, RunSetting,
    Subject, Verdict, judge,
};
use fandhe_silicon_upper::{
    BindGroup, BindGroupConst, BindGroupEntry, Buffer, ComputePipeline, UpperDevice,
};

const DECLARED: [OperandSpec<'static>; 1] = [OperandSpec {
    slot: 0,
    dtype: DType::F32,
    shape: &[4],
    stride: &[1],
    alignment: 4,
}];

fn msl() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "source",
        entry_point: "main",
    }
}

/// 受けた引数を記録し、通し番号の印か、入れてある `Err` を返す `ComputeOps`。
#[derive(Default)]
struct Compute {
    seen: RefCell<Vec<String>>,
    error: RefCell<Option<ContractError>>,
    unchecked: Cell<u32>,
}

impl ComputeOps for Compute {
    fn compute_extension_values(
        &self,
    ) -> fandhe_silicon_core::compute_extension::ComputeExtensionValues {
        fandhe_silicon_core::compute_extension::ComputeExtensionValues::new()
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &fandhe_silicon_core::execution::PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[fandhe_silicon_core::execution::ThreadgroupMemory],
    ) -> Result<
        fandhe_silicon_core::compute_extension::PipelineExtensionValues,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "compute_pipeline_extension_values",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn pipeline_binding_layout(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<
        fandhe_silicon_core::execution::BindingLayout,
        fandhe_silicon_core::error::ContractError,
    > {
        Err(fandhe_silicon_core::error::ContractError::DeviceMismatch)
    }

    fn pipeline_max_threads(
        &self,
        _: &fandhe_silicon_core::execution::PipelineHandle,
    ) -> Result<u32, fandhe_silicon_core::error::ContractError> {
        Err(fandhe_silicon_core::error::ContractError::Unsupported {
            op: "pipeline_max_threads",
            backend: fandhe_silicon_core::capability::BackendKind::Vulkan,
        })
    }

    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.unchecked.set(self.unchecked.get() + 1);
        Ok(PipelineHandle::__backend_new(0, 0))
    }

    fn create_pipeline_checked(
        &self,
        input: PipelineInput<'_>,
        layout: &BindingLayout,
        declared: &[OperandSpec<'_>],
    ) -> Result<PipelineHandle, ContractError> {
        let mut seen = self.seen.borrow_mut();
        seen.push(format!("{input:?} {layout:?} {declared:?}"));
        match self.error.take() {
            Some(e) => Err(e),
            None => Ok(PipelineHandle::__backend_new(seen.len() as u64, 1)),
        }
    }
}

/// `declared`・スレッドグループの大きさ・共有メモリを `n` で変えたパイプライン。印の番号は `compute` の作成の順。
fn pipeline<'a>(compute: &Compute, declared: &'a [OperandSpec<'a>], n: u32) -> ComputePipeline<'a> {
    ComputePipeline::create_checked(
        compute,
        msl(),
        &BindingLayout::new(vec![0]),
        declared,
        [n, 1, 1],
        vec![ThreadgroupMemory::new(0, 16 * n)],
    )
    .expect("pipeline")
}

fn buffer(dev: &dyn Device) -> Buffer {
    Buffer::from_handle(
        dev.memory()
            .allocate(16, BufferUsage::STORAGE)
            .expect("allocate"),
    )
}

/// 記録の中の `dispatch_checked` の引数だけを順に取り出す。
fn dispatched(dev: &Recorder) -> Vec<String> {
    dev.calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::DispatchChecked { args, .. } => Some(args),
            _ => None,
        })
        .collect()
}

fn oks(n: usize) -> Overrides {
    Overrides {
        dispatch_checked: RefCell::new((0..n).map(|_| Ok(())).collect()),
        ..Overrides::default()
    }
}

#[test]
fn create_checked_calls_the_checked_creation_once_and_returns_errors_as_is() {
    // UPPER-31
    let compute = Compute::default();
    let layout = BindingLayout::new(vec![3, 1]);
    let create =
        || ComputePipeline::create_checked(&compute, msl(), &layout, &DECLARED, [0; 3], vec![]);

    // 宣言と配置の件数の食い違いも、0 のスレッドグループの大きさも、上の層は照らさない。
    assert!(create().is_ok());
    let expected = format!("{:?} {layout:?} {DECLARED:?}", msl());
    assert_eq!(*compute.seen.borrow(), [expected]);

    let error = ContractError::InvalidArgument("C1: injected".into());
    compute.error.replace(Some(error.clone()));
    assert_eq!(create().expect_err("injected"), error);
    assert_eq!(compute.seen.borrow().len(), 2);
    assert_eq!(compute.unchecked.get(), 0);
}

#[test]
fn bind_group_creation_checks_nothing_and_calls_nothing() {
    // UPPER-57
    let dev = Recorder::new(Overrides::default());
    let b = buffer(&dev);
    let entry = BindGroupEntry {
        slot: 7,
        buffer: &b,
        offset: u64::MAX,
    };
    let empty = BindGroupConst {
        slot: 7,
        bytes: &[],
    };
    let _ = BindGroup::new(&[], &[]);
    let _ = BindGroup::new(&[entry, entry], &[empty, empty]);
    assert_eq!(dev.calls(), []);
}

#[test]
fn each_dispatch_is_one_immediate_checked_call_with_the_held_values() {
    // UPPER-16
    let dev = Recorder::new(oks(3));
    let compute = Compute::default();
    let p = pipeline(&compute, &DECLARED, 4);
    let (a, b) = (buffer(&dev), buffer(&dev));
    let group = BindGroup::new(
        &[
            BindGroupEntry {
                slot: 2,
                buffer: &b,
                offset: 8,
            },
            BindGroupEntry {
                slot: 0,
                buffer: &a,
                offset: 0,
            },
        ],
        &[BindGroupConst {
            slot: 5,
            bytes: &[1, 2, 3],
        }],
    );
    let expected = |dims| {
        dispatch_args(
            &PipelineHandle::__backend_new(1, 1),
            &[
                Binding::new(2, b.handle(), 8),
                Binding::new(0, a.handle(), 0),
            ],
            &[ConstantBinding::new(5, &[1, 2, 3])],
            &DECLARED,
            dims,
            [4, 1, 1],
            &[ThreadgroupMemory::new(0, 64)],
        )
    };

    let queue = UpperDevice::new(&dev).queue();
    let pass = queue.create_command_encoder().begin_compute_pass();
    let mut pass = pass.set_pipeline(&p).set_bind_group(&group);
    assert_eq!(dev.calls(), [Call::CreateEncoder]);
    pass.dispatch_workgroups([1, 2, 3]).expect("first");
    assert_eq!(dispatched(&dev), [expected([1, 2, 3])]);
    // 0 も照らさずに渡す。
    pass.dispatch_workgroups([0, 0, 0]).expect("second");
    assert_eq!(dispatched(&dev), [expected([1, 2, 3]), expected([0, 0, 0])]);

    // `end` の後に別のパスを始めても、同じ記録先に記録する。
    let next = pass.end().begin_compute_pass().set_pipeline(&p);
    let mut next = next.set_bind_group(&group);
    next.dispatch_workgroups([9, 1, 1]).expect("third");
    let commands = next.end().finish();
    let calls = dev.calls();
    assert_eq!(calls.len(), 4);
    let encoders: Vec<&String> = calls
        .iter()
        .filter_map(|c| match c {
            Call::DispatchChecked { encoder, .. } => Some(encoder),
            _ => None,
        })
        .collect();
    assert!(encoders.len() == 3 && encoders.iter().all(|e| *e == encoders[0]));

    queue.submit(commands).expect("submit");
    assert_eq!(dev.calls().len(), 5);
}

#[test]
fn dispatch_errors_are_returned_as_is_and_the_pass_stays_usable() {
    // UPPER-2
    let errors = [
        ContractError::InvalidArgument("C4: injected".into()),
        ContractError::DeviceMismatch,
    ];
    let script = [Err(errors[0].clone()), Err(errors[1].clone()), Ok(())];
    let dev = Recorder::new(Overrides {
        dispatch_checked: RefCell::new(script.into()),
        ..Overrides::default()
    });
    let compute = Compute::default();
    let p = pipeline(&compute, &DECLARED, 1);
    let group = BindGroup::new(&[], &[]);
    let queue = UpperDevice::new(&dev).queue();
    let pass = queue.create_command_encoder().begin_compute_pass();
    let mut pass = pass.set_pipeline(&p).set_bind_group(&group);

    assert_eq!(pass.dispatch_workgroups([1; 3]), Err(errors[0].clone()));
    assert_eq!(pass.dispatch_workgroups([1; 3]), Err(errors[1].clone()));
    assert_eq!(pass.dispatch_workgroups([1; 3]), Ok(()));
    assert_eq!(dispatched(&dev).len(), 3);
    queue.submit(pass.end().finish()).expect("submit");
}

#[test]
fn setting_one_value_keeps_the_other_and_calls_nothing() {
    // UPPER-15
    let dev = Recorder::new(oks(3));
    let compute = Compute::default();
    let (p1, p2) = (pipeline(&compute, &DECLARED, 1), pipeline(&compute, &[], 2));
    let consts = [[1u8], [2u8]];
    let [g1, g2] = [0, 1].map(|i| {
        BindGroup::new(
            &[],
            &[BindGroupConst {
                slot: 0,
                bytes: &consts[i],
            }],
        )
    });
    let expected = |id: u32, declared: &[OperandSpec<'_>], c: usize| {
        dispatch_args(
            &PipelineHandle::__backend_new(id.into(), 1),
            &[],
            &[ConstantBinding::new(0, &consts[c])],
            declared,
            [1; 3],
            [id, 1, 1],
            &[ThreadgroupMemory::new(0, 16 * id)],
        )
    };

    let queue = UpperDevice::new(&dev).queue();
    // 束縛の組を渡す前の差し替えは、後のパイプラインが残る。
    let pass = queue.create_command_encoder().begin_compute_pass();
    let mut pass = pass.set_pipeline(&p2).set_pipeline(&p1).set_bind_group(&g1);
    pass.dispatch_workgroups([1; 3]).expect("p1 g1");
    let mut pass = pass.set_bind_group(&g2);
    pass.dispatch_workgroups([1; 3]).expect("p1 g2");
    let mut pass = pass.set_pipeline(&p2);
    pass.dispatch_workgroups([1; 3]).expect("p2 g2");
    let want = [
        expected(1, &DECLARED, 0),
        expected(1, &DECLARED, 1),
        expected(2, &[], 1),
    ];
    assert_eq!(dispatched(&dev), want);

    // パイプラインだけを渡した段からも終えられる。
    let encoder = pass.end().begin_compute_pass().set_pipeline(&p1).end();
    assert_eq!(dev.calls().len(), 4);
    queue.submit(encoder.finish()).expect("submit");
}

#[test]
fn results_equal_the_contract_for_the_shared_dispatch_inputs() {
    // UPPER-2
    let dev = Recorder::new(Overrides::default());
    let compute = dev.compute().expect("compute");
    let queue = UpperDevice::new(&dev).queue();
    for input in &DISPATCH_INPUTS {
        let name = input.name;
        let layout = input.layout();
        let dims = input.dispatch_dims([8; 3]).expect(name);
        let handles = input.allocate_buffers(dev.memory()).expect(name);

        let direct = compute
            .create_pipeline_checked(msl(), &layout, input.declared)
            .and_then(|p| {
                let mut encoder = dev.queue().create_encoder();
                let (bindings, consts) = (input.bindings(&handles), input.constants());
                let declared = input.declared;
                dev.queue().dispatch_checked(
                    &mut encoder,
                    &p,
                    &bindings,
                    &consts,
                    declared,
                    dims,
                    [1; 3],
                    &[],
                )
            });

        let buffers: Vec<Buffer> = handles.into_iter().map(Buffer::from_handle).collect();
        let entries: Vec<BindGroupEntry<'_>> = input
            .buffers
            .iter()
            .zip(&buffers)
            .map(|(s, buffer)| BindGroupEntry {
                slot: s.slot,
                buffer,
                offset: s.offset,
            })
            .collect();
        let consts: Vec<BindGroupConst<'_>> = input
            .constants
            .iter()
            .map(|c| BindGroupConst {
                slot: c.slot,
                bytes: c.bytes,
            })
            .collect();
        let group = BindGroup::new(&entries, &consts);
        let upper = ComputePipeline::create_checked(
            compute,
            msl(),
            &layout,
            input.declared,
            [1; 3],
            vec![],
        )
        .and_then(|p| {
            let pass = queue.create_command_encoder().begin_compute_pass();
            pass.set_pipeline(&p)
                .set_bind_group(&group)
                .dispatch_workgroups(dims)
        });

        assert_eq!(upper, direct, "{name}");
        match (input.expected.prefix(), &upper) {
            (Some(prefix), Err(ContractError::InvalidArgument(m))) => {
                assert!(m.starts_with(prefix), "{name}: {m}")
            }
            // 検査を通った入力は、`StubDevice` の `dispatch_ex` まで届く。
            (
                None,
                Err(ContractError::Unsupported {
                    op: "dispatch_ex", ..
                }),
            ) => {}
            other => panic!("{name}: {other:?}"),
        }
    }
    assert!(
        DISPATCH_INPUTS
            .iter()
            .any(|i| i.expected == ExpectedCheck::Pass)
    );
    assert!(!dev.calls().contains(&Call::DispatchEx));
}

/// 契約の `dispatch_checked` が `injected` を返すとき、上の層の `dispatch_workgroups` が 1 回の呼び出しで `expected` を返せば `Match`。
fn dispatch_verdict(injected: &ContractError, expected: &ContractError) -> RunResult {
    let dev = Recorder::new(Overrides {
        dispatch_checked: RefCell::new([Err(injected.clone())].into()),
        ..Overrides::default()
    });
    let p = pipeline(&Compute::default(), &DECLARED, 1);
    let group = BindGroup::new(&[], &[]);
    let queue = UpperDevice::new(&dev).queue();
    let pass = queue.create_command_encoder().begin_compute_pass();
    let mut pass = pass.set_pipeline(&p).set_bind_group(&group);
    let result = pass.dispatch_workgroups([1; 3]);
    let same = result.as_ref() == Err(expected) && dispatched(&dev).len() == 1;
    RunResult::Verdict(if same {
        Verdict::Match
    } else {
        Verdict::Mismatch
    })
}

#[test]
fn dispatch_check_composes_with_test_frame_judge() {
    let subject = Subject::from_parts("upper_compute_dispatch", &["UPPER-16"], &[]).unwrap();
    let declared = Declaration::from_parts(&[MachineCombination::MetalMacMini], &[]).unwrap();
    let injected = ContractError::InvalidArgument("C4: injected".into());
    let calls = Cell::new(0u32);
    let label = |configured: bool, expected: &ContractError| {
        let setting = RunSetting::from_lookup(|n| {
            (configured && n == COMBINATION_ENV)
                .then(|| OsString::from(MachineCombination::MetalMacMini.name()))
        });
        let outcome = judge(&subject, &declared, &setting, |_| {
            calls.set(calls.get() + 1);
            dispatch_verdict(&injected, expected)
        });
        outcome.label().clone()
    };

    assert_eq!(label(true, &injected), Label::Ok);
    assert_eq!(label(true, &ContractError::DeviceMismatch), Label::Ng);
    assert_eq!(calls.get(), 2);
    // 設定が無ければ確かめを流さない。
    let not_configured = Label::NotRun(NotRunReason::NotConfigured);
    assert_eq!(label(false, &injected), not_configured);
    assert_eq!(calls.get(), 2);
}
