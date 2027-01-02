//! 試験用の device の問合せの組の口を別の crate から固定する公開テスト（TASK-609）。
//!
//! 確かめるもの: 3 プロファイルで `Some` であること、作成・破棄・種類・個数・周期・書き込み・解決の照らし、
//! 解決の投入を確かめるまで解決先を使う投入とホストの読み書きが拒まれること。

#![cfg(feature = "test-support")]

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::{CompletionState, ContractError};
use fandhe_silicon_core::execution::{CommandEncoder, PipelineStatisticsFlags, SubmitToken};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage};
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QueryType};
use fandhe_silicon_core::stub_device::StubDevice;

fn device(profile: Profile) -> StubDevice {
    StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::ProductIndependent,
    })
}

fn dev() -> StubDevice {
    device(Profile::ComputeOnly)
}

fn is_invalid<T>(r: Result<T, ContractError>) -> bool {
    matches!(r, Err(ContractError::InvalidArgument(_)))
}

fn make_set(d: &StubDevice, count: u32) -> QuerySetHandle {
    d.query_sets()
        .unwrap()
        .create_query_set(&QuerySetDescriptor::new(QueryType::Timestamp, count))
        .unwrap()
}

fn make_buffer(d: &StubDevice) -> BufferHandle {
    d.memory()
        .allocate(
            1024,
            BufferUsage::QUERY_RESOLVE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD,
        )
        .unwrap()
}

fn resolve(
    d: &StubDevice,
    enc: &mut CommandEncoder,
    set: &QuerySetHandle,
    buf: &BufferHandle,
) -> Result<(), ContractError> {
    d.query_sets()
        .unwrap()
        .resolve_query_set(enc, set, 0, 2, buf, 0)
}

/// 解決を 1 つ記録して投入した印を返す。
fn submit_resolve(d: &StubDevice, set: &QuerySetHandle, buf: &BufferHandle) -> SubmitToken {
    let mut enc = d.queue().create_encoder();
    resolve(d, &mut enc, set, buf).unwrap();
    d.queue().submit(enc, &[]).unwrap()
}

fn upload(d: &StubDevice, buf: &BufferHandle) -> Result<(), ContractError> {
    d.memory().upload(buf, 0, &[1, 2, 3, 4])
}

#[test]
fn query_sets_is_some_for_every_profile() {
    for p in [Profile::CpuOnly, Profile::ComputeOnly, Profile::Graphics] {
        assert!(device(p).query_sets().is_some());
    }
}

#[test]
fn create_checks_count_bounds_and_type() {
    let d = dev();
    let ops = d.query_sets().unwrap();
    for c in [0, 4097] {
        assert!(is_invalid(ops.create_query_set(&QuerySetDescriptor::new(
            QueryType::Timestamp,
            c
        ))));
    }
    for c in [1, 4096] {
        let h = make_set(&d, c);
        assert_eq!(h.count(), c);
        assert_eq!(h.ty(), QueryType::Timestamp);
    }
    for ty in [
        QueryType::Occlusion,
        QueryType::PipelineStatistics(PipelineStatisticsFlags::VERTEX_SHADER_INVOCATIONS),
    ] {
        assert!(matches!(
            ops.create_query_set(&QuerySetDescriptor::new(ty, 4)),
            Err(ContractError::Unsupported {
                op: "create_query_set",
                ..
            })
        ));
    }
}

#[test]
fn ids_start_at_one_and_are_not_reused() {
    let d = dev();
    let a = make_set(&d, 2);
    assert_eq!(a.__backend_id(), 1);
    assert_eq!(a.__backend_device_id(), d.generation());
    assert_eq!(a.__backend_generation(), d.generation());
    d.query_sets().unwrap().destroy(a);
    assert_eq!(make_set(&d, 2).__backend_id(), 2);
}

#[test]
fn period_is_positive_and_finite() {
    let p = dev().query_sets().unwrap().timestamp_period().unwrap();
    assert!(p.is_finite() && p > 0.0);
}

