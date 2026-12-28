//! GL の device のテクスチャの確保と破棄（TASK-2650 のポインタ）。
//!
//! 渡す記述子は、共通の検査（`validate_texture_descriptor`・`validate_texture_capabilities`）を通したもの。ここでは調べ直さない。
//! 確保した中身は決まっていない。読む操作の側が、書かれていない所を読ませないこと。

use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;

use fandhe_silicon_core::texture::{
    TextureDescriptor, TextureDimension, TextureExtent, TextureHandle, TextureUsage,
};
use fandhe_silicon_core::texture_format::TextureFormat;

use super::super::gl::{MissingFunction, Renderbuffer, Texture};
use super::super::texture::{self, Fill, Plan, Support, images, plan};
use super::super::version::ContextVersion;
use super::*;

const OP: &str = "create_texture";

/// テクスチャの識別子の源。
static NEXT_TEXTURE_ID: AtomicU64 = AtomicU64::new(1);

/// 識別子を 1 つ取る。尽きていれば、操作 `op` の失敗を返す。
fn next_id(op: &'static str) -> Result<u64, ContractError> {
    take_next(&NEXT_TEXTURE_ID).ok_or_else(|| ContractError::BackendFailure {
        op,
        backend: BACKEND,
        detail: "texture id space is exhausted".to_owned(),
    })
}

/// テクスチャを表す GL の物。
enum Name {
    Texture {
        name: Texture,
        /// 確保したときの target。
        target: texture::Target,
    },
    Renderbuffer(Renderbuffer),
    /// context の既定の framebuffer。GL の名前は 0 で、この device の物ではない。
    DefaultFramebuffer,
}

impl Name {
    /// 消す。既定の framebuffer では何もしない。
    fn delete(self, gl: &Current<'_>) {
        match self {
            Self::Texture { name, .. } => gl.delete_texture(name),
            Self::Renderbuffer(name) => gl.delete_renderbuffer(name),
            Self::DefaultFramebuffer => {}
        }
    }

    /// 名前を付ける相手。既定の framebuffer は、この device の物でないので付けない。
    fn named(&self) -> Option<Named<'_>> {
        match self {
            Self::Texture { name, .. } => Some(Named::Texture(name)),
            Self::Renderbuffer(name) => Some(Named::Renderbuffer(name)),
            Self::DefaultFramebuffer => None,
        }
    }
}

/// 発行済みのテクスチャ 1 つ。
struct LiveTexture {
    /// ハンドルに載せた世代。
    generation: u64,
    name: Name,
    /// 使う命令を送った最後の投入。無ければ 0。
    last_use: u64,
}

/// テクスチャの表。
#[derive(Default)]
pub(super) struct Textures {
    /// 発行済みのテクスチャ。鍵はハンドルの識別子。
    live: BTreeMap<u64, LiveTexture>,
    /// 破棄を受け付けて、GL から消していない物。
    doomed: Vec<LiveTexture>,
}

impl Textures {
    /// 破棄を受け付けた物のうち、使った投入の完了を確かめた物を GL から消す。`confirmed` は、確かめた最後の投入。
    pub(super) fn delete_doomed(&mut self, gl: &Current<'_>, confirmed: u64) {
        let unused = |texture: &mut LiveTexture| texture.last_use <= confirmed;
        for texture in self.doomed.extract_if(.., unused) {
            texture.name.delete(gl);
        }
    }

    /// 持っている物を全部 GL から消す。使っている投入が残っていないときに呼ぶ。
    pub(super) fn delete_all(self, gl: &Current<'_>) {
        for texture in self.doomed.into_iter().chain(self.live.into_values()) {
            texture.name.delete(gl);
        }
    }

    /// 使う命令を送った最後の投入を書く欄。発行済みでなければ `None`。
    pub(super) fn last_use(&mut self, id: u64) -> Option<&mut u64> {
        self.live.get_mut(&id).map(|texture| &mut texture.last_use)
    }
}

/// テクスチャと renderbuffer と、既定の framebuffer を表す値の数。公開の計数器には載せない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TextureCounts {
    /// 発行済み。
    pub(super) live: usize,
    /// 破棄を受け付けて、消していないもの。
    pub(super) pending: usize,
}

/// テクスチャの確保のために context が持つものを読む。版が約束する関数でも、ポインタが無ければ持たないとする。
///
/// 拡張は、版だけでは決まらない GLES 3.1 でだけ読む。
pub(super) fn read_support(gl: &Current<'_>, context: ContextVersion) -> Support {
    let extensions = match context {
        ContextVersion::Es((3, 1)) => gl.extensions(),
        _ => None,
    };
    let support = Support::of(context, extensions.as_deref());
    Support {
        storage: support.storage && gl.has_texture_storage(),
        multisample: support.multisample.filter(|call| gl.has_multisample(*call)),
        ..support
    }
}

