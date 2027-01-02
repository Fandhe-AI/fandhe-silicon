//! 行列の写しの記録と一時の行列の公開の試験（TASK-2754 のポインタ）。
//!
//! 試験用の device（そのまま・2 つの包み）と、受けた呼び出しを数えるだけの口で確かめる。GPU は使わない。
#![cfg(feature = "test-support")]

use std::cell::Cell;

use fandhe_silicon_core::allocator_report::ResourceKind;
use fandhe_silicon_core::capability::BackendKind;
use fandhe_silicon_core::device::{Device, DeviceOwnership, DeviceRequest, Profile};
use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::CommandEncoder;
use fandhe_silicon_core::matrix::{
    MatrixDescriptor, MatrixElementType, MatrixOperand, MatrixOperandSide, MatrixOps, MatrixRegion,
    MatrixSection, TemporaryMatrix, VectorDescriptor,
};
use fandhe_silicon_core::memory::{BufferHandle, BufferUsage, MapMode};
use fandhe_silicon_core::scoped_device::__backend_scoped;
use fandhe_silicon_core::stub_device::StubDevice;
#[cfg(feature = "api-validation")]
use fandhe_silicon_core::validation_layer::ValidationLayer;

fn stub(profile: Profile) -> Box<dyn Device> {
    Box::new(StubDevice::new(DeviceRequest {
        backend: BackendKind::Vulkan,
        profile,
        ownership: DeviceOwnership::Shared,
    }))
}

/// そのままの device と、2 つの包み（検証の層は feature `api-validation` があるときだけ）。
fn devices() -> Vec<(&'static str, Box<dyn Device>)> {
    let compute = || stub(Profile::ComputeOnly);
    vec![
        ("stub", compute()),
        ("scoped", __backend_scoped(compute())),
        #[cfg(feature = "api-validation")]
        ("validation", Box::new(ValidationLayer::new(compute()))),
    ]
}

/// 2 行 3 列の `Uint16` が 2 つ。行の間隔は 8、行列の間隔は 16。長さは 30。
fn descriptor() -> MatrixDescriptor {
    MatrixDescriptor::new(2, 3, 8, 2, 16, MatrixElementType::Uint16).expect("descriptor")
}

/// 3 行 2 列の `Uint16` が 1 つ。詰め物なしで長さは 12。
fn transposed_descriptor() -> MatrixDescriptor {
    MatrixDescriptor::new(3, 2, 4, 1, 0, MatrixElementType::Uint16).expect("descriptor")
}

fn buffer(device: &dyn Device, values: &[u16]) -> BufferHandle {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    let usage = BufferUsage::STORAGE | BufferUsage::UPLOAD | BufferUsage::DOWNLOAD;
    let handle = device
        .memory()
        .allocate(bytes.len() as u64, usage)
        .expect("allocate");
    device.memory().upload(&handle, 0, &bytes).expect("upload");
    handle
}

fn read(device: &dyn Device, buffer: &BufferHandle) -> Vec<u16> {
    let (send, receive) = std::sync::mpsc::channel();
    device.memory().download_async(
        buffer,
        0,
        buffer.size(),
        Box::new(move |result| send.send(result).expect("send")),
    );
    let bytes = receive.recv().expect("callback").expect("download");
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| u16::from_le_bytes(*b))
        .collect()
}

/// 確保したまま解放していないバッファの数。
fn live(device: &dyn Device) -> u64 {
    device.internal_counters().core(ResourceKind::Buffer).live()
}

/// バッファの確保と手放しの累計。
fn counts(device: &dyn Device) -> (u64, u64) {
    let counters = device.internal_counters();
    let buffers = counters.core(ResourceKind::Buffer);
    (buffers.created(), buffers.released())
}

fn side(matrix: MatrixOperand<'_>) -> MatrixOperandSide<'_> {
    MatrixOperandSide {
        matrix,
        matrix_index: 0,
        row_origin: 0,
        column_origin: 0,
        transposed: false,
    }
}

fn region(buffer: &BufferHandle, descriptor: MatrixDescriptor) -> MatrixOperandSide<'_> {
    side(MatrixOperand::Region(MatrixRegion {
        buffer,
        offset_bytes: 0,
        descriptor,
    }))
}

fn temporary<'a>(matrix: &'a TemporaryMatrix<'a>) -> MatrixOperandSide<'a> {
    side(MatrixOperand::Temporary(matrix))
}

/// 2 つ目の行列を使う。値は 0 から順の 16 個で、行の末尾の 1 個は詰め物。
fn source_values() -> Vec<u16> {
    (100..116).collect()
}