#[test]
fn write_timestamp_checks_handle_index_and_encoder() {
    let d = dev();
    let other = dev();
    let ops = d.query_sets().unwrap();
    let set = make_set(&d, 2);
    let mut enc = d.queue().create_encoder();
    assert_eq!(ops.write_timestamp(&mut enc, &set, 0), Ok(()));
    assert_eq!(ops.write_timestamp(&mut enc, &set, 1), Ok(()));
    assert!(is_invalid(ops.write_timestamp(&mut enc, &set, 2)));

    let foreign = make_set(&other, 2);
    assert_eq!(
        ops.write_timestamp(&mut enc, &foreign, 0),
        Err(ContractError::DeviceMismatch)
    );
    let id = d.generation();
    let wrong_generation = QuerySetHandle::__backend_new(id + 100, 1, id, QueryType::Timestamp, 2);
    assert!(is_invalid(ops.write_timestamp(
        &mut enc,
        &wrong_generation,
        0
    )));
    let wrong_count = QuerySetHandle::__backend_new(id, 1, id, QueryType::Timestamp, 3);
    assert!(is_invalid(ops.write_timestamp(&mut enc, &wrong_count, 0)));
    let wrong_type = QuerySetHandle::__backend_new(id, 1, id, QueryType::Occlusion, 2);
    assert!(is_invalid(ops.write_timestamp(&mut enc, &wrong_type, 0)));

    let other_enc_dev = other.queue().create_encoder();
    let mut foreign_enc = other_enc_dev;
    assert!(is_invalid(ops.write_timestamp(&mut foreign_enc, &set, 0)));

    let enc_id = enc.__backend_id();
    d.queue().submit(enc, &[]).unwrap();
    let mut submitted = CommandEncoder::__backend_new(enc_id, None);
    assert!(is_invalid(ops.write_timestamp(&mut submitted, &set, 0)));
}

#[test]
fn destroyed_set_is_rejected() {
    let d = dev();
    let ops = d.query_sets().unwrap();
    let set = make_set(&d, 2);
    let stale = QuerySetHandle::__backend_new(
        set.__backend_generation(),
        set.__backend_id(),
        set.__backend_device_id(),
        set.ty(),
        set.count(),
    );
    ops.destroy(set);
    let mut enc = d.queue().create_encoder();
    assert!(is_invalid(ops.write_timestamp(&mut enc, &stale, 0)));
}

#[test]
fn resolve_checks_destination_and_range() {
    let d = dev();
    let other = dev();
    let ops = d.query_sets().unwrap();
    let set = make_set(&d, 4);
    let mut enc = d.queue().create_encoder();

    let foreign_buf = make_buffer(&other);
    assert_eq!(
        resolve(&d, &mut enc, &set, &foreign_buf),
        Err(ContractError::DeviceMismatch)
    );
    let no_usage = d.memory().allocate(1024, BufferUsage::STORAGE).unwrap();
    assert!(is_invalid(resolve(&d, &mut enc, &set, &no_usage)));

    let buf = make_buffer(&d);
    assert!(is_invalid(
        ops.resolve_query_set(&mut enc, &set, 0, 2, &buf, 8)
    ));
    assert!(is_invalid(
        ops.resolve_query_set(&mut enc, &set, 3, 2, &buf, 0)
    ));
    assert!(is_invalid(
        ops.resolve_query_set(&mut enc, &set, 0, 2, &buf, 1024)
    ));
    assert_eq!(ops.resolve_query_set(&mut enc, &set, 0, 0, &buf, 0), Ok(()));
    assert_eq!(ops.resolve_query_set(&mut enc, &set, 0, 4, &buf, 0), Ok(()));
}

#[test]
fn resolve_blocks_host_access_until_poll_completes() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    assert_eq!(upload(&d, &buf), Ok(()));
    let t = submit_resolve(&d, &set, &buf);
    assert!(is_invalid(upload(&d, &buf)));
    let (tx, rx) = std::sync::mpsc::channel();
    d.memory().download_async(
        &buf,
        0,
        8,
        Box::new(move |r| {
            tx.send(r).unwrap();
        }),
    );
    assert!(is_invalid(rx.recv().unwrap()));
    assert_eq!(d.queue().poll(t), CompletionState::Complete);
    assert_eq!(upload(&d, &buf), Ok(()));
}

#[cfg(feature = "native-blocking-wait")]
#[test]
fn blocking_download_is_rejected_until_confirmed_and_wait_confirms() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    let t = submit_resolve(&d, &set, &buf);
    assert!(is_invalid(d.memory().download_blocking(&buf, 0, 8)));
    d.queue().wait_blocking(t, None).unwrap();
    assert_eq!(d.memory().download_blocking(&buf, 0, 8).unwrap().len(), 8);
}