/// `plan` のとおりに確保する。GL の失敗はエラーにだけ出る。名前を作れなければ `None`。
///
/// 確保の関数が無ければ、作った名前と `Err` を返す。
fn allocate(gl: &Current<'_>, plan: Plan) -> Option<(Name, Result<(), MissingFunction>)> {
    match plan {
        Plan::Renderbuffer {
            samples,
            internal,
            size,
        } => {
            let name = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(Some(&name));
            let allocated = gl.allocate_renderbuffer(samples, internal, size);
            gl.bind_renderbuffer(None);
            Some((Name::Renderbuffer(name), allocated))
        }
        Plan::Texture {
            target,
            nearest,
            internal,
            size,
            fill,
        } => {
            let name = gl.create_texture()?;
            gl.bind_texture(target, Some(&name));
            if nearest {
                gl.set_nearest_filters(target);
            }
            let allocated = match fill {
                Fill::Storage { levels } => {
                    gl.allocate_texture_storage(target, levels, internal, size)
                }
                Fill::Images { levels, pixels } => {
                    for image in images(target, size, levels) {
                        gl.allocate_texture_image(target, image, internal, pixels);
                    }
                    Ok(())
                }
                Fill::Multisample { call, samples } => {
                    let [width, height, _] = size;
                    gl.allocate_multisampled(call, samples, internal, [width, height])
                }
            };
            gl.bind_texture(target, None);
            Some((Name::Texture { name, target }, allocated))
        }
    }
}

impl GlDevice {
    /// 表の錠を取る。扱いは `lock_buffers` と同じ。
    pub(super) fn lock_textures(&self) -> MutexGuard<'_, Textures> {
        self.textures.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// テクスチャを確保する。
    ///
    /// - 作り方を選べない記述子は、GL を呼ばずに `texture::plan` のエラー。
    /// - 順番・溜まっていたエラー・確保の失敗の扱いは、バッファの `allocate` と同じ。
    /// - 名前（`desc.label`）は、`Labels` が送ると決めた device だけが、確保の後に付ける。途中の NUL は `InvalidArgument`。
    pub(super) fn create_texture(
        &self,
        desc: &TextureDescriptor<'_>,
    ) -> Result<TextureHandle, ContractError> {
        self.check_not_lost()?;
        let plan = plan(desc, self.texture_support)?;
        let label = self.prepare_label(desc.label)?;
        let id = next_id(OP)?;

        let gl = self.enter()?;
        self.delete_doomed(&gl)?;
        self.keep_earlier_errors(OP, &gl)?;
        let allocated = allocate(&gl, plan);
        let mut errors = read_errors(&gl);
        let name = match allocated {
            Some((name, Ok(()))) if errors.is_empty() => name,
            Some((name, allocated)) => {
                name.delete(&gl);
                // 作り方は関数の有無を見て選んであるので、関数が無いとは答えない。答えたら、受けない呼び出しと同じ失敗にする。
                // 空のままだとメモリ不足と読まれる。
                if allocated.is_err() && errors.is_empty() {
                    errors.push(GL_INVALID_OPERATION);
                }
                return Err(self.allocation_failure(OP, &errors));
            }
            None => return Err(self.allocation_failure(OP, &errors)),
        };
        if let (Some(label), Some(object)) = (&label, name.named())
            && let Err(errors) = self.name_object(&gl, object, label)
        {
            name.delete(&gl);
            return Err(self.allocation_failure(OP, &errors));
        }
        Ok(self.issue_texture(id, name, desc))
    }

    /// context の既定の framebuffer を表すテクスチャを作る。GL は呼ばない。
    ///
    /// - 戻り値: mip も層も 1 で、幅と高さが 0 の 2 次元のテクスチャ。用途は描画先だけ。本当の大きさは GL の側が決める。
    /// - `format`: 既定の framebuffer の形式。合っているかは照らさない。
    pub(super) fn create_default_framebuffer(
        &self,
        format: TextureFormat,
    ) -> Result<TextureHandle, ContractError> {
        self.check_not_lost()?;
        let size = TextureExtent {
            width: 0,
            height: 0,
            depth_or_array_layers: 1,
        };
        let usage = TextureUsage::RENDER_ATTACHMENT;
        let desc = TextureDescriptor::new(TextureDimension::D2, size, format, usage);
        let id = next_id("create_default_framebuffer")?;
        Ok(self.issue_texture(id, Name::DefaultFramebuffer, &desc))
    }

    /// 表に入れて、ハンドルを作る。
    fn issue_texture(&self, id: u64, name: Name, desc: &TextureDescriptor<'_>) -> TextureHandle {
        let generation = self.generation();
        let live = LiveTexture {
            generation,
            name,
            last_use: 0,
        };
        self.lock_textures().live.insert(id, live);
        TextureHandle::__backend_new(generation, id, self.id, desc)
    }