/// 2 つ目の行列の (0,0)..(1,2) を転置して置いた 3 行 2 列。
const TRANSPOSED: [u16; 6] = [108, 112, 109, 113, 110, 114];

#[test]
fn a_copy_runs_at_submit_directly_and_through_a_temporary() {
    for (name, device) in devices() {
        let device = &*device;
        let source = buffer(device, &source_values()[..]);
        let direct = buffer(device, &[7; 6]);
        let via = buffer(device, &[7; 6]);
        let held = live(device);
        let (created, released) = counts(device);

        let ops = device.matrices().expect("matrix ops");
        assert_eq!(ops.backend_kind(), BackendKind::Vulkan, "{name}");
        let mut encoder = device.queue().create_encoder();
        let section = MatrixSection::new(ops, &mut encoder);
        let middle = section.temporary_matrix(descriptor()).expect("temporary");
        let from = MatrixOperandSide {
            matrix_index: 1,
            ..region(&source, descriptor())
        };
        let mut to = region(&direct, transposed_descriptor());
        to.transposed = true;
        // 転置した側は、行数と列数を入れ替えて置く。
        section.copy(2, 3, from, to).expect("direct");
        // 一時の行列は、書いた写しと同じ記録の後の写しで読める。
        section
            .copy(2, 3, from, temporary(&middle))
            .expect("to temporary");
        let mut to = region(&via, transposed_descriptor());
        to.transposed = true;
        section
            .copy(2, 3, temporary(&middle), to)
            .expect("from temporary");

        assert_eq!(read(device, &direct), [7; 6], "{name}: only recorded");
        assert_eq!(live(device), held + 1, "{name}: held until submit");
        device.queue().submit(encoder, &[]).expect("submit");
        assert_eq!(read(device, &direct), TRANSPOSED, "{name}");
        assert_eq!(read(device, &via), TRANSPOSED, "{name}");
        assert_eq!(
            counts(device),
            (created + 1, released + 1),
            "{name}: released once after submit"
        );
    }
}

#[test]
fn a_new_temporary_is_zeroed_and_every_temporary_is_released() {
    for (name, device) in devices() {
        let device = &*device;
        let out = buffer(device, &[7; 16]);
        let held = live(device);
        let ops = device.matrices().expect("matrix ops");
        let vector = VectorDescriptor::new(4, 1, 16, MatrixElementType::Float32).expect("vector");

        // 投入せずに捨てる。
        let (created, released) = counts(device);
        {
            let mut encoder = device.queue().create_encoder();
            let section = MatrixSection::new(ops, &mut encoder);
            let matrix = section.temporary_matrix(descriptor()).expect("matrix");
            let v = section.temporary_vector(vector).expect("vector");
            assert_eq!(v.descriptor(), vector);
            section
                .copy(2, 3, temporary(&matrix), region(&out, descriptor()))
                .expect("copy");
            assert_eq!(live(device), held + 2, "{name}");
        }
        assert_eq!(
            counts(device),
            (created + 2, released + 2),
            "{name}: released once on discard"
        );
        assert_eq!(read(device, &out), [7; 16], "{name}: nothing ran");

        // 投入が失敗する。写し先でないバッファを手放してから投入する。
        let gone = buffer(device, &[1; 16]);
        let mut encoder = device.queue().create_encoder();
        let section = MatrixSection::new(ops, &mut encoder);
        let matrix = section.temporary_matrix(descriptor()).expect("matrix");
        section
            .copy(2, 3, region(&gone, descriptor()), temporary(&matrix))
            .expect("copy");
        section
            .copy(2, 3, temporary(&matrix), region(&out, descriptor()))
            .expect("copy");
        device.memory().free(gone);
        let (created, released) = counts(device);
        let rejected = device.queue().submit(encoder, &[]);
        assert!(
            matches!(rejected, Err(ContractError::InvalidArgument(_))),
            "{name}: {rejected:?}"
        );
        assert_eq!(
            counts(device),
            (created, released + 1),
            "{name}: released once on a failed submit"
        );
        assert_eq!(live(device), held, "{name}");
        assert_eq!(read(device, &out), [7; 16], "{name}: nothing ran");

        // 中身は 0。
        let mut encoder = device.queue().create_encoder();
        let section = MatrixSection::new(ops, &mut encoder);
        let matrix = section.temporary_matrix(descriptor()).expect("matrix");
        section
            .copy(2, 3, temporary(&matrix), region(&out, descriptor()))
            .expect("copy");
        device.queue().submit(encoder, &[]).expect("submit");
        assert_eq!(
            read(device, &out),
            [0, 0, 0, 7, 0, 0, 0, 7, 7, 7, 7, 7, 7, 7, 7, 7],
            "{name}"
        );
        assert_eq!(live(device), held, "{name}");
    }
}

