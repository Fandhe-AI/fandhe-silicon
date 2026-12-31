//! 上の層の問合せの組の作成・書き込み・解決・破棄が、渡した値と下-1 の戻り値をそのまま受け渡すことの統合テスト（TASK-2394）。

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::device_descriptor::Trace;
use fandhe_silicon_core::device_trace::__backend_begin_trace;
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::{BindingLayout, PipelineInput};
use fandhe_silicon_core::memory::BufferUsage;
use fandhe_silicon_core::query_set::{QuerySetDescriptor, QuerySetHandle, QuerySetOps, QueryType};
use fandhe_silicon_core::scoped_device::__backend_scoped_with_trace;
use fandhe_silicon_core::stub_device::StubDevice;
use fandhe_silicon_upper::{
    BindGroup, Buffer, CommandEncoder, ComputePipeline, QuerySet, UpperDevice,
};

/// 呼び出しの記録を付けた device と、記録の置き場。置き場は実行ごとに新しく作る（`target` の中に残る）。
fn traced(test: &str) -> (Box<dyn Device>, PathBuf) {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "upper-query-set-{test}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir(&dir).expect("create a scratch directory");
    let trace = __backend_begin_trace(&Trace::Directory(dir.clone())).expect("begin");
    let stub = StubDevice::new(DeviceRequest {
        backend: BackendKind::Metal,
        profile: Profile::ComputeOnly,
        ownership: DeviceOwnership::Shared,
    });
    (
        __backend_scoped_with_trace(Box::new(stub), trace),
        dir.join("fandhe-silicon-trace-1.txt"),
    )
}

/// 記録の中の `name` の行。
fn calls(path: &Path, name: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .expect("read")
        .lines()
        .filter(|line| line.split(' ').next() == Some(name))
        .map(str::to_owned)
        .collect()
}

/// 記録の中の `name` の行がちょうど 1 つで、`fields` を持つこと。
fn assert_one_call(path: &Path, name: &str, fields: &[String]) {
    let calls = calls(path, name);
    assert_eq!(calls.len(), 1, "{calls:?}");
    let words: Vec<&str> = calls[0].split(' ').collect();
    for field in fields {
        assert!(words.contains(&field.as_str()), "{field}: {words:?}");
    }
}

fn ops(dev: &dyn Device) -> &dyn QuerySetOps {
    dev.query_sets().expect("query sets")
}

fn timestamps(dev: &dyn Device) -> QuerySet {
    QuerySet::create(ops(dev), &QuerySetDescriptor::new(QueryType::Timestamp, 8)).unwrap()
}

fn destination(dev: &dyn Device) -> Buffer {
    let usage = BufferUsage::QUERY_RESOLVE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    UpperDevice::new(dev).create_buffer(1024, usage).unwrap()
}

/// `timestamps` が device で最初に作った組を指す、別の handle（`StubDevice` の識別子は 1 から）。
fn first_set_of(dev: &dyn Device) -> QuerySetHandle {
    let id = dev.generation();
    QuerySetHandle::__backend_new(id, 1, id, QueryType::Timestamp, 8)
}

/// 下-1 を直に呼び、`dev` の最初の組がまだ使えるかを見る。
fn resolve_first_set(dev: &dyn Device) -> Result<(), ContractError> {
    let dst = destination(dev);
    let mut encoder = dev.queue().create_encoder();
    ops(dev).resolve_query_set(&mut encoder, &first_set_of(dev), 0, 1, dst.handle(), 0)
}

#[test]
fn create_calls_the_contract_once_and_keeps_the_type_and_count() {
    let (dev, path) = traced("create");

    let set = timestamps(&*dev);

    assert_eq!(set.ty(), QueryType::Timestamp);
    assert_eq!(set.count(), 8);
    assert_one_call(
        &path,
        "query_sets.create_query_set",
        &["count=8".to_owned()],
    );
}

#[test]
fn create_returns_the_contract_error() {
    let (dev, _path) = traced("create-error");

    for desc in [
        QuerySetDescriptor::new(QueryType::Timestamp, 0),
        QuerySetDescriptor::new(QueryType::Occlusion, 8),
    ] {
        let upper = QuerySet::create(ops(&*dev), &desc).map(drop);
        let direct = ops(&*dev).create_query_set(&desc).map(drop);
        assert!(upper.is_err(), "{desc:?}");
        assert_eq!(upper, direct);
    }
}

