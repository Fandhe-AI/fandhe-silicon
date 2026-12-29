//! 用途の遷移の記録と実行（TASK-2685 のポインタ）。
//!
//! 記録は、遷移のうち barrier の要るものだけを命令にする。`glMemoryBarrier` を持たない版の context では、照らした後に
//! 何も足さない。実行は投入の中で、命令の順に送る。

#![forbid(unsafe_code)]
#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use fandhe_silicon_core::error::ContractError;
use fandhe_silicon_core::execution::CommandEncoder;
use fandhe_silicon_core::memory::BufferHandle;
use fandhe_silicon_core::texture::TextureHandle;

use super::super::encoder::Command;
use super::super::gl::Current;
use super::super::transition::{
    BufferUses, TextureUses, buffer_barrier_bits, buffer_barrier_targets, buffer_needs_barrier,
    texture_barrier_bits,
};
use super::GlDevice;

impl GlDevice {
    /// `encoder` の記録に、バッファの遷移の barrier を足す。組は、ハンドル、遷移の元の用途、先の用途。
    ///
    /// - 照らす順は、ロスト（`DeviceLost`）、記録先、各ハンドルを並びの順に device（`DeviceMismatch`）、世代と表と大きさ
    ///   （`InvalidArgument`）。どれかが失敗すれば、1 つも足さない。
    /// - 足した命令のバッファは、投入の完了まで GL から消されない。
    pub(super) fn record_buffer_transitions(
        &self,
        encoder: &mut CommandEncoder,
        transitions: &[(&BufferHandle, BufferUses, BufferUses)],
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        self.encoders.check_open(encoder.__backend_id())?;
        let mut commands = Vec::new();
        {
            let buffers = self.lock_buffers();
            for &(handle, from, to) in transitions {
                let buffer = self.checked_buffer(&buffers, handle)?;
                if buffer_needs_barrier(from, to) {
                    commands.push(Command::BufferBarrier { buffer, to });
                }
            }
        }
        self.record_barriers(encoder, commands)
    }

    /// `encoder` の記録に、テクスチャの遷移の barrier を多くて 1 つ足す。組は、ハンドル、遷移の元の用途、先の用途。
    ///
    /// エラー: ロストは `DeviceLost`、次に記録先、各ハンドルを並びの順に照らし、ほかの device のテクスチャは
    /// `DeviceMismatch`、表に無いテクスチャは `InvalidArgument`。命令はテクスチャを指さない。
    pub(super) fn record_texture_transitions(
        &self,
        encoder: &mut CommandEncoder,
        transitions: &[(&TextureHandle, TextureUses, TextureUses)],
    ) -> Result<(), ContractError> {
        self.check_not_lost()?;
        self.encoders.check_open(encoder.__backend_id())?;
        for &(handle, ..) in transitions {
            self.check_texture(handle)?;
        }
        let bits = texture_barrier_bits(transitions.iter().map(|&(_, from, to)| (from, to)));
        let command = (bits != 0).then_some(Command::TextureBarrier { bits });
        self.record_barriers(encoder, command.into_iter().collect())
    }

    /// barrier の命令を記録に足す。`glMemoryBarrier` を持たない版の context と、空の並びでは何もしない。
    fn record_barriers(
        &self,
        encoder: &mut CommandEncoder,
        commands: Vec<Command>,
    ) -> Result<(), ContractError> {
        if commands.is_empty() || !self.context.has_memory_barriers() {
            return Ok(());
        }
        self.encoders.record_all(encoder.__backend_id(), commands)?;
        encoder.__backend_record();
        Ok(())
    }

