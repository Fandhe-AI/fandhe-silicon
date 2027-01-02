//! 試験用の device で、失敗の値を照らす手順の全部を流す（TASK-2426）。
//!
//! 試験用の device が持たない操作（コピー・0 で埋める・dispatch の投入）は、2 つの道が同じ断りを返すことだけを見る。

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{
    Device, DeviceOwnership, DeviceProvider, DeviceRequest, Profile,
};
use fandhe_silicon_core::error::{CompletionState, CompletionStateEx, ContractError};
use fandhe_silicon_core::execution::PipelineInput;
use fandhe_silicon_core::stub_device::StubDeviceProvider;
use measure_upper_dispatch::failures::{
    BUFFER_LEN, Observation, Value, allocation_limit, compare, destroyed_device, foreign_buffer,
    occlusion_query_set, unusable_handles,
};

/// `failures` がバッファごとに流す操作。手順から操作が抜けたら落ちるように、全部を並べる。
const OPS: [&str; 8] = [
    "write",
    "write_with",
    "read",
    "map_write",
    "copy_from",
    "copy_to",
    "clear",
    "dispatch",
];

fn device() -> Box<dyn Device> {
    StubDeviceProvider::request(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::ProductIndependent,
    })
    .expect("device")
}

fn kernel() -> PipelineInput<'static> {
    PipelineInput::Msl {
        source: "kernel void k() {}",
        entry_point: "k",
    }
}

fn assert_agree(observations: &[Observation]) {
    assert_eq!(compare(observations), Ok(()));
}

/// `case` の 8 つの操作を順に照らす。試験用の device が持つ 4 つは `expected`、残りは断られること。
fn assert_buffer_ops(
    observations: &[Observation],
    case: &str,
    expected: fn(&ContractError) -> bool,
) {
    let of_case: Vec<&Observation> = observations.iter().filter(|o| o.case == case).collect();
    let ops: Vec<&str> = of_case.iter().map(|o| o.op).collect();
    assert_eq!(ops, OPS, "{case}");
    for o in of_case {
        let error = match &o.via_upper {
            Value::Done(Err(e)) | Value::Bytes(Err(e)) => e,
            other => panic!("{case} {}: {other:?}", o.op),
        };
        if matches!(o.op, "write" | "write_with" | "read" | "map_write") {
            assert!(expected(error), "{case} {}: {error:?}", o.op);
        }
    }
}

fn assert_own_contents(observations: &[Observation]) {
    let last = observations.last().expect("observations");
    assert_eq!((last.case, last.op), ("own_buffer", "contents"));
    let pattern = Value::Bytes(Ok(vec![0x3C; 16]));
    assert_eq!((&last.direct, &last.via_upper), (&pattern, &pattern));
}

#[test]
fn a_foreign_buffer_is_rejected_with_the_same_value_on_both_paths() {
    let (d, other) = (device(), device());
    let out = foreign_buffer(d.as_ref(), other.as_ref(), &kernel).expect("procedure");
    assert_agree(&out);
    assert_eq!(out.len(), OPS.len() + 1);
    assert_buffer_ops(&out, "foreign_buffer", |e| {
        *e == ContractError::DeviceMismatch
    });
    assert_own_contents(&out);
}

#[test]
fn unusable_handles_are_rejected_with_the_same_value_on_both_paths() {
    let d = device();
    let out = unusable_handles(d.as_ref(), &kernel).expect("procedure");
    assert_agree(&out);
    assert_eq!(out.len(), 3 * OPS.len() + 1);
    for case in ["unknown_id", "stale_generation", "destroyed"] {
        assert_buffer_ops(&out, case, |e| {
            matches!(e, ContractError::InvalidArgument(_))
        });
    }
    assert_own_contents(&out);
}

#[test]
fn a_lowered_limit_refuses_the_allocation_and_restoring_it_allows_use_again() {
    let d = device();
    let out = allocation_limit(d.as_ref()).expect("procedure");
    assert_agree(&out);
    let seen: Vec<(&str, &Value)> = out.iter().map(|o| (o.op, &o.via_upper)).collect();
    assert_eq!(
        seen,
        [
            (
                "refused",
                &Value::Done(Err(ContractError::AllocationFailed {
                    requested_bytes: BUFFER_LEN
                }))
            ),
            ("restored", &Value::Done(Ok(()))),
            ("usable", &Value::Bytes(Ok(vec![0x3C; 16]))),
        ]
    );
    assert_eq!(d.memory().memory_report().held().limit(), None);
}

#[test]
fn the_caller_limit_is_restored_after_the_allocation_procedure() {
    let d = device();
    d.memory().set_memory_limit(Some(1024)).expect("limit");
    assert_agree(&allocation_limit(d.as_ref()).expect("procedure"));
    assert_eq!(d.memory().memory_report().held().limit(), Some(1024));
}

#[test]
fn an_occlusion_query_set_is_refused_with_the_same_value_on_both_paths() {
    let d = device();
    let out = occlusion_query_set(d.as_ref()).expect("procedure");
    assert_agree(&out);
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].via_upper,
        Value::Done(Err(ContractError::Unsupported {
            op: "create_query_set",
            backend: d.backend(),
        }))
    );
}

#[test]
fn a_destroyed_device_is_left_behind_and_the_survivor_stays_usable() {
    let survivor = device();
    let out = destroyed_device(survivor.as_ref(), device(), device(), &kernel).expect("procedure");
    assert_agree(&out);
    assert_eq!(out.len(), 3 + OPS.len() + 1);
    let head: Vec<(&str, &Value)> = out[..3].iter().map(|o| (o.op, &o.via_upper)).collect();
    assert_eq!(
        head,
        [
            ("work_done_notices", &Value::Notices(1)),
            ("poll", &Value::State(CompletionState::Lost)),
            ("poll_ex", &Value::StateEx(CompletionStateEx::Lost)),
        ]
    );
    assert_buffer_ops(&out, "destroyed_device_buffer", |e| {
        *e == ContractError::DeviceMismatch
    });
    assert_own_contents(&out);
}

#[test]
fn compare_reports_the_observation_whose_values_differ() {
    let d = device();
    let mut out = occlusion_query_set(d.as_ref()).expect("procedure");
    let mut same = out[0].clone();
    same.op = "same";
    out.push(same);
    out[0].via_upper = Value::Done(Ok(()));
    let differing = compare(&out).expect_err("the values differ");
    assert_eq!(differing, [&out[0]]);
}

#[test]
fn compare_rejects_an_empty_list() {
    assert_eq!(compare(&[]), Err(Vec::new()));
}
