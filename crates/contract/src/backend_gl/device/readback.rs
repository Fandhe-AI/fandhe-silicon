//! GL の device の、CPU 側のメモリ（TASK-2647 のポインタ）。
//!
//! `zeroed` は `MemoryOps::allocate` が呼ぶ。`require_gl_buffer` と `lookup` は、公開の操作からは呼ばない。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use super::*;

/// 大きさ分の 0 を持つ CPU 側のメモリ。取れなければ `AllocationFailed`。
pub(super) fn zeroed(byte_len: u64) -> Result<Vec<u8>, ContractError> {
    let failed = || ContractError::AllocationFailed {
        requested_bytes: byte_len,
    };
    let len = usize::try_from(byte_len).map_err(|_| failed())?;
    let mut memory = Vec::new();
    memory.try_reserve_exact(len).map_err(|_| failed())?;
    memory.resize(len, 0);
    Ok(memory)
}

impl GlDevice {
    /// `handle` のバッファを index・vertex・間接引数・束縛の buffer に使えるか。
    ///
    /// - GL の buffer を持たないバッファは `Unsupported`。`op` は呼び手の操作の名前。
    /// - この device の表に無いハンドルは `InvalidArgument`。
    pub(super) fn require_gl_buffer(
        &self,
        handle: &BufferHandle,
        op: &'static str,
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        let buffers = self.lock_buffers();
        match self.lookup(&buffers, handle)?.name {
            Some(_) => Ok(()),
            None => Err(unsupported(op)),
        }
    }