    /// `BufferBarrier` の実行。先の用途の target にバッファを束縛して barrier を送り、束縛を解く。
    ///
    /// GL の buffer を持たないバッファは、束縛せずに barrier だけを送る。`ELEMENT_ARRAY_BUFFER` の束縛は、
    /// `restore_state` が束縛した vertex array object に入る。
    pub(super) fn run_buffer_barrier(&self, gl: &Current<'_>, buffer: u64, to: BufferUses) {
        let buffers = self.lock_buffers();
        let name = buffers.held(buffer).name.as_ref();
        if name.is_some() {
            for target in buffer_barrier_targets(to) {
                gl.bind_buffer(target, name);
            }
        }
        send_barrier(gl, buffer_barrier_bits(to));
        // `GL_PIXEL_UNPACK_BUFFER` が残ると、後のテクスチャの確保がホストのポインタをバッファの中の位置と読む。
        if name.is_some() {
            for target in buffer_barrier_targets(to) {
                gl.bind_buffer(target, None);
            }
        }
    }
}

/// barrier を送る。関数の無い context の投入は、`start_submission` が命令を送る前に断る。
pub(super) fn send_barrier(gl: &Current<'_>, bits: u32) {
    gl.memory_barrier(bits)
        .expect("start_submission refuses a barrier without its function");
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::memory::BufferUsage;

    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{Call, GlCall, Logged, SimulatedMarks, Simulation};
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::super::version::ContextProfile;
    use super::super::*;
    use super::*;

    /// 模擬の値の版（`SAMPLE`）。
    const DESKTOP: ContextVersion = ContextVersion::Desktop((4, 6), ContextProfile::Core);
    const UPLOAD: BufferUsage = BufferUsage::UPLOAD;

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
    }

    impl Fixture {
        /// `context` の版の device を開く。バッファの名前は `buffers` の順。
        fn open(context: ContextVersion, buffers: &[u64]) -> (Self, GlDevice) {
            Self::open_with(SAMPLE.gl, context, buffers)
        }

        /// `open` の、模擬の context が `values` のもの。
        fn open_with(
            values: GlValues,
            context: ContextVersion,
            buffers: &[u64],
        ) -> (Self, GlDevice) {
            let simulation = Simulation::new()
                .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                .answering(Call::Gl(GlCall::GenBuffers), &[22])
                .answering(Call::Gl(GlCall::GenBuffers), buffers)
                .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                .answering(Call::Gl(GlCall::FenceSync), &[81, 82, 83, 84])
                .answering(Call::Gl(GlCall::GetSynciv), &[0x9119; 16])
                .answering(Call::Gl(GlCall::ClientWaitSync), &[0x911C; 16])
                .answering(Call::Gl(GlCall::GetError), &[0; 64]);
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart {
                context: marks.with_limit(Duration::from_millis(20)),
            });
            let fixture = Self { source, part };
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&fixture.part);
            let device =
                GlDevice::open(part, String::new(), None, labels, context, request).unwrap();
            (fixture, device)
        }

        /// 1 つの記録先に `record` で積んで投入し、束縛と barrier の呼び出しだけを返す。
        fn barrier_calls(
            &self,
            device: &GlDevice,
            record: impl FnOnce(&mut CommandEncoder),
        ) -> Vec<String> {
            let mut encoder = device.create_encoder();
            record(&mut encoder);
            let (result, calls) = self
                .source
                .simulation
                .during(|| device.submit_recorded(vec![encoder], &[], &[]));
            result.unwrap();
            barriers(&calls)
        }
    }

    fn barriers(calls: &[Logged]) -> Vec<String> {
        calls
            .iter()
            .filter_map(|logged| match logged.call {
                Call::Gl(call @ (GlCall::BindBuffer | GlCall::MemoryBarrier)) => {
                    Some(format!("{}({})", call.function(), logged.args))
                }
                _ => None,
            })
            .collect()
    }

    // GL-277・GL-278
    #[test]
    fn a_recorded_buffer_barrier_is_sent_in_the_submission() {
        let (fixture, device) = Fixture::open(DESKTOP, &[61]);
        let buffer = device.allocate(16, UPLOAD).unwrap();
        let calls = fixture.barrier_calls(&device, |encoder| {
            let storage = BufferUses::STORAGE_READ_WRITE;
            device
                .record_buffer_transitions(encoder, &[(&buffer, storage, BufferUses::UNIFORM)])
                .unwrap();
        });
        assert_eq!(calls, ["glMemoryBarrier(0x0004)"]);
    }

    // GL-277・GL-279
    #[test]
    fn a_recorded_texture_barrier_is_sent_in_the_submission() {
        let (fixture, device) = Fixture::open(DESKTOP, &[]);
        let texture = texture(&fixture, &device);
        let calls = fixture.barrier_calls(&device, |encoder| {
            let storage = TextureUses::STORAGE_WRITE_ONLY;
            device
                .record_texture_transitions(encoder, &[(&texture, storage, TextureUses::RESOURCE)])
                .unwrap();
        });
        assert_eq!(calls, ["glMemoryBarrier(0x0008)"]);
    }

    // GL-277
    #[test]
    fn barriers_keep_their_places_among_the_other_commands() {
        let (fixture, device) = Fixture::open(DESKTOP, &[61, 62]);
        let written = device.allocate(16, UPLOAD).unwrap();
        let between = device.allocate(16, UPLOAD).unwrap();
        let texture = texture(&fixture, &device);
        let calls = fixture.barrier_calls(&device, |encoder| {
            let storage = BufferUses::STORAGE_READ_WRITE;
            device
                .record_buffer_transitions(encoder, &[(&written, storage, BufferUses::UNIFORM)])
                .unwrap();
            let command = Command::BindBuffer(between.__backend_id());
            device
                .encoders
                .record(encoder.__backend_id(), command)
                .unwrap();
            let storage = TextureUses::STORAGE_WRITE_ONLY;
            device
                .record_texture_transitions(encoder, &[(&texture, storage, TextureUses::RESOURCE)])
                .unwrap();
        });
        assert_eq!(
            calls,
            [
                "glMemoryBarrier(0x0004)",
                "glBindBuffer(0x8F36 62)",
                "glMemoryBarrier(0x0008)",
            ]
        );
    }

    // GL-277
    #[test]
    fn a_barrier_without_its_function_is_refused_at_the_submission() {
        let values = GlValues {
            version: Some("OpenGL ES 3.0 Simulated"),
            ..SAMPLE.gl
        };
        let (fixture, device) = Fixture::open_with(values, DESKTOP, &[61]);
        let buffer = device.allocate(16, UPLOAD).unwrap();
        let texture = texture(&fixture, &device);
        let mut with_buffer = device.create_encoder();
        let storage = BufferUses::STORAGE_READ_WRITE;
        device
            .record_buffer_transitions(&mut with_buffer, &[(&buffer, storage, BufferUses::UNIFORM)])
            .unwrap();
        let mut with_texture = device.create_encoder();
        let storage = TextureUses::STORAGE_WRITE_ONLY;
        device
            .record_texture_transitions(
                &mut with_texture,
                &[(&texture, storage, TextureUses::RESOURCE)],
            )
            .unwrap();
        for encoder in [with_buffer, with_texture] {
            let (result, calls) = fixture
                .source
                .simulation
                .during(|| device.submit_recorded(vec![encoder], &[], &[]));
            assert!(
                matches!(result, Err(ContractError::Unsupported { .. })),
                "{result:?}"
            );
            assert_eq!(barriers(&calls), [""; 0]);
        }
    }

    /// 2 次元の `R32Uint` のテクスチャ。
    fn texture(fixture: &Fixture, device: &GlDevice) -> TextureHandle {
        use fandhe_silicon_core::texture::{
            TextureDescriptor, TextureDimension, TextureExtent, TextureUsage,
        };
        use fandhe_silicon_core::texture_format::TextureFormat;

        fixture
            .source
            .simulation
            .answer_next(Call::Gl(GlCall::GenTextures), 91);
        let size = TextureExtent {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        };
        let usage = TextureUsage::COPY_DST;
        let desc =
            TextureDescriptor::new(TextureDimension::D2, size, TextureFormat::R32Uint, usage);
        device.create_texture(&desc).unwrap()
    }
}
