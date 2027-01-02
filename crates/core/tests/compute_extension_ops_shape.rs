//! `ComputeOps` の必須のメソッドの形を、公開のパスだけで確かめる（TASK-2041 のポインタ）。
//!
//! 必須の 4 つだけを実装した型が trait を満たすこと、3 つの問合せの署名、問合せの返す値が
//! 既定の本体を持つメソッドの返しを変えないこと、rustdoc の `compile_fail,E0046` の例の形を固定する。

use std::cell::Cell;
use std::collections::BTreeSet;

use fandhe_silicon_core::capability::{BackendKind, CapabilityLevel, FeatureId};
use fandhe_silicon_core::capability_requirement::Requirement;
use fandhe_silicon_core::compute_extension::{ComputeExtensionValues, PipelineExtensionValues};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{
    BindingLayout, ComputeOps, ComputePipelineOptions, PipelineHandle, PipelineInput,
    ThreadgroupMemory,
};

/// 必須の 4 つだけを実装し、決めた値を返して呼ばれた回数を数える。
struct RequiredOnly {
    device: ComputeExtensionValues,
    pipeline: Result<PipelineExtensionValues, ContractError>,
    creates: Cell<u32>,
    queries: Cell<u32>,
}

impl RequiredOnly {
    fn new(
        device: ComputeExtensionValues,
        pipeline: Result<PipelineExtensionValues, ContractError>,
    ) -> Self {
        Self {
            device,
            pipeline,
            creates: Cell::new(0),
            queries: Cell::new(0),
        }
    }
}

impl ComputeOps for RequiredOnly {
    fn create_pipeline(
        &self,
        _input: PipelineInput<'_>,
        _layout: &BindingLayout,
    ) -> Result<PipelineHandle, ContractError> {
        self.creates.set(self.creates.get() + 1);
        Ok(PipelineHandle::__backend_new(5, 2))
    }

    fn compute_extension_values(&self) -> ComputeExtensionValues {
        self.queries.set(self.queries.get() + 1);
        self.device
    }

    fn compute_pipeline_extension_values(
        &self,
        _pipeline: &PipelineHandle,
        _threads_per_threadgroup: [u32; 3],
        _threadgroup_memory: &[ThreadgroupMemory],
    ) -> Result<PipelineExtensionValues, ContractError> {
        self.queries.set(self.queries.get() + 1);
        self.pipeline.clone()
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

    fn pipeline_max_threads(&self, _pipeline: &PipelineHandle) -> Result<u32, ContractError> {
        self.queries.set(self.queries.get() + 1);
        Ok(640)
    }
}

fn unsupported() -> ContractError {
    ContractError::Unsupported {
        op: "compute_pipeline_extension_values",
        backend: BackendKind::Vulkan,
    }
}

/// 値を持たない実装。
fn without_values() -> RequiredOnly {
    RequiredOnly::new(ComputeExtensionValues::new(), Err(unsupported()))
}

/// 両方の問合せが値を返す実装。
fn with_values() -> RequiredOnly {
    RequiredOnly::new(
        ComputeExtensionValues::new().with_max_cluster_size(16),
        Ok(PipelineExtensionValues::new().with_max_cluster_size(8)),
    )
}

fn input() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "",
        entry_point: "main",
    }
}

#[test]
fn required_methods_alone_satisfy_the_trait_and_are_callable_as_dyn() {
    let ops = with_values();
    let d: &dyn ComputeOps = &ops;
    let p = d
        .create_pipeline(input(), &BindingLayout::new(vec![]))
        .expect("pipeline");
    assert_eq!((p.__backend_id(), p.__backend_device_id()), (5, 2));
    assert_eq!(d.compute_extension_values().max_cluster_size(), Some(16));
    let memory = [ThreadgroupMemory::new(0, 16)];
    let v = d
        .compute_pipeline_extension_values(&p, [4, 2, 1], &memory)
        .expect("values");
    assert_eq!(v.max_cluster_size(), Some(8));
    assert_eq!(v.max_cooperative_groups(), None);
    assert_eq!(d.pipeline_max_threads(&p), Ok(640));
    assert_eq!((ops.creates.get(), ops.queries.get()), (1, 3));

    let none = without_values();
    let d: &dyn ComputeOps = &none;
    assert_eq!(d.compute_extension_values().max_cluster_size(), None);
    assert_eq!(
        d.compute_pipeline_extension_values(&p, [4, 2, 1], &memory),
        Err(unsupported())
    );
}