    /// この device が発行し、解放していないバッファ。
    fn lookup<'a>(
        &self,
        buffers: &'a Buffers,
        handle: &BufferHandle,
    ) -> Result<&'a LiveBuffer, ContractError> {
        let found = buffers.live.get(&handle.__backend_id()).filter(|buffer| {
            handle.__backend_device_id() == self.id
                && handle.__backend_generation() == buffer.generation
        });
        found.ok_or_else(|| {
            ContractError::InvalidArgument("the buffer is not held by this device".to_owned())
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::instance_flags::InstanceFlags;

    use super::super::super::checks::assert_calls;
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::encoder::Command;
    use super::super::super::simulation::{Call, GlCall, Logged, SimulatedMarks, Simulation};
    use super::super::super::values::{GlValues, SAMPLE};
    use super::*;

    const ES30: ContextVersion = ContextVersion::Es((3, 0));

    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const GET_SYNC: Call = Call::Gl(GlCall::GetSynciv);

    const PENDING: u64 = 0x9118;

    const READ: BufferUsage = BufferUsage::MAP_READ;
    const WRITE: BufferUsage = BufferUsage::MAP_WRITE;

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
        context: ContextVersion,
    }

    impl Fixture {
        /// `glBufferStorage` を使えない context に device を開く。`errors` は開いた後に読む値で、バッファの名前は 61 から。
        fn open(
            context: ContextVersion,
            simulation: Simulation,
            errors: &[u64],
        ) -> (Self, GlDevice) {
            Self::open_valued(SAMPLE.gl, context, simulation, errors)
        }

        fn open_valued(
            values: GlValues,
            context: ContextVersion,
            simulation: Simulation,
            errors: &[u64],
        ) -> (Self, GlDevice) {
            let simulation = simulation
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(GET_ERROR, &[&[0], errors].concat());
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart {
                context: marks.with_limit(Duration::from_millis(20)),
            });
            let fixture = Self {
                source,
                part,
                context,
            };
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&fixture.part);
            let device =
                GlDevice::open(part, String::new(), None, labels, fixture.context, request)
                    .unwrap();
            (fixture, device)
        }

        fn during<T>(&self, operation: impl FnOnce() -> T) -> (T, Vec<Logged>) {
            self.source.simulation.during(operation)
        }

        #[track_caller]
        fn assert_all_used(&self) {
            assert_eq!(self.source.simulation.unused_answers(), []);
            assert_eq!(self.source.simulation.unused_failures(), []);
        }
    }

    /// device が開くときに作るバッファの名前 22 だけを答える模擬。
    fn no_buffer() -> Simulation {
        Simulation::new().answering(Call::Gl(GlCall::GenBuffers), &[22])
    }

    /// 確保する 1 つ目のバッファの名前 61 も答える模擬。
    fn one_buffer() -> Simulation {
        no_buffer().answering(Call::Gl(GlCall::GenBuffers), &[61])
    }

    // GL-176・GL-179・GL-180
    #[test]
    fn the_extensions_and_the_usage_decide_where_the_contents_live() {
        const OFFERED: GlValues = GlValues {
            extensions: &["GL_ARB_buffer_storage"],
            ..SAMPLE.gl
        };
        // (拡張があるか, 用途, GL の buffer を作るか, CPU 側のメモリを持つか)
        for (storage, usage, gl_buffer, memory) in [
            (false, BufferUsage::STORAGE, true, false),
            (false, READ, true, true),
            (false, WRITE, false, true),
            (false, READ | WRITE, false, true),
            (true, READ, true, false),
            (true, WRITE, true, false),
            (true, READ | WRITE, true, false),
        ] {
            let values = if storage { OFFERED } else { SAMPLE.gl };
            let (simulation, errors): (_, &[u64]) = if gl_buffer {
                (one_buffer(), &[0, 0, 0])
            } else {
                (no_buffer(), &[])
            };
            let (fixture, device) = Fixture::open_valued(values, ES30, simulation, errors);
            let (handle, calls) = fixture.during(|| device.allocate(5, usage).unwrap());
            let generated = calls
                .iter()
                .any(|call| call.call == Call::Gl(GlCall::GenBuffers));
            assert_eq!(generated, gl_buffer, "{storage} {usage:?}");
            let buffers = device.lock_buffers();
            let live = &buffers.live[&handle.__backend_id()];
            assert_eq!(live.name.is_some(), gl_buffer, "{storage} {usage:?}");
            let expected = memory.then(|| vec![0; 5]);
            assert_eq!(live.memory, expected, "{storage} {usage:?}");
            drop(buffers);
            assert_eq!(device.memory_report().held().in_use_bytes(), 5);
            fixture.assert_all_used();
        }
    }

    // GL-179・GL-181
    #[test]
    fn a_buffer_without_a_gl_name_reaches_no_gl_function_but_the_mark() {
        let simulation = no_buffer()
            .answering(Call::Gl(GlCall::FenceSync), &[81])
            .answering(GET_SYNC, &[PENDING, PENDING]);
        let (fixture, device) = Fixture::open(ES30, simulation, &[0]);
        let first = device.allocate(4, WRITE).unwrap();
        let encoder = device.create_encoder();
        let command = Command::BindBuffer(first.__backend_id());
        device
            .encoders
            .record(encoder.__backend_id(), command)
            .unwrap();
        let (token, calls) = fixture.during(|| device.submit_recorded(vec![encoder], &[], &[]));
        token.unwrap();
        // 持たない名前は束縛せず、0 を束縛するだけ。
        let bound =
            |call: &Logged| call.call == Call::Gl(GlCall::BindBuffer) && call.args != "0x8F36 0";
        assert!(!calls.iter().any(bound), "{calls:?}");
        let ((), calls) = fixture.during(|| device.free(first));
        let deleted = |call: &Logged| call.call == Call::Gl(GlCall::DeleteBuffers);
        assert!(!calls.iter().any(deleted));
        let second = device.allocate(4, WRITE).unwrap();
        let ((), calls) = fixture.during(|| drop(device));
        assert_eq!(
            calls.iter().filter(|call| deleted(call)).count(),
            1,
            "{second:?}"
        );
    }

    // GL-179
    #[test]
    fn freeing_a_buffer_without_a_gl_name_returns_its_block() {
        let (fixture, device) = Fixture::open(ES30, no_buffer(), &[]);
        let buffer = device.allocate(4, WRITE).unwrap();
        assert_eq!(device.memory_report().held().in_use_bytes(), 4);
        let ((), calls) = fixture.during(|| device.free(buffer));
        let deleted = |call: &Logged| call.call == Call::Gl(GlCall::DeleteBuffers);
        assert!(!calls.iter().any(deleted), "{calls:?}");
        assert_eq!(device.memory_report().held().in_use_bytes(), 0);
        assert_eq!(device.pending_release_count(), Some(0));
        fixture.assert_all_used();
    }

    // GL-336
    #[test]
    fn only_a_buffer_with_a_gl_name_is_a_binding_or_draw_buffer() {
        let (fixture, device) = Fixture::open(ES30, one_buffer(), &[0, 0, 0, 0]);
        let without = device.allocate(4, WRITE).unwrap();
        let with = device.allocate(4, BufferUsage::VERTEX).unwrap();
        let ((), calls) = fixture.during(|| {
            assert_eq!(
                device.require_gl_buffer(&without, "set_vertex_buffer"),
                Err(unsupported("set_vertex_buffer"))
            );
            assert_eq!(device.require_gl_buffer(&with, "set_vertex_buffer"), Ok(()));
        });
        assert_calls(&calls, &[]);
    }

    #[test]
    fn a_length_the_host_cannot_hold_is_an_allocation_failure() {
        let expected = ContractError::AllocationFailed {
            requested_bytes: u64::MAX,
        };
        assert_eq!(zeroed(u64::MAX).err(), Some(expected));
        assert_eq!(zeroed(3), Ok(vec![0; 3]));
    }
}