    /// テクスチャを破棄する。この device の表に無いハンドルでは何もしない。
    ///
    /// 待たない。送った命令が使っているときと、順番が取れないときの扱いは、バッファの解放と同じ。
    pub(super) fn destroy_texture(&self, handle: &TextureHandle) {
        {
            let mut textures = self.lock_textures();
            let id = handle.__backend_id();
            let known = textures.live.get(&id).is_some_and(|texture| {
                handle.__backend_device_id() == self.id
                    && handle.__backend_generation() == texture.generation
            });
            if !known {
                return;
            }
            if let Some(texture) = textures.live.remove(&id) {
                textures.doomed.push(texture);
            }
        }
        self.flush_doomed();
    }

    /// 発行済みのテクスチャの target。GL のテクスチャでなければ `None`。
    ///
    /// エラー: ほかの device のハンドルは `DeviceMismatch`、表に無いハンドルは `InvalidArgument`。
    pub(super) fn texture_target(
        &self,
        handle: &TextureHandle,
    ) -> Result<Option<texture::Target>, ContractError> {
        if handle.__backend_device_id() != self.id {
            return Err(ContractError::DeviceMismatch);
        }
        let textures = self.lock_textures();
        let live = textures.live.get(&handle.__backend_id());
        let live = live
            .filter(|texture| texture.generation == handle.__backend_generation())
            .ok_or_else(|| unknown("texture"))?;
        Ok(match live.name {
            Name::Texture { target, .. } => Some(target),
            Name::Renderbuffer(_) | Name::DefaultFramebuffer => None,
        })
    }

    /// テクスチャの数。
    pub(super) fn texture_counts(&self) -> TextureCounts {
        let textures = self.lock_textures();
        TextureCounts {
            live: textures.live.len(),
            pending: textures.doomed.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use fandhe_silicon_core::instance_flags::InstanceFlags;
    use fandhe_silicon_core::texture::TEXTURE_MULTISAMPLE;

    use super::super::super::checks::{Row, assert_calls};
    use super::super::super::context::MarkSource;
    use super::super::super::debug::DebugChoice;
    use super::super::super::simulation::{
        Call, EglCall, GlCall, Logged, SimulatedMarks, Simulation, When,
    };
    use super::super::super::texture::{Multisample, insufficient};
    use super::super::super::values::{GlValues, SAMPLE};
    use super::super::super::version::ContextProfile::Core;
    use super::*;

    const ES30: ContextVersion = ContextVersion::Es((3, 0));
    const GL33: ContextVersion = ContextVersion::Desktop((3, 3), Core);
    const GL43: ContextVersion = ContextVersion::Desktop((4, 3), Core);

    const GET_ERROR: Call = Call::Gl(GlCall::GetError);
    const GL_INVALID_VALUE: u32 = 0x0501;
    const GEN_TEXTURES: Call = Call::Gl(GlCall::GenTextures);
    const GEN_RENDERBUFFERS: Call = Call::Gl(GlCall::GenRenderbuffers);
    const MARK: Row<'_> = Row::passes(Call::Egl(EglCall::MakeCurrent), "");
    const READ_ERROR: Row<'_> = Row::passes(GET_ERROR, "");
    const DELETE_TEXTURE: Row<'_> = Row::passes(Call::Gl(GlCall::DeleteTextures), "71");

    const SAMPLED: TextureUsage = TextureUsage::TEXTURE_BINDING;
    const ATTACHMENT: TextureUsage = TextureUsage::RENDER_ATTACHMENT;

    /// 2 次元の `Rgba8Unorm`。大きさは幅・高さ・層数。
    fn descriptor(
        [width, height, layers]: [u32; 3],
        usage: TextureUsage,
        (levels, samples): (u32, u32),
    ) -> TextureDescriptor<'static> {
        let size = TextureExtent {
            width,
            height,
            depth_or_array_layers: layers,
        };
        let format = TextureFormat::Rgba8Unorm;
        let mut desc = TextureDescriptor::new(TextureDimension::D2, size, format, usage);
        desc.mip_level_count = levels;
        desc.sample_count = samples;
        desc
    }

    fn plain() -> TextureDescriptor<'static> {
        descriptor([8, 4, 1], SAMPLED, (1, 1))
    }

    struct Fixture {
        source: Arc<SimulatedMarks>,
        part: Arc<GlPart>,
        context: ContextVersion,
    }

    impl Fixture {
        /// `errors` は、`devices` 個の device を開いた後に読む値。
        fn new(
            context: ContextVersion,
            devices: usize,
            simulation: Simulation,
            errors: &[u64],
        ) -> Self {
            Self::valued(SAMPLE.gl, context, devices, simulation, errors)
        }