type DeviceQuery = fn(&RequiredOnly) -> ComputeExtensionValues;
type PipelineQuery = fn(
    &RequiredOnly,
    &PipelineHandle,
    [u32; 3],
    &[ThreadgroupMemory],
) -> Result<PipelineExtensionValues, ContractError>;
type MaxThreadsQuery = fn(&RequiredOnly, &PipelineHandle) -> Result<u32, ContractError>;

#[test]
fn query_signatures_are_pinned() {
    let _device: DeviceQuery = <RequiredOnly as ComputeOps>::compute_extension_values;
    let _pipeline: PipelineQuery = <RequiredOnly as ComputeOps>::compute_pipeline_extension_values;
    let _max: MaxThreadsQuery = <RequiredOnly as ComputeOps>::pipeline_max_threads;
}

#[test]
fn query_values_do_not_change_the_default_bodies() {
    let layout = BindingLayout::new(vec![]);
    let requirement = [Requirement {
        feature: FeatureId("feature:test-ops-shape"),
        required: CapabilityLevel::S1,
    }];
    for ops in [without_values(), with_values()] {
        let made = [
            ops.create_pipeline_checked(input(), &layout, &[]),
            ops.create_pipeline_with_requirements(input(), &layout, &[]),
            ops.create_pipeline_checked_with_requirements(input(), &layout, &[], &[]),
        ];
        for p in made {
            let p = p.expect("pipeline");
            assert_eq!((p.__backend_id(), p.__backend_device_id()), (5, 2));
        }
        assert_eq!(ops.creates.get(), 3);

        let rejected = ContractError::UnsupportedExtensionDefault {
            op: "create_pipeline_with_requirements",
        };
        assert_eq!(
            ops.create_pipeline_with_requirements(input(), &layout, &requirement)
                .unwrap_err(),
            rejected
        );
        assert_eq!(
            ops.create_pipeline_checked_with_requirements(input(), &layout, &[], &requirement)
                .unwrap_err(),
            rejected
        );
        assert!(ops.pipeline_cache_key(&input(), true).is_none());
        assert_eq!(
            ops.compile_diagnostics(input(), &layout).unwrap_err(),
            ContractError::UnsupportedExtensionDefault {
                op: "compile_diagnostics"
            }
        );
        assert_eq!((ops.creates.get(), ops.queries.get()), (3, 0));
    }
}

// ---- rustdoc の例の形 ----

const SOURCE: &str = include_str!("../src/execution/compute.rs");
const TRAIT_HEAD: &str = "pub trait ComputeOps {";

/// `fn name(` の行から名前を取り出す。
fn fn_name(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("fn ")?;
    Some(rest.split('(').next()?.trim())
}

/// trait の直下の宣言のうち、既定の本体を持たない（署名が `;` で終わる）ものの名前。
///
/// 前提: ソースは rustfmt で整形済み（宣言は 4 スペースの `    fn ` で始まり、
/// 署名の最後の行が `;` か `{` で終わる）。崩れたときは整形が変わったと分かる文言で落とす。
fn required_methods() -> BTreeSet<&'static str> {
    let body = SOURCE.split(TRAIT_HEAD).nth(1).expect("trait body");
    let mut required = BTreeSet::new();
    let mut pending = None;
    for line in body.lines().take_while(|l| !l.starts_with('}')) {
        if line.starts_with("    fn ") {
            assert!(
                pending.is_none(),
                "rustfmt layout assumption broken: previous signature has no end"
            );
            pending = fn_name(line);
        }
        let end = line.trim_end();
        if end.ends_with(';') {
            required.extend(pending.take());
        } else if end.ends_with('{') {
            pending = None;
        }
    }
    assert!(
        pending.is_none(),
        "rustfmt layout assumption broken: last signature has no end"
    );
    required
}

