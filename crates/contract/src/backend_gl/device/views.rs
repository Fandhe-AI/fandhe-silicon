//! GL の device の、対応付けた範囲のビュー（TASK-2648 のポインタ）。`MemoryOps` の同じ操作の本体。
//!
//! バッファの表から CPU 側のメモリ（バッファの全体か、対応付けた範囲の写し）を引いて、`HostMemory` に貸させる。GL は呼ばず、順番も取らない。

#![forbid(unsafe_code)]

use fandhe_silicon_core::memory::{MappedRange, MappedRangeMut};

use super::*;

/// `id` のバッファの CPU 側のメモリと、その先頭のバッファの中の位置。
fn mapped_memory(buffers: &mut Buffers, id: u64) -> Result<(&mut HostMemory, u64), ContractError> {
    let found = buffers
        .live
        .get_mut(&id)
        .and_then(|buffer| match &mut buffer.copy {
            // 写しは対応付けた範囲だけを持つ。
            Some(copy) => Some((&mut copy.memory, copy.offset)),
            None => buffer.memory.as_mut().map(|memory| (memory, 0)),
        });
    found
        .ok_or_else(|| ContractError::InvalidArgument("the buffer has no mapped memory".to_owned()))
}

impl GlDevice {
    /// `MemoryOps::mapped_range` の本体。読み取り用の向きで対応付けた範囲の中を貸す。
    pub(super) fn lend_mapped_range<'a>(
        &'a self,
        handle: &'a BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRange<'a>, ContractError> {
        self.check_not_lost()?;
        let mut buffers = self.lock_buffers();
        self.own_buffer(&buffers, handle)?;
        let (memory, origin) = mapped_memory(&mut buffers, handle.__backend_id())?;
        memory.lend(origin, offset, len)
    }