#[test]
fn poll_ex_confirms_the_resolve() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    let t = submit_resolve(&d, &set, &buf);
    assert!(is_invalid(upload(&d, &buf)));
    d.queue().poll_ex(t);
    assert_eq!(upload(&d, &buf), Ok(()));
}

#[test]
fn recording_a_resolve_into_an_unconfirmed_destination_is_rejected() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    let t = submit_resolve(&d, &set, &buf);
    let mut enc = d.queue().create_encoder();
    assert!(is_invalid(resolve(&d, &mut enc, &set, &buf)));
    d.queue().poll(t);
    assert_eq!(resolve(&d, &mut enc, &set, &buf), Ok(()));
}

#[test]
fn poll_of_a_later_submission_does_not_confirm() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    let t1 = submit_resolve(&d, &set, &buf);
    let later = d.queue().create_encoder();
    let t2 = d.queue().submit(later, &[]).unwrap();
    assert!(t2.sequence > t1.sequence);
    d.queue().poll(t2);
    assert!(is_invalid(upload(&d, &buf)));
    d.queue().poll(t1);
    assert_eq!(upload(&d, &buf), Ok(()));
}

#[test]
fn free_removes_the_destination_from_the_table() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    let stale = BufferHandle::__backend_new(
        buf.__backend_generation(),
        buf.__backend_id(),
        buf.__backend_device_id(),
        buf.size(),
        buf.usage(),
    );
    submit_resolve(&d, &set, &buf);
    d.memory().free(buf);
    let mut enc = d.queue().create_encoder();
    assert!(is_invalid(resolve(&d, &mut enc, &set, &stale)));
}

#[test]
fn submission_rejects_a_resolve_recorded_before_another_submission_resolved_into_it() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    let mut e2 = d.queue().create_encoder();
    resolve(&d, &mut e2, &set, &buf).unwrap();
    let t1 = submit_resolve(&d, &set, &buf);
    assert!(is_invalid(d.queue().submit(e2, &[])));
    // 拒否の後も解決先は確かめていないまま。元の投入の poll の後に通る。
    assert!(is_invalid(upload(&d, &buf)));
    d.queue().poll(t1);
    assert_eq!(upload(&d, &buf), Ok(()));
}

#[test]
fn submit_many_rejection_issues_no_token() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    let mut e2 = d.queue().create_encoder();
    resolve(&d, &mut e2, &set, &buf).unwrap();
    let e3 = d.queue().create_encoder();
    let t1 = submit_resolve(&d, &set, &buf);
    assert!(is_invalid(d.queue().submit_many(vec![e3, e2], &[], &[])));
    let next = d.queue().submit(d.queue().create_encoder(), &[]).unwrap();
    assert_eq!(next.sequence, t1.sequence + 1);
}

#[test]
fn two_resolves_into_the_same_destination_in_one_encoder_are_accepted() {
    let d = dev();
    let set = make_set(&d, 2);
    let buf = make_buffer(&d);
    let mut enc = d.queue().create_encoder();
    resolve(&d, &mut enc, &set, &buf).unwrap();
    resolve(&d, &mut enc, &set, &buf).unwrap();
    assert!(d.queue().submit(enc, &[]).is_ok());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn concurrent_submissions_resolving_into_one_destination_do_not_both_pass() {
    for _ in 0..50 {
        let d = dev();
        let set = make_set(&d, 2);
        let buf = make_buffer(&d);
        let mut e1 = d.queue().create_encoder();
        let mut e2 = d.queue().create_encoder();
        resolve(&d, &mut e1, &set, &buf).unwrap();
        resolve(&d, &mut e2, &set, &buf).unwrap();
        let (r1, r2) = std::thread::scope(|s| {
            let h1 = s.spawn(|| d.queue().submit(e1, &[]));
            let h2 = s.spawn(|| d.queue().submit(e2, &[]));
            (h1.join().unwrap(), h2.join().unwrap())
        });
        // 検査と登録が分かれていると両方が通り、後の登録が先の通し番号を上書きする。
        assert!(
            r1.is_ok() != r2.is_ok(),
            "exactly one submission must pass the ledger check"
        );
        let t = r1.or(r2).unwrap();
        assert!(is_invalid(upload(&d, &buf)));
        d.queue().poll(t);
        assert_eq!(upload(&d, &buf), Ok(()));
    }
}