#[test]
fn a_rejected_copy_adds_nothing() {
    for (name, device) in devices() {
        let device = &*device;
        let source = buffer(device, &[1; 16]);
        let out = buffer(device, &[7; 16]);
        let other = stub(Profile::ComputeOnly);
        let foreign = buffer(&*other, &[1; 16]);
        let ops = device.matrices().expect("matrix ops");
        let mut encoder = device.queue().create_encoder();
        let section = MatrixSection::new(ops, &mut encoder);
        let small =
            MatrixDescriptor::new(1, 1, 2, 1, 0, MatrixElementType::Uint16).expect("descriptor");
        let tiny = section.temporary_matrix(small).expect("temporary");

        let from = region(&source, descriptor());
        let to = region(&out, descriptor());
        for (rows, from, to) in [
            (0, from, to),
            (3, from, to),
            (2, from, from),
            (2, from, temporary(&tiny)),
        ] {
            let result = section.copy(rows, 3, from, to);
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{name}: {result:?}"
            );
        }
        assert_eq!(
            section.copy(2, 3, region(&foreign, descriptor()), to),
            Err(ContractError::DeviceMismatch),
            "{name}"
        );
        device.queue().submit(encoder, &[]).expect("submit");
        assert_eq!(read(device, &out), [7; 16], "{name}");
    }
}

/// 書き込み用のビューを貸したことがあるバッファは、写し元にすると投入が `Unsupported` になり、写し先にはできる。
#[test]
fn a_source_that_lent_a_write_view_is_refused_at_submit() {
    for (name, device) in devices() {
        let device = &*device;
        let memory = device.memory();
        let out = buffer(device, &[7; 16]);
        let plain = buffer(device, &[1; 16]);
        let usage = BufferUsage::STORAGE | BufferUsage::MAP_WRITE;
        let mut lent = memory.allocate(32, usage).expect("allocate");
        memory.map_async(
            &lent,
            MapMode::Write,
            0,
            32,
            Box::new(|mapped| assert_eq!(mapped, Ok(()))),
        );
        drop(memory.mapped_range_mut(&mut lent, 0, 32).expect("view"));
        memory.unmap(&mut lent).expect("unmap");

        let ops = device.matrices().expect("matrix ops");
        let submit = |from: &BufferHandle, to: &BufferHandle| {
            let mut encoder = device.queue().create_encoder();
            MatrixSection::new(ops, &mut encoder)
                .copy(2, 3, region(from, descriptor()), region(to, descriptor()))
                .expect("copy");
            device.queue().submit(encoder, &[]).map(drop)
        };
        assert_eq!(
            submit(&lent, &out),
            Err(ContractError::Unsupported {
                op: "submit",
                backend: BackendKind::Vulkan,
            }),
            "{name}"
        );
        assert_eq!(read(device, &out), [7; 16], "{name}");
        assert_eq!(submit(&plain, &lent), Ok(()), "{name}");
    }
}

#[test]
fn a_temporary_of_another_recording_or_device_is_rejected() {
    for (name, device) in devices() {
        let device = &*device;
        let out = buffer(device, &[7; 16]);
        let ops = device.matrices().expect("matrix ops");
        let other = stub(Profile::ComputeOnly);
        let other_ops = other.matrices().expect("matrix ops");

        let mut first = device.queue().create_encoder();
        let mut second = device.queue().create_encoder();
        let mut elsewhere = other.queue().create_encoder();
        let first_section = MatrixSection::new(ops, &mut first);
        let second_section = MatrixSection::new(ops, &mut second);
        let other_section = MatrixSection::new(other_ops, &mut elsewhere);
        let mine = first_section
            .temporary_matrix(descriptor())
            .expect("temporary");
        // 同じ番号の一時の行列を、どの区間にも持たせる。
        let sibling = second_section
            .temporary_matrix(descriptor())
            .expect("temporary");
        let theirs = other_section
            .temporary_matrix(descriptor())
            .expect("temporary");

        let to = region(&out, descriptor());
        for foreign in [&theirs, &sibling] {
            let result = first_section.copy(2, 3, temporary(foreign), to);
            assert!(
                matches!(result, Err(ContractError::InvalidArgument(_))),
                "{name}: {result:?}"
            );
        }
        // 区間を通さず口を直接呼んでも、別の記録の一時の行列は断る。
        let mut third = device.queue().create_encoder();
        let direct = ops.record_matrix_copy(&mut third, 2, 3, temporary(&mine), to);
        assert!(
            matches!(direct, Err(ContractError::InvalidArgument(_))),
            "{name}: {direct:?}"
        );
        device.queue().submit(third, &[]).expect("submit");
        assert_eq!(read(device, &out), [7; 16], "{name}");
    }
}