        /// `new` の、模擬が返す GL の値を選ぶもの。
        fn valued(
            values: GlValues,
            context: ContextVersion,
            devices: usize,
            simulation: Simulation,
            errors: &[u64],
        ) -> Self {
            let simulation = (0..devices)
                .fold(simulation, |simulation, _| {
                    simulation
                        .answering(Call::Gl(GlCall::GenVertexArrays), &[11])
                        .answering(Call::Gl(GlCall::GenBuffers), &[22])
                        .answering(Call::Gl(GlCall::GenFramebuffers), &[33, 44])
                })
                .answering(GET_ERROR, &[&vec![0; devices], errors].concat());
            let source = Arc::new(SimulatedMarks { simulation, values });
            let marks = SharedContext::new(Arc::clone(&source) as Arc<dyn MarkSource>);
            let part = Arc::new(GlPart {
                context: marks.with_limit(Duration::from_millis(20)),
            });
            Self {
                source,
                part,
                context,
            }
        }

        fn open(&self) -> GlDevice {
            let request = DeviceRequest {
                backend: BACKEND,
                profile: Profile::ComputeOnly,
                ownership: DeviceOwnership::ProductIndependent,
            };
            let labels = Labels::new(DebugChoice::Skip, InstanceFlags::empty());
            let part = Arc::clone(&self.part);
            GlDevice::open(part, String::new(), None, labels, self.context, request).unwrap()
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

    fn counts(device: &GlDevice) -> [usize; 2] {
        let TextureCounts { live, pending } = device.texture_counts();
        [live, pending]
    }

    fn lost(device: &GlDevice) -> ContractError {
        ContractError::DeviceLost {
            generation: device.generation(),
        }
    }

    // GL-195・GL-198
    #[test]
    fn a_texture_is_allocated_counted_and_deleted_once() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
        let fixture = Fixture::new(ES30, 1, simulation, &[0, 0]);
        let device = fixture.open();
        let counters = device.internal_counters();
        let desc = descriptor([8, 4, 2], SAMPLED, (3, 1));
        let (handle, calls) = fixture.during(|| device.create_texture(&desc).unwrap());
        assert_calls(
            &calls,
            &[
                MARK,
                READ_ERROR,
                Row::passes(GEN_TEXTURES, ""),
                Row::passes(Call::Gl(GlCall::BindTexture), "0x8C1A 71"),
                Row::passes(Call::Gl(GlCall::TexStorage3D), "0x8C1A 3 0x8058 8x4x2"),
                Row::passes(Call::Gl(GlCall::BindTexture), "0x8C1A 0"),
                READ_ERROR,
            ],
        );
        assert_eq!(
            (handle.size(), handle.mip_level_count(), handle.format()),
            (desc.size, 3, desc.format)
        );
        assert_eq!(counts(&device), [1, 0]);
        // 公開の計数器は、バッファだけを数える。
        assert_eq!(device.internal_counters(), counters);

        let ((), calls) = fixture.during(|| device.destroy_texture(&handle));
        assert_calls(&calls, &[MARK, DELETE_TEXTURE]);
        assert_eq!(counts(&device), [0, 0]);
        let ((), calls) = fixture.during(|| device.destroy_texture(&handle));
        assert_calls(&calls, &[]);
        fixture.assert_all_used();
    }

    // GL-194・GL-198
    #[test]
    fn a_renderbuffer_is_allocated_and_deleted_once() {
        for (samples, call, args) in [
            (1, GlCall::RenderbufferStorage, "0x8D41 0x8058 8x4"),
            (
                4,
                GlCall::RenderbufferStorageMultisample,
                "0x8D41 4 0x8058 8x4",
            ),
        ] {
            let simulation = Simulation::new().answering(GEN_RENDERBUFFERS, &[72]);
            let fixture = Fixture::new(ES30, 1, simulation, &[0, 0]);
            let device = fixture.open();
            let desc = descriptor([8, 4, 1], ATTACHMENT, (1, samples));
            let (handle, calls) = fixture.during(|| device.create_texture(&desc).unwrap());
            assert_calls(
                &calls,
                &[
                    MARK,
                    READ_ERROR,
                    Row::passes(GEN_RENDERBUFFERS, ""),
                    Row::passes(Call::Gl(GlCall::BindRenderbuffer), "0x8D41 72"),
                    Row::passes(Call::Gl(call), args),
                    Row::passes(Call::Gl(GlCall::BindRenderbuffer), "0x8D41 0"),
                    READ_ERROR,
                ],
            );
            let ((), calls) = fixture.during(|| device.destroy_texture(&handle));
            let deleted = Row::passes(Call::Gl(GlCall::DeleteRenderbuffers), "72");
            assert_calls(&calls, &[MARK, deleted]);
            fixture.assert_all_used();
        }
    }