#[test]
fn resolve_query_set_passes_the_arguments_and_returns_the_contract_value() {
    let (dev, path) = traced("resolve");
    let set = timestamps(&*dev);
    let dst = destination(&*dev);
    let mut encoder = UpperDevice::new(&*dev).queue().create_command_encoder();

    let upper = encoder.resolve_query_set(ops(&*dev), &set, 1, 2, &dst, 256);

    // 直の呼び出しも記録に載るので、その前に行を数える。
    assert_one_call(
        &path,
        "query_sets.resolve_query_set",
        &[
            format!("query_set={}", first_set_of(&*dev).__backend_id()),
            "first=1".to_owned(),
            "count=2".to_owned(),
            format!("dst={}", dst.handle().__backend_id()),
            "offset=256".to_owned(),
        ],
    );

    let mut direct_encoder = dev.queue().create_encoder();
    let direct = ops(&*dev).resolve_query_set(
        &mut direct_encoder,
        &first_set_of(&*dev),
        1,
        2,
        dst.handle(),
        256,
    );
    assert_eq!(upper, Ok(()));
    assert_eq!(upper, direct);
}

#[test]
fn resolve_query_set_returns_the_contract_error() {
    let (dev, _path) = traced("resolve-error");
    let (other, _other_path) = traced("resolve-error-other");
    let set = timestamps(&*dev);
    let foreign = timestamps(&*other);
    let dst = destination(&*dev);
    let mut encoder = UpperDevice::new(&*dev).queue().create_command_encoder();
    let mut direct_encoder = dev.queue().create_encoder();

    let upper = encoder.resolve_query_set(ops(&*dev), &set, 7, 2, &dst, 0);
    let direct = ops(&*dev).resolve_query_set(
        &mut direct_encoder,
        &first_set_of(&*dev),
        7,
        2,
        dst.handle(),
        0,
    );
    assert!(upper.is_err());
    assert_eq!(upper, direct);

    let upper = encoder.resolve_query_set(ops(&*dev), &foreign, 0, 1, &dst, 0);
    let direct = ops(&*dev).resolve_query_set(
        &mut direct_encoder,
        &first_set_of(&*other),
        0,
        1,
        dst.handle(),
        0,
    );
    assert!(upper.is_err());
    assert_eq!(upper, direct);
}

/// パスの 2 段目・3 段目へ進むためのパイプライン。dispatch はしない。
fn pipeline(dev: &dyn Device) -> ComputePipeline<'static> {
    ComputePipeline::create_checked(
        dev.compute().expect("compute"),
        PipelineInput::Msl {
            source: "source",
            entry_point: "main",
        },
        &BindingLayout::new(vec![]),
        &[],
        [1, 1, 1],
        Vec::new(),
    )
    .expect("pipeline")
}

/// 記録先と 3 つの段のパスで `indices` の順に 1 回ずつ書き込み、4 つの戻り値と記録先を返す。
fn write_in_each_stage<'d>(
    mut encoder: CommandEncoder<'d>,
    dev: &dyn Device,
    set: &QuerySet,
    indices: [u32; 4],
) -> ([Result<(), ContractError>; 4], CommandEncoder<'d>) {
    let pipeline = pipeline(dev);
    let bind_group = BindGroup::new(&[], &[]);

    let first = encoder.write_timestamp(ops(dev), set, indices[0]);
    let mut pass = encoder.begin_compute_pass();
    let second = pass.write_timestamp(ops(dev), set, indices[1]);
    let mut pass = pass.set_pipeline(&pipeline);
    let third = pass.write_timestamp(ops(dev), set, indices[2]);
    let mut pass = pass.set_bind_group(&bind_group);
    let fourth = pass.write_timestamp(ops(dev), set, indices[3]);

    ([first, second, third, fourth], pass.end())
}

/// 記録の行の中の `key` の値。
fn value<'a>(line: &'a str, key: &str) -> &'a str {
    line.split(' ')
        .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))
        .unwrap_or_else(|| panic!("{key}: {line}"))
}