/// 呼び出しを数えるだけで、どれも受ける口。
#[derive(Default)]
struct Accepting {
    copies: Cell<u32>,
}

impl MatrixOps for Accepting {
    fn backend_kind(&self) -> BackendKind {
        BackendKind::Vulkan
    }

    fn create_matrix_temporary(
        &self,
        _encoder: &mut CommandEncoder,
        _byte_len: u64,
    ) -> Result<u64, ContractError> {
        Ok(0)
    }

    fn record_matrix_copy(
        &self,
        _encoder: &mut CommandEncoder,
        _rows: u64,
        _columns: u64,
        _source: MatrixOperandSide<'_>,
        _destination: MatrixOperandSide<'_>,
    ) -> Result<(), ContractError> {
        self.copies.set(self.copies.get() + 1);
        Ok(())
    }
}

#[test]
fn the_section_rejects_a_foreign_temporary_before_the_port_sees_it() {
    let ops = Accepting::default();
    let mut first = CommandEncoder::__backend_new(1, None);
    let mut second = CommandEncoder::__backend_new(2, None);
    let first = MatrixSection::new(&ops, &mut first);
    let second = MatrixSection::new(&ops, &mut second);
    let mine = first.temporary_matrix(descriptor()).expect("temporary");
    let theirs = second.temporary_matrix(descriptor()).expect("temporary");
    for (from, to) in [(&theirs, &mine), (&mine, &theirs)] {
        let result = first.copy(2, 3, temporary(from), temporary(to));
        assert!(
            matches!(result, Err(ContractError::InvalidArgument(_))),
            "{result:?}"
        );
    }
    assert_eq!(ops.copies.get(), 0);
    first
        .copy(2, 3, temporary(&mine), temporary(&mine))
        .expect("own");
    assert_eq!(ops.copies.get(), 1);
}

#[test]
fn a_temporary_follows_the_limits_of_an_allocation() {
    let device = stub(Profile::ComputeOnly);
    let ops = device.matrices().expect("matrix ops");
    let held = live(&*device);
    let limit = device.limits().max_buffer_bytes;
    let huge = MatrixDescriptor::new(1, limit + 1, limit + 1, 1, 0, MatrixElementType::Uint8)
        .expect("descriptor");
    let mut encoder = device.queue().create_encoder();
    let section = MatrixSection::new(ops, &mut encoder);
    let expected = device
        .memory()
        .allocate_transient(limit + 1, BufferUsage::STORAGE)
        .expect_err("over the limit");
    assert_eq!(section.temporary_matrix(huge).map(|_| ()), Err(expected));
    assert_eq!(live(&*device), held);
}

#[test]
fn the_port_is_absent_without_compute() {
    assert!(stub(Profile::CpuOnly).matrices().is_none());
    assert!(
        __backend_scoped(stub(Profile::CpuOnly))
            .matrices()
            .is_none()
    );
    #[cfg(feature = "api-validation")]
    assert!(
        ValidationLayer::new(stub(Profile::CpuOnly))
            .matrices()
            .is_none()
    );
}

/// 操作を上書きしない口は、記録先に何も足さず `Unsupported` を返す。
#[test]
fn default_operations_are_unsupported() {
    struct Bare;
    impl MatrixOps for Bare {
        fn backend_kind(&self) -> BackendKind {
            BackendKind::Metal
        }
    }
    let mut encoder = CommandEncoder::__backend_new(1, None);
    let section = MatrixSection::new(&Bare, &mut encoder);
    let buffer = BufferHandle::__backend_new(1, 1, 1, 64, BufferUsage::STORAGE);
    let unsupported = |op| ContractError::Unsupported {
        op,
        backend: BackendKind::Metal,
    };
    assert_eq!(
        section.temporary_matrix(descriptor()).map(|_| ()),
        Err(unsupported("create_matrix_temporary"))
    );
    assert_eq!(
        section.copy(
            2,
            3,
            region(&buffer, descriptor()),
            region(&buffer, descriptor())
        ),
        Err(unsupported("record_matrix_copy"))
    );
}