    // GL-195・GL-197
    #[test]
    fn an_old_context_allocates_each_face_of_each_level_after_the_filters() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
        let fixture = Fixture::new(GL33, 1, simulation, &[0, 0]);
        let device = fixture.open();
        let mut desc = descriptor([2, 2, 6], SAMPLED, (2, 1));
        desc.format = TextureFormat::R32Uint;
        let (result, calls) = fixture.during(|| device.create_texture(&desc));
        result.unwrap();
        let images: Vec<String> = [(0, "2x2"), (1, "1x1")]
            .into_iter()
            .flat_map(|(level, size)| {
                (0x8515..0x851B)
                    .map(move |face| format!("{face:#06X} {level} 0x8236 {size} 0x8D94 0x1405"))
            })
            .collect();
        let parameter = Call::Gl(GlCall::TexParameteri);
        let mut expected = vec![
            MARK,
            READ_ERROR,
            Row::passes(GEN_TEXTURES, ""),
            Row::passes(Call::Gl(GlCall::BindTexture), "0x8513 71"),
            Row::passes(parameter, "0x8513 0x2801=0x2600"),
            Row::passes(parameter, "0x8513 0x2800=0x2600"),
        ];
        expected.extend(
            images
                .iter()
                .map(|args| Row::passes(Call::Gl(GlCall::TexImage2D), args)),
        );
        expected.extend([
            Row::passes(Call::Gl(GlCall::BindTexture), "0x8513 0"),
            READ_ERROR,
        ]);
        assert_calls(&calls, &expected);
    }

    // GL-196
    #[test]
    fn a_multisampled_texture_uses_the_function_of_the_version() {
        let desc = descriptor([8, 4, 1], SAMPLED | ATTACHMENT, (1, 4));
        for (context, call) in [
            (GL33, GlCall::TexImage2DMultisample),
            (GL43, GlCall::TexStorage2DMultisample),
        ] {
            let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
            let fixture = Fixture::new(context, 1, simulation, &[0, 0]);
            let device = fixture.open();
            let (result, calls) = fixture.during(|| device.create_texture(&desc));
            result.unwrap();
            let expected = Row::passes(Call::Gl(call), "0x9100 4 0x8058 8x4 fixed=1");
            assert_calls(&calls[4..5], &[expected]);
        }
    }

    // GL-196・GL-328
    #[test]
    fn a_texture_that_cannot_be_planned_calls_no_gl_function() {
        let fixture = Fixture::new(ES30, 1, Simulation::new(), &[]);
        let device = fixture.open();
        let multisampled = descriptor([8, 4, 1], SAMPLED | ATTACHMENT, (1, 4));
        let two_planes = |format| {
            let mut desc = plain();
            desc.format = format;
            desc
        };
        for (desc, feature) in [
            (multisampled, TEXTURE_MULTISAMPLE),
            (
                two_planes(TextureFormat::NV12),
                TextureFormat::NV12.required_feature().unwrap(),
            ),
            (
                two_planes(TextureFormat::P010),
                TextureFormat::P010.required_feature().unwrap(),
            ),
        ] {
            let (result, calls) = fixture.during(|| device.create_texture(&desc));
            assert_eq!(result.err(), Some(insufficient(feature)));
            assert_calls(&calls, &[]);
        }
        assert_eq!(counts(&device), [0, 0]);
        assert_eq!(device.check_not_lost(), Ok(()));
    }

    #[test]
    fn the_extensions_are_read_only_where_the_version_does_not_decide() {
        let es = |minor| ContextVersion::Es((3, minor));
        for (context, extensions, reads, cube_arrays) in [
            (es(0), &["GL_EXT_texture_cube_map_array"][..], false, false),
            (es(1), &["GL_EXT_texture_cube_map_array"], true, true),
            (es(1), &["GL_A"], true, false),
            (es(2), &[], false, true),
            (GL33, &[], false, false),
        ] {
            let values = GlValues {
                extensions,
                ..SAMPLE.gl
            };
            let simulation = Simulation::new();
            struct Nothing;
            impl super::super::super::gl::HoldsCurrent for Nothing {}
            let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
            assert_eq!(read_support(&gl, context).cube_arrays, cube_arrays);
            assert_eq!(!simulation.log().is_empty(), reads, "{context:?}");
        }
        let simulation = Simulation::new();
        struct Nothing;
        impl super::super::super::gl::HoldsCurrent for Nothing {}
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let support = read_support(&gl, GL43);
        assert!(support.storage);
        assert_eq!(support.multisample, Some(Multisample::Storage));
    }