    /// `MemoryOps::mapped_range_mut` の本体。書き込み用の向きで対応付けた範囲の中を貸す。
    pub(super) fn lend_mapped_range_mut<'a>(
        &'a self,
        handle: &'a mut BufferHandle,
        offset: u64,
        len: u64,
    ) -> Result<MappedRangeMut<'a>, ContractError> {
        self.check_not_lost()?;
        let mut buffers = self.lock_buffers();
        self.own_buffer(&buffers, handle)?;
        let (memory, origin) = mapped_memory(&mut buffers, handle.__backend_id())?;
        memory.lend_mut(origin, offset, len)
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::checks::assert_calls;
    use super::super::super::simulation::{Call, GlCall};
    use super::super::readback::tests::{ES30, Fixture, lost, no_buffer, one_buffer};
    use super::*;

    const READ: BufferUsage = BufferUsage::MAP_READ;
    const WRITE: BufferUsage = BufferUsage::MAP_WRITE;

    /// 呼び出しの中で成功する対応付けをする。
    fn map(device: &GlDevice, handle: &BufferHandle, mode: MapMode, offset: u64, len: u64) {
        let seen = Arc::new(Mutex::new(None));
        let held = Arc::clone(&seen);
        let callback = Box::new(move |result| *held.lock().unwrap() = Some(result));
        device.map_buffer_async(handle, mode, offset, len, callback);
        assert_eq!(seen.lock().unwrap().take(), Some(Ok(())));
    }

    fn refused<T>(result: Result<T, ContractError>) -> bool {
        matches!(result, Err(ContractError::InvalidArgument(_)))
    }

    // GL-183・GL-184・GL-185・GL-186
    #[test]
    fn what_is_written_through_a_view_is_read_through_the_next_mapping() {
        let (fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let mut handle = device.allocate(16, WRITE | READ).unwrap();
        let ((), calls) = fixture.during(|| {
            map(&device, &handle, MapMode::Write, 8, 8);
            let mut view = device.lend_mapped_range_mut(&mut handle, 8, 8).unwrap();
            view.copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
            drop(view);
            device.unmap_buffer(&mut handle).unwrap();
            map(&device, &handle, MapMode::Read, 0, 16);
            let all = device.lend_mapped_range(&handle, 0, 16).unwrap();
            assert_eq!(all[..8], [0; 8]);
            assert_eq!(all[8..], [1, 2, 3, 4, 5, 6, 7, 8]);
            let part = device.lend_mapped_range(&handle, 8, 4).unwrap();
            assert_eq!(part[..], [1, 2, 3, 4]);
            assert!(device.lend_mapped_range(&handle, 16, 0).unwrap().is_empty());
            drop((all, part));
            device.unmap_buffer(&mut handle).unwrap();
        });
        assert_calls(&calls, &[]);
        fixture.assert_all_used();
    }

    // GL-183
    #[test]
    fn a_view_of_a_read_back_buffer_holds_the_gl_contents() {
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::MapBufferRange), &[5])
            .answering(Call::Gl(GlCall::UnmapBuffer), &[1]);
        let (fixture, device) = Fixture::open(ES30, simulation, &[0, 0, 0, 0, 0, 0]);
        let handle = device.allocate(8, READ).unwrap();
        map(&device, &handle, MapMode::Read, 0, 8);
        let view = device.lend_mapped_range(&handle, 0, 8).unwrap();
        assert_eq!(view[..], [5; 8]);
        // 貸している間は、読み戻しも拒む。中身は変わらない。
        assert!(refused(device.read_back(&handle, |_| ())));
        assert_eq!(view[..], [5; 8]);
        fixture.assert_all_used();
    }

    #[test]
    fn views_follow_the_direction_the_range_and_the_loans() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let mut handle = device.allocate(16, WRITE | READ).unwrap();
        assert!(refused(device.lend_mapped_range(&handle, 0, 16)));
        map(&device, &handle, MapMode::Read, 0, 16);
        assert!(refused(device.lend_mapped_range_mut(&mut handle, 0, 16)));
        assert!(refused(device.lend_mapped_range(&handle, 8, 16)));
        assert!(refused(device.lend_mapped_range(&handle, 4, 4)));
        device.unmap_buffer(&mut handle).unwrap();

        map(&device, &handle, MapMode::Write, 0, 16);
        let view = device.lend_mapped_range_mut(&mut handle, 0, 16).unwrap();
        // 忘れたビューは戻らない。
        std::mem::forget(view);
        assert!(refused(device.lend_mapped_range_mut(&mut handle, 0, 16)));
        assert!(refused(device.unmap_buffer(&mut handle)));
    }

    #[test]
    fn a_buffer_freed_with_a_lent_view_keeps_its_memory_until_the_view_returns() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let handle = device.allocate(16, WRITE | READ).unwrap();
        // 借用の規則で、ビューを持つハンドルは手放せないので、同じ番号のハンドルをもう 1 つ作る。
        let other = BufferHandle::__backend_new(
            device.generation(),
            handle.__backend_id(),
            device.id,
            16,
            handle.usage(),
        );
        map(&device, &handle, MapMode::Read, 0, 16);
        let view = device.lend_mapped_range(&handle, 0, 16).unwrap();
        let id = handle.__backend_id();
        device.free(other);
        assert_eq!(device.pending_release_count(), Some(1));
        assert_eq!(view[..], [0; 16]);
        assert!(refused(device.lend_mapped_range(&handle, 0, 16)));
        // ビューは、ほかのスレッドで落としても戻る。
        std::thread::scope(|scope| {
            scope.spawn(move || drop(view));
        });
        assert_eq!(device.maps.check_not_mapped(id), Ok(()));
        // 消すのは、次に順番を取ったとき。
        let next = device.allocate(4, WRITE).unwrap();
        assert_eq!(device.pending_release_count(), Some(0), "{next:?}");
    }

    #[test]
    fn a_gl_buffer_freed_with_a_lent_view_is_deleted_after_the_view_returns() {
        let delete = Call::Gl(GlCall::DeleteBuffers);
        let simulation = one_buffer()
            .answering(Call::Gl(GlCall::MapBufferRange), &[5])
            .answering(Call::Gl(GlCall::UnmapBuffer), &[1]);
        let (fixture, device) = Fixture::open(ES30, simulation, &[0, 0, 0, 0, 0, 0]);
        let handle = device.allocate(8, READ).unwrap();
        let other = BufferHandle::__backend_new(
            device.generation(),
            handle.__backend_id(),
            device.id,
            8,
            handle.usage(),
        );
        map(&device, &handle, MapMode::Read, 0, 8);
        let view = device.lend_mapped_range(&handle, 0, 8).unwrap();
        let ((), calls) = fixture.during(|| device.free(other));
        assert!(
            calls.iter().all(|logged| logged.call != delete),
            "{calls:?}"
        );
        assert_eq!(device.pending_release_count(), Some(1));
        assert_eq!(view[..], [5; 8]);
        drop(view);
        let ((), calls) = fixture.during(|| {
            let gl = device.enter().unwrap();
            device.delete_doomed(&gl).unwrap();
        });
        let deleted = calls.iter().filter(|logged| logged.call == delete).count();
        assert_eq!(deleted, 1, "{calls:?}");
        assert_eq!(device.pending_release_count(), Some(0));
    }

    /// ビューを値で受けて落とし、その中で解放済みのバッファの CPU 側のメモリを手放す。
    fn drop_then_sweep<V>(device: &GlDevice, view: V) {
        drop(view);
        let gl = device.enter().unwrap();
        device.delete_doomed(&gl).unwrap();
    }

    #[test]
    fn a_view_passed_by_value_can_be_dropped_before_its_buffer_is_swept() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        for mode in [MapMode::Read, MapMode::Write] {
            let mut handle = device.allocate(16, WRITE | READ).unwrap();
            // 借用の規則で、ビューを持つハンドルは手放せないので、同じ番号のハンドルをもう 1 つ作る。
            let other = BufferHandle::__backend_new(
                device.generation(),
                handle.__backend_id(),
                device.id,
                16,
                handle.usage(),
            );
            map(&device, &handle, mode, 0, 16);
            if mode == MapMode::Read {
                let view = device.lend_mapped_range(&handle, 0, 16).unwrap();
                device.free(other);
                drop_then_sweep(&device, view);
            } else {
                let view = device.lend_mapped_range_mut(&mut handle, 0, 16).unwrap();
                device.free(other);
                drop_then_sweep(&device, view);
            }
            assert_eq!(device.pending_release_count(), Some(0));
        }
    }

    #[test]
    fn the_public_operations_map_lend_and_unmap() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let memory: &dyn MemoryOps = &device;
        let mut handle = memory.allocate(16, WRITE | READ).unwrap();
        let level =
            device.query(fandhe_silicon_core::feature_key::FEATURE_MAPPABLE_PRIMARY_BUFFERS);
        assert_eq!(level, CapabilityLevel::Unsupported);
        for (mode, expected) in [(MapMode::Write, None), (MapMode::Read, Some([7; 16]))] {
            let (sender, done) = std::sync::mpsc::channel();
            let callback = Box::new(move |result| sender.send(result).unwrap());
            memory.map_async(&handle, mode, 0, 16, callback);
            assert_eq!(done.try_recv(), Ok(Ok(())));
            match expected {
                None => {
                    let mut view = memory.mapped_range_mut(&mut handle, 0, 16).unwrap();
                    view.copy_from_slice(&[7; 16]).unwrap();
                }
                Some(bytes) => {
                    let view = memory.mapped_range(&handle, 0, 16).unwrap();
                    assert_eq!(view[..], bytes);
                }
            }
            assert_eq!(memory.unmap(&mut handle), Ok(()));
        }
    }

    #[test]
    fn a_buffer_with_another_usage_is_refused_when_mapped() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let memory: &dyn MemoryOps = &device;
        let handle = memory.allocate(16, WRITE | BufferUsage::STORAGE).unwrap();
        let (sender, done) = std::sync::mpsc::channel();
        let callback = Box::new(move |result| sender.send(result).unwrap());
        memory.map_async(&handle, MapMode::Write, 0, 16, callback);
        assert_eq!(
            done.try_recv(),
            Ok(Err(ContractError::Unsupported {
                op: "map_async",
                backend: BackendKind::Gl,
            }))
        );
    }

    #[test]
    fn a_lost_device_lends_nothing() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let mut handle = device.allocate(16, WRITE).unwrap();
        map(&device, &handle, MapMode::Write, 0, 16);
        device.lose();
        let expected = Some(lost(&device));
        assert_eq!(
            device.lend_mapped_range_mut(&mut handle, 0, 16).err(),
            expected
        );
        assert_eq!(device.unmap_buffer(&mut handle).err(), expected);
    }

    #[test]
    fn dropping_a_device_with_a_forgotten_view_does_not_panic() {
        let (_fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let mut handle = device.allocate(16, WRITE).unwrap();
        map(&device, &handle, MapMode::Write, 0, 16);
        std::mem::forget(device.lend_mapped_range_mut(&mut handle, 0, 16).unwrap());
        drop(device);
    }

    // GL-190
    #[cfg(feature = "api-validation")]
    #[test]
    fn the_validation_layer_refuses_a_buffer_without_a_map_usage() {
        use fandhe_silicon_core::validation_layer::ValidationLayer;

        let (fixture, device) = Fixture::open(ES30, one_buffer(), &[0, 0, 0]);
        let layer = ValidationLayer::new(Box::new(device));
        let memory = layer.memory();
        let handle = memory.allocate(16, BufferUsage::STORAGE).unwrap();
        let ((), calls) = fixture.during(|| {
            for mode in [MapMode::Read, MapMode::Write] {
                let seen = Arc::new(Mutex::new(None));
                let held = Arc::clone(&seen);
                let callback = Box::new(move |result| *held.lock().unwrap() = Some(result));
                memory.map_async(&handle, mode, 0, 16, callback);
                let result = seen.lock().unwrap().take().unwrap();
                assert!(
                    matches!(result, Err(ContractError::ValidationFailed { .. })),
                    "{result:?}"
                );
            }
        });
        assert_calls(&calls, &[]);
    }
}