#[test]
fn write_timestamp_passes_the_arguments_and_returns_the_contract_value() {
    let (dev, path) = traced("write");
    let set = timestamps(&*dev);
    let encoder = UpperDevice::new(&*dev).queue().create_command_encoder();

    let (upper, encoder) = write_in_each_stage(encoder, &*dev, &set, [1, 2, 3, 4]);

    // 直の呼び出しも記録に載るので、その前に行を数える。
    let lines = calls(&path, "query_sets.write_timestamp");
    assert_eq!(lines.len(), 4, "{lines:?}");
    let id = first_set_of(&*dev).__backend_id().to_string();
    for (line, index) in lines.iter().zip(["1", "2", "3", "4"]) {
        assert_eq!(value(line, "query_set"), id);
        assert_eq!(value(line, "index"), index);
        assert_eq!(value(line, "encoder"), value(&lines[0], "encoder"));
    }

    let mut direct_encoder = dev.queue().create_encoder();
    let direct = ops(&*dev).write_timestamp(&mut direct_encoder, &first_set_of(&*dev), 1);
    assert_eq!(direct, Ok(()));
    assert_eq!(upper, [Ok(()), Ok(()), Ok(()), Ok(())]);
    let _buffer = encoder.finish();
}

#[test]
fn write_timestamp_returns_the_contract_error_and_keeps_the_recording_usable() {
    let (dev, _path) = traced("write-error");
    let (other, _other_path) = traced("write-error-other");
    let set = timestamps(&*dev);
    let foreign = timestamps(&*other);
    let mut direct_encoder = dev.queue().create_encoder();
    let encoder = UpperDevice::new(&*dev).queue().create_command_encoder();

    let (upper, encoder) = write_in_each_stage(encoder, &*dev, &set, [8, 9, 10, 11]);
    for (upper, index) in upper.into_iter().zip(8..) {
        let direct = ops(&*dev).write_timestamp(&mut direct_encoder, &first_set_of(&*dev), index);
        assert!(upper.is_err(), "{index}");
        assert_eq!(upper, direct);
    }

    let (upper, encoder) = write_in_each_stage(encoder, &*dev, &foreign, [0, 1, 2, 3]);
    let direct = ops(&*dev).write_timestamp(&mut direct_encoder, &first_set_of(&*other), 0);
    assert!(direct.is_err());
    for upper in upper {
        assert_eq!(upper, direct);
    }

    let (upper, encoder) = write_in_each_stage(encoder, &*dev, &set, [0, 1, 2, 3]);
    assert_eq!(upper, [Ok(()), Ok(()), Ok(()), Ok(())]);
    let _buffer = encoder.finish();
}

#[test]
fn write_timestamp_on_each_stage_accepts_calls_after_an_error() {
    let (dev, _path) = traced("write-after-error");
    let set = timestamps(&*dev);
    let pipeline = pipeline(&*dev);
    let bind_group = BindGroup::new(&[], &[]);
    let mut pass = UpperDevice::new(&*dev)
        .queue()
        .create_command_encoder()
        .begin_compute_pass();

    assert!(pass.write_timestamp(ops(&*dev), &set, 8).is_err());
    assert_eq!(pass.write_timestamp(ops(&*dev), &set, 0), Ok(()));
    let mut pass = pass.set_pipeline(&pipeline);
    assert!(pass.write_timestamp(ops(&*dev), &set, 8).is_err());
    assert_eq!(pass.write_timestamp(ops(&*dev), &set, 1), Ok(()));
    let mut pass = pass.set_bind_group(&bind_group);
    assert!(pass.write_timestamp(ops(&*dev), &set, 8).is_err());
    assert_eq!(pass.write_timestamp(ops(&*dev), &set, 2), Ok(()));
    let _buffer = pass.end().finish();
}

#[test]
fn destroy_passes_the_handle_to_the_contract() {
    let (dev, path) = traced("destroy");
    let set = timestamps(&*dev);
    assert_eq!(resolve_first_set(&*dev), Ok(()));

    set.destroy(ops(&*dev));

    assert_eq!(calls(&path, "query_sets.destroy").len(), 1);
    assert!(matches!(
        resolve_first_set(&*dev),
        Err(ContractError::InvalidArgument(_))
    ));
}

#[test]
fn destroy_with_the_set_of_another_device_does_nothing() {
    let (dev, _path) = traced("destroy-foreign");
    let (other, other_path) = traced("destroy-foreign-other");
    let set = timestamps(&*dev);
    let _same_id = timestamps(&*other);

    set.destroy(ops(&*other));

    assert_eq!(calls(&other_path, "query_sets.destroy").len(), 1);
    assert_eq!(resolve_first_set(&*dev), Ok(()));
    assert_eq!(resolve_first_set(&*other), Ok(()));
}

#[test]
fn dropping_a_query_set_does_not_destroy_it() {
    let (dev, path) = traced("drop");

    {
        let _set = timestamps(&*dev);
    }

    assert!(calls(&path, "query_sets.destroy").is_empty());
    assert_eq!(resolve_first_set(&*dev), Ok(()));
}