    // GL-329
    #[test]
    fn a_later_error_deletes_the_texture_and_is_named() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71, 71]);
        let errors = [0, 0x0502, 0x0501, 0, 0, 0];
        let fixture = Fixture::new(ES30, 1, simulation, &errors);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| device.create_texture(&plain()));
        assert_eq!(
            result.err(),
            Some(ContractError::BackendFailure {
                op: "create_texture",
                backend: BACKEND,
                detail: "GL_INVALID_OPERATION, GL_INVALID_VALUE".to_owned(),
            })
        );
        assert_calls(&calls[calls.len() - 1..], &[DELETE_TEXTURE]);
        assert_eq!(counts(&device), [0, 0]);
        // device は使い続けられる。
        assert!(device.create_texture(&plain()).is_ok());
        fixture.assert_all_used();
    }

    // GL-329
    #[test]
    fn running_out_of_memory_loses_every_device_of_the_context() {
        for (name, errors, deleted) in [
            // 名前を作れない。エラーが読めなくても、メモリ不足とみなす。
            (0, &[0, 0][..], false),
            (0, &[0, 0x0505, 0], false),
            // 確保の前と後。
            (71, &[0x0505, 0], false),
            (71, &[0, 0x0505, 0], true),
        ] {
            let mut simulation = Simulation::new();
            if errors[0] == 0 {
                simulation = simulation.answering(GEN_TEXTURES, &[name]);
            }
            let fixture = Fixture::new(ES30, 2, simulation, errors);
            let [device, other] = [fixture.open(), fixture.open()];
            let (result, calls) = fixture.during(|| device.create_texture(&plain()));
            assert_eq!(result.err(), Some(lost(&device)), "{name} {errors:?}");
            let deletions = calls
                .iter()
                .filter(|logged| logged.call == Call::Gl(GlCall::DeleteTextures));
            assert_eq!(deletions.count(), usize::from(deleted));
            assert_eq!(counts(&device), [0, 0]);

            // 同じ context の別の device は、次の確保で使えなくなる。
            assert_eq!(other.check_not_lost(), Ok(()));
            let (result, calls) = fixture.during(|| other.create_texture(&plain()));
            assert_eq!(result.err(), Some(lost(&other)));
            assert_calls(&calls, &[MARK]);
            fixture.assert_all_used();
        }
    }

    // GL-329
    #[test]
    fn an_earlier_error_is_kept_and_does_not_fail_the_creation() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
        let fixture = Fixture::new(ES30, 1, simulation, &[0x0502, 0, 0]);
        let device = fixture.open();
        assert!(device.create_texture(&plain()).is_ok());
        assert_eq!(fixture.part.context.take_kept_errors(), [0x0502]);
        fixture.assert_all_used();
    }

    #[test]
    fn a_handle_the_device_does_not_hold_destroys_nothing() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
        let fixture = Fixture::new(ES30, 2, simulation, &[0, 0]);
        let [device, other] = [fixture.open(), fixture.open()];
        let handle = device.create_texture(&plain()).unwrap();
        let id = handle.__backend_id();
        let desc = plain();
        let stale =
            TextureHandle::__backend_new(handle.__backend_generation() + 9, id, device.id, &desc);
        let foreign =
            TextureHandle::__backend_new(handle.__backend_generation(), id, other.id, &desc);
        let ((), calls) = fixture.during(|| {
            device.destroy_texture(&stale);
            device.destroy_texture(&foreign);
            other.destroy_texture(&handle);
        });
        assert_calls(&calls, &[]);
        assert_eq!(counts(&device), [1, 0]);
    }

    #[test]
    fn without_the_turn_a_texture_waits_for_the_next_allocation() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71, 73]);
        let fixture = Fixture::new(ES30, 1, simulation, &[0; 4]);
        let device = fixture.open();
        let handle = device.create_texture(&plain()).unwrap();
        let turn = fixture.part.context.enter().unwrap();
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| {
                device.destroy_texture(&handle);
                device.create_texture(&plain()).map(|_| ())
            });
            assert_eq!(waiting.join().unwrap(), Err(ContractError::Timeout));
        });
        drop(turn);
        assert_eq!(counts(&device), [0, 1]);
        let (result, calls) = fixture.during(|| device.create_texture(&plain()));
        result.unwrap();
        assert_calls(&calls[..2], &[MARK, DELETE_TEXTURE]);
        assert_eq!(counts(&device), [1, 0]);
    }

    // GL-198
    #[test]
    fn dropping_the_device_deletes_every_texture_that_is_left() {
        let simulation = Simulation::new()
            .answering(GEN_TEXTURES, &[71])
            .answering(GEN_RENDERBUFFERS, &[72]);
        let fixture = Fixture::new(ES30, 1, simulation, &[0; 4]);
        let device = fixture.open();
        device.create_texture(&plain()).unwrap();
        let attachment = descriptor([8, 4, 1], ATTACHMENT, (1, 1));
        device.create_texture(&attachment).unwrap();
        let ((), calls) = fixture.during(|| drop(device));
        let deleted = Row::passes(Call::Gl(GlCall::DeleteRenderbuffers), "72");
        assert_calls(&calls[..3], &[MARK, DELETE_TEXTURE, deleted]);
    }

    #[test]
    fn a_lost_device_creates_nothing_and_still_deletes() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71, 0]).failing(
            GET_ERROR,
            When::Nth(5),
            0x0507,
        );
        let fixture = Fixture::new(ES30, 1, simulation, &[0; 4]);
        let device = fixture.open();
        let handle = device.create_texture(&plain()).unwrap();
        let old = device.generation();
        // 2 回目は名前を作れず、読んだエラーが context のロスト。
        assert_eq!(device.create_texture(&plain()).err(), Some(lost(&device)));
        assert_ne!(device.generation(), old);
        assert!(!fixture.part.context.is_out_of_memory());
        let (result, calls) = fixture.during(|| device.create_texture(&plain()));
        assert_eq!(result.err(), Some(lost(&device)));
        assert_calls(&calls, &[]);
        let ((), calls) = fixture.during(|| device.destroy_texture(&handle));
        assert_calls(&calls, &[MARK, DELETE_TEXTURE]);
        fixture.assert_all_used();
    }

    #[test]
    fn the_extensions_are_read_while_opening_and_not_again() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
        let fixture = Fixture::new(ContextVersion::Es((3, 1)), 1, simulation, &[0, 0]);
        let read = |calls: &[Logged]| {
            calls
                .iter()
                .any(|logged| logged.call == Call::Gl(GlCall::GetIntegerv))
        };
        let (device, calls) = fixture.during(|| fixture.open());
        assert!(read(&calls));
        let (result, calls) = fixture.during(|| device.create_texture(&plain()));
        result.unwrap();
        assert!(!read(&calls));
    }

    // GL-212・GL-198
    #[test]
    fn the_default_framebuffer_is_an_empty_texture_that_gl_never_deletes() {
        let fixture = Fixture::new(ES30, 1, Simulation::new(), &[]);
        let device = fixture.open();
        let format = TextureFormat::Bgra8Unorm;
        let (handle, calls) = fixture.during(|| device.create_default_framebuffer(format).unwrap());
        assert_calls(&calls, &[]);
        assert_eq!((handle.width(), handle.height()), (0, 0));
        assert_eq!(handle.depth_or_array_layers(), 1);
        assert_eq!((handle.mip_level_count(), handle.sample_count()), (1, 1));
        assert_eq!(
            (handle.format(), handle.usage(), handle.dimension()),
            (format, ATTACHMENT, TextureDimension::D2)
        );
        assert_eq!(counts(&device), [1, 0]);

        let ((), calls) = fixture.during(|| device.destroy_texture(&handle));
        assert_calls(&calls, &[MARK]);
        assert_eq!(counts(&device), [0, 0]);

        // 残したまま device を落としても、消すのは device の物だけ。
        device.create_default_framebuffer(format).unwrap();
        let ((), calls) = fixture.during(|| drop(device));
        let deleted: Vec<&str> = calls.iter().map(|logged| logged.call.function()).collect();
        assert_eq!(
            deleted[1..],
            [
                "glDeleteFramebuffers",
                "glDeleteFramebuffers",
                "glDeleteBuffers",
                "glDeleteVertexArrays"
            ]
        );
    }

    #[test]
    fn a_lost_device_has_no_default_framebuffer() {
        let fixture = Fixture::new(ES30, 1, Simulation::new(), &[]);
        let device = fixture.open();
        let error = device.lose();
        let format = TextureFormat::Rgba8Unorm;
        assert_eq!(device.create_default_framebuffer(format).err(), Some(error));
    }

    #[test]
    fn the_device_offers_no_texture_operations() {
        let fixture = Fixture::new(ES30, 1, Simulation::new(), &[]);
        assert!(fixture.open().textures().is_none());
    }

    use fandhe_silicon_core::query_set::{QuerySetDescriptor, QueryType};

    const LIMIT_QUERY: Row<'_> = Row::passes(Call::Gl(GlCall::GetIntegerv), "0x82E8");
    const LABEL: Call = Call::Gl(GlCall::ObjectLabel);

    /// 名前の長さの上限を `limit` と答える context に、名前を送る device を開く。
    fn labelled(limit: i32, simulation: Simulation, errors: &[u64]) -> (Fixture, GlDevice) {
        let integers = vec![(IntegerName::MAX_LABEL_LENGTH, limit)].leak();
        let values = GlValues {
            integers,
            ..SAMPLE.gl
        };
        let fixture = Fixture::valued(values, ES30, 1, simulation, errors);
        let mut device = fixture.open();
        device.labels = Labels::new(DebugChoice::Use, InstanceFlags::empty());
        (fixture, device)
    }

    fn named<'a>(label: &'a str, mut desc: TextureDescriptor<'a>) -> TextureDescriptor<'a> {
        desc.label = Some(label);
        desc
    }

    // GL-71
    #[test]
    fn a_label_is_attached_after_the_storage_is_allocated() {
        let renderbuffer = descriptor([8, 4, 1], ATTACHMENT, (1, 1));
        for (generated, desc, args) in [
            (GEN_TEXTURES, plain(), "0x1702 71 \"name\""),
            (GEN_RENDERBUFFERS, renderbuffer, "0x8D41 71 \"name\""),
        ] {
            let simulation = Simulation::new().answering(generated, &[71]);
            let (fixture, device) = labelled(8, simulation, &[0, 0, 0]);
            let (result, calls) = fixture.during(|| device.create_texture(&named("name", desc)));
            result.unwrap();
            let tail = [LIMIT_QUERY, Row::passes(LABEL, args), READ_ERROR];
            assert_calls(&calls[calls.len() - 3..], &tail);
            // 名前は、確保の後のエラーを読み切ってから付ける。
            assert_calls(&calls[calls.len() - 4..calls.len() - 3], &[READ_ERROR]);
            assert_eq!(device.internal_counters().naming_failures(), 0);
            fixture.assert_all_used();
        }
    }

    // GL-71
    #[test]
    fn without_the_gate_or_a_name_no_label_call_is_made() {
        for (send, label) in [(false, Some("name")), (true, None)] {
            let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
            let fixture = Fixture::new(ES30, 1, simulation, &[0, 0]);
            let mut device = fixture.open();
            if send {
                device.labels = Labels::new(DebugChoice::Use, InstanceFlags::empty());
            }
            let mut desc = plain();
            desc.label = label;
            let (result, calls) = fixture.during(|| device.create_texture(&desc));
            result.unwrap();
            assert_eq!(calls.len(), 7, "{send} {label:?}");
            fixture.assert_all_used();
        }
    }

    // GL-71
    #[test]
    fn a_label_of_the_limit_or_longer_is_counted_and_not_sent() {
        // 長さはバイトで数える。「名名名」は 9 バイト。
        for (limit, label, sent) in [
            (8, "1234567", true),
            (8, "12345678", false),
            (8, "名名名", false),
            (0, "", false),
        ] {
            let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
            let (fixture, device) = labelled(limit, simulation, &[0, 0, 0]);
            let (result, calls) = fixture.during(|| device.create_texture(&named(label, plain())));
            result.unwrap();
            assert_eq!(calls.iter().any(|call| call.call == LABEL), sent, "{label}");
            let failures = device.internal_counters().naming_failures();
            assert_eq!(failures, u64::from(!sent), "{label}");
            assert_eq!(counts(&device), [1, 0]);
            fixture.assert_all_used();
        }
    }

    // GL-71
    #[test]
    fn an_error_of_the_label_call_is_counted_and_keeps_the_texture() {
        let simulation = Simulation::new().answering(GEN_TEXTURES, &[71, 71]);
        let invalid = u64::from(GL_INVALID_VALUE);
        let (fixture, device) = labelled(8, simulation, &[0, 0, invalid, 0, 0, 0, 0]);
        device.create_texture(&named("name", plain())).unwrap();
        assert_eq!(device.internal_counters().naming_failures(), 1);
        // 読んだエラーは、次の作成にも投入にも持ち越さない。
        device.create_texture(&named("name", plain())).unwrap();
        assert_eq!(device.internal_counters().naming_failures(), 1);
        assert_eq!(device.part.context.take_kept_errors(), [0_u32; 0]);
        fixture.assert_all_used();
    }

    // GL-71・GL-329
    #[test]
    fn a_fatal_error_after_the_label_call_deletes_the_texture_and_loses_the_device() {
        for code in [GL_OUT_OF_MEMORY, GL_CONTEXT_LOST] {
            let simulation = Simulation::new().answering(GEN_TEXTURES, &[71]);
            let (fixture, device) = labelled(8, simulation, &[0, 0, u64::from(code), 0]);
            let (result, calls) = fixture.during(|| device.create_texture(&named("name", plain())));
            assert_eq!(result.err(), Some(lost(&device)), "{code:#06X}");
            assert_calls(&calls[calls.len() - 1..], &[DELETE_TEXTURE]);
            assert_eq!(counts(&device), [0, 0]);
            let out_of_memory = device.part.context.is_out_of_memory();
            assert_eq!(out_of_memory, code == GL_OUT_OF_MEMORY);
            fixture.assert_all_used();
        }
    }

    // GL-71
    #[test]
    fn a_nul_byte_in_a_label_is_refused_before_any_gl_call() {
        let fixture = Fixture::new(ES30, 1, Simulation::new(), &[]);
        let device = fixture.open();
        let (result, calls) = fixture.during(|| device.create_texture(&named("a\0b", plain())));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_calls(&calls, &[]);
        let mut desc = QuerySetDescriptor::new(QueryType::Occlusion, 1);
        desc.label = Some("a\0b");
        let (result, calls) = fixture.during(|| device.create_query_set(&desc));
        assert!(matches!(result, Err(ContractError::InvalidArgument(_))));
        assert_calls(&calls, &[]);
        fixture.assert_all_used();
    }
}