/// trait の宣言の直前の rustdoc にあるコードの例。(囲みの印, 字下げを除いた行の列)。
fn trait_examples() -> Vec<(&'static str, Vec<&'static str>)> {
    let head = SOURCE.split(TRAIT_HEAD).next().expect("trait head");
    let mut doc: Vec<&str> = head
        .lines()
        .rev()
        .map_while(|l| l.strip_prefix("///"))
        .map(str::trim)
        .collect();
    doc.reverse();
    let mut examples = Vec::new();
    let mut open: Option<(&str, Vec<&str>)> = None;
    for line in doc {
        match (&mut open, line.strip_prefix("```")) {
            (None, Some(tag)) => open = Some((tag, Vec::new())),
            (Some(_), Some(_)) => examples.extend(open.take()),
            (Some((_, lines)), None) => lines.push(line),
            (None, None) => {}
        }
    }
    assert!(open.is_none(), "unclosed example");
    examples
}

/// `compile_fail,E0046` の例が、通る例から必須の 1 つだけを除いた形であること。
#[test]
fn each_e0046_example_lacks_exactly_one_required_method() {
    let required = required_methods();
    assert_eq!(
        required,
        BTreeSet::from([
            "create_pipeline",
            "compute_extension_values",
            "compute_pipeline_extension_values",
            "pipeline_max_threads",
            "pipeline_binding_layout",
        ])
    );

    let examples = trait_examples();
    let names = |lines: &[&'static str]| -> BTreeSet<&'static str> {
        lines.iter().filter_map(|l| fn_name(l)).collect()
    };
    let passing: Vec<_> = examples.iter().filter(|(tag, _)| tag.is_empty()).collect();
    assert_eq!(passing.len(), 1, "passing examples");
    let passing = &passing[0].1;
    assert_eq!(names(passing), required);

    let mut lacking = BTreeSet::new();
    let failing = examples
        .iter()
        .filter(|(tag, _)| *tag == "compile_fail,E0046");
    for (_, lines) in failing {
        let have = names(lines);
        if have.is_empty() {
            continue; // 1 つも実装しない例。
        }
        let missing: Vec<&'static str> = required.difference(&have).cloned().collect();
        assert_eq!(missing.len(), 1, "exactly one missing: {missing:?}");
        assert!(lacking.insert(missing[0]), "distinct targets");
        for line in lines {
            assert!(passing.contains(line), "not in the passing example: {line}");
        }
    }
    assert_eq!(lacking, required);
}

/// 指定を受ける 2 つの作成の既定の本体は、指定の値に依らず断り、`create_pipeline` を呼ばない。
#[test]
fn creation_options_are_refused_without_creating_a_pipeline() {
    let ops = RequiredOnly::new(ComputeExtensionValues::new(), Err(unsupported()));
    let d: &dyn ComputeOps = &ops;
    let input = || PipelineInput::Msl {
        source: "",
        entry_point: "main",
    };
    let layout = BindingLayout::new(vec![0]);
    for options in [true, false].map(ComputePipelineOptions::new) {
        for (op, result) in [
            (
                "create_pipeline_with_options",
                d.create_pipeline_with_options(input(), &layout, &options),
            ),
            (
                "create_pipeline_checked_with_options",
                d.create_pipeline_checked_with_options(input(), &layout, &[], &options),
            ),
        ] {
            assert_eq!(
                result.err(),
                Some(ContractError::UnsupportedExtensionDefault { op })
            );
        }
    }
    assert_eq!((ops.creates.get(), ops.queries.get()), (0, 0));
}
