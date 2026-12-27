//! GL の背後実装の、EGL と WGL の両方の側で使う子モジュール。
//!
//! GL の関数の表（`Functions`）と、GL を呼べる間だけ在る印（`Current`）を持つ。GL の関数は `Current` を通してだけ呼べる。
//! 印は、context を current にした側（`egl`・`wgl`）が `unsafe` で作る。

#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

use std::ffi::{CStr, CString, c_char, c_void};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicPtr, Ordering};

use super::buffer::{Allocation, Target};
#[cfg(test)]
use super::simulation::{Call, GlCall, Simulation};
#[cfg(test)]
use super::values::GlValues;

/// `glGetString`。
type GetString = unsafe extern "system" fn(name: u32) -> *const u8;
/// `glGetStringi`。
type GetStringi = unsafe extern "system" fn(name: u32, index: u32) -> *const u8;
/// `glGetIntegerv`。
type GetIntegerv = unsafe extern "system" fn(name: u32, data: *mut i32);
/// `glGetError`。
type GetError = unsafe extern "system" fn() -> u32;
/// `glPixelStorei`。
type PixelStorei = unsafe extern "system" fn(name: u32, value: i32);
/// `glGenVertexArrays`・`glGenBuffers`・`glGenFramebuffers`。
type GenNames = unsafe extern "system" fn(count: i32, names: *mut u32);
/// `glDeleteVertexArrays`・`glDeleteBuffers`・`glDeleteFramebuffers`。
type DeleteNames = unsafe extern "system" fn(count: i32, names: *const u32);
/// `glBindVertexArray`。
type BindVertexArray = unsafe extern "system" fn(name: u32);
/// `glBindBuffer`。
type BindBuffer = unsafe extern "system" fn(target: u32, name: u32);
/// `glBufferData`。
type BufferData =
    unsafe extern "system" fn(target: u32, size: isize, data: *const c_void, usage: u32);
/// `glBufferStorage`・`glBufferStorageEXT`。
type BufferStorage =
    unsafe extern "system" fn(target: u32, size: isize, data: *const c_void, flags: u32);
/// `glCopyBufferSubData`。
type CopyBufferSubData = unsafe extern "system" fn(
    read_target: u32,
    write_target: u32,
    read_offset: isize,
    write_offset: isize,
    size: isize,
);
/// `glCreateShader`。
type CreateShader = unsafe extern "system" fn(stage: u32) -> u32;
/// `glCreateProgram`。
type CreateProgram = unsafe extern "system" fn() -> u32;
/// `glShaderSource`。
type ShaderSource = unsafe extern "system" fn(
    shader: u32,
    count: i32,
    texts: *const *const c_char,
    lengths: *const i32,
);
/// `glAttachShader`。
type AttachShader = unsafe extern "system" fn(program: u32, shader: u32);
/// `glCompileShader`・`glLinkProgram`・`glDeleteShader`・`glDeleteProgram`。
type ByName = unsafe extern "system" fn(name: u32);
/// `glGetShaderiv`・`glGetProgramiv`。
type GetStatus = unsafe extern "system" fn(name: u32, status: u32, value: *mut i32);
/// `glFenceSync`。
type FenceSync = unsafe extern "system" fn(condition: u32, flags: u32) -> *mut c_void;
/// `glGetSynciv`。
type GetSynciv = unsafe extern "system" fn(
    sync: *mut c_void,
    name: u32,
    capacity: i32,
    length: *mut i32,
    values: *mut i32,
);
/// `glDeleteSync`。
type DeleteSync = unsafe extern "system" fn(sync: *mut c_void);

const GL_EXTENSIONS: u32 = 0x1F03;
const GL_STATIC_DRAW: u32 = 0x88E4;

/// 文字列の問い合わせの名前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum StringName {
    /// `GL_VENDOR`。
    Vendor = 0x1F00,
    /// `GL_RENDERER`。
    Renderer = 0x1F01,
    /// `GL_VERSION`。
    Version = 0x1F02,
    /// `GL_SHADING_LANGUAGE_VERSION`。
    ShadingLanguageVersion = 0x8B8C,
}

/// 整数の問い合わせの名前。値を 1 つだけ書く名前に限る（2 つ以上書く名前を足すと、`Current::integer` が範囲の外へ書かせる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IntegerName(u32);

impl IntegerName {
    /// `GL_MAX_TEXTURE_SIZE`。
    pub(super) const MAX_TEXTURE_SIZE: Self = Self(0x0D33);
    /// `GL_NUM_EXTENSIONS`。
    pub(super) const NUM_EXTENSIONS: Self = Self(0x821D);
    /// `GL_CONTEXT_PROFILE_MASK`。GL 3.2 以上のデスクトップの context にだけ在る。
    pub(super) const CONTEXT_PROFILE_MASK: Self = Self(0x9126);
    /// `GL_MAX_SHADER_STORAGE_BLOCK_SIZE`。
    pub(super) const MAX_SHADER_STORAGE_BLOCK_SIZE: Self = Self(0x90DE);
}

/// 画素の行をそろえるバイト数の名前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum PixelAlignment {
    /// `GL_UNPACK_ALIGNMENT`。
    Unpack = 0x0CF5,
    /// `GL_PACK_ALIGNMENT`。
    Pack = 0x0D05,
}

/// 名前で指す GL の物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ObjectKind {
    VertexArray,
    Buffer,
    Framebuffer,
}

/// 作った vertex array object の名前。複製できず、消す呼び出しが値で受けるので、2 回は消せない。
///
/// 作った context の印にだけ渡す。落としても物は消えない。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct VertexArray(NonZeroU32);

/// 作ったバッファの名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Buffer(NonZeroU32);

/// context が持たない GL の関数を要した。GL は呼んでいない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MissingFunction;

/// `glBufferData` で入れる中身。
enum Contents<'a> {
    /// この写し。
    Copied(&'a [u8]),
    /// 決めない。中は大きさ。
    Undefined(i32),
}

/// 作った framebuffer の名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Framebuffer(NonZeroU32);

/// シェーダーの段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum ShaderStage {
    /// `GL_VERTEX_SHADER`。
    Vertex = 0x8B31,
    /// `GL_FRAGMENT_SHADER`。
    Fragment = 0x8B30,
}

/// 作ったシェーダーの名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Shader(NonZeroU32);

/// 作ったプログラムの名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Program(NonZeroU32);

const GL_SYNC_GPU_COMMANDS_COMPLETE: u32 = 0x9117;
const GL_SYNC_STATUS: u32 = 0x9114;
const GL_SIGNALED: i32 = 0x9119;

/// 作った sync object の名前。null は持てず、扱いは `VertexArray` と同じ。
///
/// GL の sync の名前はポインタの形をしている。Rust の側では先を読み書きせず、値も変えない。
/// ドライバーが先を読みうるので、作った context の印にだけ渡す。ほかの context の印に渡すことは、型では防がない。
/// `AtomicPtr` で持つのは、fence を持つ device をほかのスレッドへ渡せるようにするため。番地を出力に出さないよう、`Debug` は持たない。
pub(super) struct SyncObject(AtomicPtr<c_void>);

impl SyncObject {
    /// GL に渡す名前。
    fn name(&self) -> *mut c_void {
        // 作った後は変わらないので、順序は要らない。
        self.0.load(Ordering::Relaxed)
    }
}

/// 名前 1 つだけを渡す、シェーダーとプログラムの呼び出し。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NamedCall {
    CompileShader,
    LinkProgram,
    DeleteShader,
    DeleteProgram,
}

/// 成否の問い合わせ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Status {
    /// シェーダーの `GL_COMPILE_STATUS`。
    Compile = 0x8B81,
    /// プログラムの `GL_LINK_STATUS`。
    Link = 0x8B82,
}

/// 番号を 16 進の 4 桁で書く。
impl std::fmt::Display for IntegerName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#06X}", self.0)
    }
}

/// ドライバーが返した関数ポインタの組。名前は GL の関数と同じ。
#[derive(Debug, Clone, Copy)]
pub(super) struct FunctionPointers {
    /// `glGetString`。
    pub(super) get_string: GetString,
    /// `glGetStringi`。
    pub(super) get_stringi: GetStringi,
    /// `glGetIntegerv`。
    pub(super) get_integerv: GetIntegerv,
    /// `glGetError`。
    pub(super) get_error: GetError,
    /// `glPixelStorei`。
    pub(super) pixel_storei: PixelStorei,
    /// `glGenVertexArrays`。
    pub(super) gen_vertex_arrays: GenNames,
    /// `glBindVertexArray`。
    pub(super) bind_vertex_array: BindVertexArray,
    /// `glDeleteVertexArrays`。
    pub(super) delete_vertex_arrays: DeleteNames,
    /// `glGenBuffers`。
    pub(super) gen_buffers: GenNames,
    /// `glBindBuffer`。
    pub(super) bind_buffer: BindBuffer,
    /// `glBufferData`。
    pub(super) buffer_data: BufferData,
    /// `glBufferStorage` か `glBufferStorageEXT`。拡張が無い context では `None`。
    pub(super) buffer_storage: Option<BufferStorage>,
    /// `glCopyBufferSubData`。
    pub(super) copy_buffer_sub_data: CopyBufferSubData,
    /// `glDeleteBuffers`。
    pub(super) delete_buffers: DeleteNames,
    /// `glGenFramebuffers`。
    pub(super) gen_framebuffers: GenNames,
    /// `glDeleteFramebuffers`。
    pub(super) delete_framebuffers: DeleteNames,
    /// `glCreateShader`。
    pub(super) create_shader: CreateShader,
    /// `glShaderSource`。
    pub(super) shader_source: ShaderSource,
    /// `glCompileShader`。
    pub(super) compile_shader: ByName,
    /// `glGetShaderiv`。
    pub(super) get_shaderiv: GetStatus,
    /// `glDeleteShader`。
    pub(super) delete_shader: ByName,
    /// `glCreateProgram`。
    pub(super) create_program: CreateProgram,
    /// `glAttachShader`。
    pub(super) attach_shader: AttachShader,
    /// `glLinkProgram`。
    pub(super) link_program: ByName,
    /// `glGetProgramiv`。
    pub(super) get_programiv: GetStatus,
    /// `glDeleteProgram`。
    pub(super) delete_program: ByName,
    /// `glFenceSync`。GL 3.2 または GLES 3.0 以上に在る。
    pub(super) fence_sync: FenceSync,
    /// `glGetSynciv`。在る版は `glFenceSync` と同じ。
    pub(super) get_synciv: GetSynciv,
    /// `glDeleteSync`。在る版は `glFenceSync` と同じ。
    pub(super) delete_sync: DeleteSync,
}

impl FunctionPointers {
    /// `kind` の物の名前を作る関数と、消す関数。
    fn names(&self, kind: ObjectKind) -> (GenNames, DeleteNames) {
        match kind {
            ObjectKind::VertexArray => (self.gen_vertex_arrays, self.delete_vertex_arrays),
            ObjectKind::Buffer => (self.gen_buffers, self.delete_buffers),
            ObjectKind::Framebuffer => (self.gen_framebuffers, self.delete_framebuffers),
        }
    }

    /// `call` の関数。
    fn named(&self, call: NamedCall) -> ByName {
        match call {
            NamedCall::CompileShader => self.compile_shader,
            NamedCall::LinkProgram => self.link_program,
            NamedCall::DeleteShader => self.delete_shader,
            NamedCall::DeleteProgram => self.delete_program,
        }
    }

    /// `status` を答える関数。
    fn status(&self, status: Status) -> GetStatus {
        match status {
            Status::Compile => self.get_shaderiv,
            Status::Link => self.get_programiv,
        }
    }
}

/// 呼べることが保証された GL の関数の表。呼ぶには `Current` が要る。
#[derive(Debug)]
pub(super) struct Functions(FunctionPointers);

impl Functions {
    /// 関数ポインタの組から表を作る。
    ///
    /// # Safety
    ///
    /// どのポインタも、欄の名前の GL の関数（GL 3.1 または GLES 3.0 以上。`fence_sync`・`get_synciv`・`delete_sync` は
    /// GL 3.2 または GLES 3.0 以上。`buffer_storage` は拡張の関数）を指し、この値が在る間は読み込まれたままであること。
    pub(super) unsafe fn new(pointers: FunctionPointers) -> Self {
        Self(pointers)
    }
}

/// context を current に保つ値。drop で、context を current から外し、その後で排他を放す。
pub(super) trait HoldsCurrent {}

/// 呼び出しの行き先。
enum Calls<'c> {
    /// ドライバーの関数。
    Driver(&'c Functions),
    /// 模擬。関数ポインタを持たない。
    #[cfg(test)]
    Simulated {
        simulation: &'c Simulation,
        values: &'c GlValues,
    },
}

/// このスレッドで context が current であることの印。在る間だけ GL を呼べる。
///
/// 中の `HoldsCurrent` が `Send` でも `Sync` でもないので、印もほかのスレッドへ渡せない。
pub(super) struct Current<'c> {
    calls: Calls<'c>,
    _held: Box<dyn HoldsCurrent + 'c>,
}

impl<'c> Current<'c> {
    /// 印を作る。context を current にした側が、その直後に呼ぶ。
    ///
    /// # Safety
    ///
    /// - `functions` の関数を返した context が、このスレッドで current であること。
    /// - `held` が在る間、その context はこのスレッドで current のままで、ほかのスレッドでは current にならないこと。
    pub(super) unsafe fn new(functions: &'c Functions, held: Box<dyn HoldsCurrent + 'c>) -> Self {
        Self {
            calls: Calls::Driver(functions),
            _held: held,
        }
    }

    /// 模擬の印を作る。表の値を返し、ドライバーの関数には届かない。
    #[cfg(test)]
    pub(super) fn simulated(
        simulation: &'c Simulation,
        values: &'c GlValues,
        held: Box<dyn HoldsCurrent + 'c>,
    ) -> Self {
        Self {
            calls: Calls::Simulated { simulation, values },
            _held: held,
        }
    }

    /// 文字列を読む。ドライバーが null を返したときは `None`。UTF-8 でない並びは置き換える。
    pub(super) fn string(&self, name: StringName) -> Option<String> {
        self.raw_string(name).map(replaced)
    }

    /// 文字列を、ドライバーが返したバイトのまま読む。null は `None`。
    pub(super) fn raw_string(&self, name: StringName) -> Option<CString> {
        match &self.calls {
            Calls::Driver(functions) => {
                // SAFETY: context は current（`Current::new` の条件）。`name` は GL 3.0 と GLES 3.0 の `glGetString` が受ける値。
                let text = unsafe { (functions.0.get_string)(name as u32) };
                // SAFETY: `text` は `glGetString` が返した値で、null か、context が在る間は変わらない NUL 終端の文字列。
                unsafe { copy_text(text) }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, values } => simulation
                .call_with(Call::Gl(GlCall::GetString), format!("{name:?}"), || {
                    let text = values.string(name)?;
                    Some(CString::new(text).expect("simulated text has no NUL"))
                })
                .unwrap_or(None),
        }
    }

    /// 整数を 1 つ読む。ドライバーが値を書かなかったときは 0。
    pub(super) fn integer(&self, name: IntegerName) -> i32 {
        match &self.calls {
            Calls::Driver(functions) => {
                let mut value = 0;
                // SAFETY: context は current（`Current::new` の条件）。`IntegerName` は値を 1 つだけ書く名前に限られ、
                // `value` は呼び出しの間だけ書かれる 1 つの `i32`。
                unsafe { (functions.0.get_integerv)(name.0, &raw mut value) };
                value
            }
            #[cfg(test)]
            Calls::Simulated { simulation, values } => simulation
                .call_with(Call::Gl(GlCall::GetIntegerv), name.to_string(), || {
                    values.integer(name)
                })
                .unwrap_or(0),
        }
    }

    /// 拡張の名前を、ドライバーの順で全部読む。1 つでも null なら `None`。
    pub(super) fn extensions(&self) -> Option<Vec<String>> {
        let count = u32::try_from(self.integer(IntegerName::NUM_EXTENSIONS)).ok()?;
        (0..count).map(|index| self.extension(index)).collect()
    }

    /// `index` 番目の拡張の名前。
    fn extension(&self, index: u32) -> Option<String> {
        match &self.calls {
            Calls::Driver(functions) => {
                // SAFETY: context は current（`Current::new` の条件）。`GL_EXTENSIONS` は `glGetStringi` が受ける名前で、
                // 範囲の外の `index` には null が返る。
                let text = unsafe { (functions.0.get_stringi)(GL_EXTENSIONS, index) };
                // SAFETY: `text` は `glGetStringi` が返した値で、null か、context が在る間は変わらない NUL 終端の文字列。
                unsafe { copy_text(text) }.map(replaced)
            }
            #[cfg(test)]
            Calls::Simulated { simulation, values } => simulation
                .call_with(Call::Gl(GlCall::GetStringi), index.to_string(), || {
                    values.extension(index).map(String::from)
                })
                .unwrap_or(None),
        }
    }

    /// エラーの番号を 1 つ読む。無ければ 0（`GL_NO_ERROR`）。
    pub(super) fn error(&self) -> u32 {
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。引数は無い。
            Calls::Driver(functions) => unsafe { (functions.0.get_error)() },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => simulation
                .answer(Call::Gl(GlCall::GetError), "")
                .map_or_else(|failure| failure.code, simulated_u32),
        }
    }

    /// 画素の行を `bytes` バイトにそろえる。
    pub(super) fn set_pixel_alignment(&self, name: PixelAlignment, bytes: i32) {
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
            Calls::Driver(functions) => unsafe {
                (functions.0.pixel_storei)(name as u32, bytes);
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                simulated_call(simulation, GlCall::PixelStorei, format!("{name:?}={bytes}"));
            }
        }
    }

    /// vertex array object を作る。作れなければ `None`。
    pub(super) fn create_vertex_array(&self) -> Option<VertexArray> {
        self.create(ObjectKind::VertexArray).map(VertexArray)
    }

    /// `object` を使う vertex array object にする。
    pub(super) fn bind_vertex_array(&self, object: &VertexArray) {
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、在る物でない名前はエラーになるだけ。
            Calls::Driver(functions) => unsafe {
                (functions.0.bind_vertex_array)(object.0.get());
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                simulated_call(simulation, GlCall::BindVertexArray, object.0.to_string());
            }
        }
    }

    /// vertex array object を消す。
    pub(super) fn delete_vertex_array(&self, object: VertexArray) {
        self.delete(ObjectKind::VertexArray, object.0);
    }

    /// 中身の無いバッファを作る。作れなければ `None`。
    pub(super) fn create_buffer(&self) -> Option<Buffer> {
        self.create(ObjectKind::Buffer).map(Buffer)
    }

    /// `object` を `target` に束縛する。`None` は束縛を解く。
    pub(super) fn bind_buffer(&self, target: Target, object: Option<&Buffer>) {
        let name = object.map_or(0, |object| object.0.get());
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
            Calls::Driver(functions) => unsafe {
                (functions.0.bind_buffer)(target as u32, name);
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{:#06X} {name}", target as u32);
                simulated_call(simulation, GlCall::BindBuffer, args);
            }
        }
    }

    /// `object` を `GL_COPY_READ_BUFFER` に束縛し、`data` の写しを中身にする。確保の失敗は `error` にだけ出る。
    pub(super) fn fill_buffer(&self, object: &Buffer, data: &[u8]) {
        self.bind_buffer(Target::CopyRead, Some(object));
        self.buffer_data(Target::CopyRead, Contents::Copied(data), GL_STATIC_DRAW);
    }

    /// `glBufferStorage` の関数を持つか。模擬は、いつも持つと答える。
    pub(super) fn has_buffer_storage(&self) -> bool {
        match &self.calls {
            Calls::Driver(functions) => functions.0.buffer_storage.is_some(),
            #[cfg(test)]
            Calls::Simulated { .. } => true,
        }
    }

    /// `target` に束縛したバッファに `size` バイトを確保する。中身は決まらない。確保の失敗は `error` にだけ出る。
    ///
    /// `Allocation::Storage` を渡したのに `has_buffer_storage` が偽なら、GL を呼ばずに `Err` を返す。
    pub(super) fn allocate_buffer(
        &self,
        target: Target,
        size: i32,
        allocation: Allocation,
    ) -> Result<(), MissingFunction> {
        let flags = match allocation {
            Allocation::Storage { flags } => flags,
            Allocation::Data { usage } => {
                self.buffer_data(target, Contents::Undefined(size), usage as u32);
                return Ok(());
            }
        };
        match &self.calls {
            Calls::Driver(functions) => {
                let storage = functions.0.buffer_storage.ok_or(MissingFunction)?;
                let size = isize::try_from(size).expect("a GL size fits in isize");
                // SAFETY: context は current（`Current::new` の条件）。中身のポインタは null で、GL は読まない。
                // 受けない大きさと旗はエラーになるだけ。
                unsafe { storage(target as u32, size, std::ptr::null(), flags) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!(
                    "{:#06X} size={size} undefined flags={flags:#06X}",
                    target as u32
                );
                simulated_call(simulation, GlCall::BufferStorage, args);
            }
        }
        Ok(())
    }

    /// `target` に束縛したバッファの中身を作り直す。
    fn buffer_data(&self, target: Target, contents: Contents<'_>, usage: u32) {
        match &self.calls {
            Calls::Driver(functions) => {
                let (size, data) = match contents {
                    // スライスの長さは `isize::MAX` を超えない。
                    Contents::Copied(data) => (isize::try_from(data.len()), data.as_ptr()),
                    Contents::Undefined(size) => (isize::try_from(size), std::ptr::null()),
                };
                let size = size.expect("a slice and a GL size fit in isize");
                // SAFETY: context は current（`Current::new` の条件）。`data` は `size` バイトを読めるスライスか null で、
                // GL は呼び出しの中で写し終え、ポインタを残さない。null のときは読まない。
                unsafe { (functions.0.buffer_data)(target as u32, size, data.cast(), usage) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let contents = match contents {
                    Contents::Copied(data) => {
                        let zeros = data.iter().all(|byte| *byte == 0);
                        format!("size={} zeros={zeros}", data.len())
                    }
                    Contents::Undefined(size) => format!("size={size} undefined"),
                };
                let args = format!("{:#06X} {contents} usage={usage:#06X}", target as u32);
                simulated_call(simulation, GlCall::BufferData, args);
            }
        }
    }

    /// `GL_COPY_READ_BUFFER` に束縛したバッファの先頭から `size` バイトを、`target` に束縛したバッファの `offset` へ写す。
    ///
    /// どちらかの範囲の外なら、何も写さず `error` にだけ出る。
    pub(super) fn copy_to_buffer(&self, target: Target, offset: i32, size: i32) {
        match &self.calls {
            Calls::Driver(functions) => {
                let [offset, size] = [offset, size]
                    .map(|value| isize::try_from(value).expect("a GL size fits in isize"));
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、範囲の外はエラーになるだけ。
                unsafe {
                    (functions.0.copy_buffer_sub_data)(
                        Target::CopyRead as u32,
                        target as u32,
                        0,
                        offset,
                        size,
                    );
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!(
                    "{:#06X} -> {:#06X} offset={offset} size={size}",
                    Target::CopyRead as u32,
                    target as u32
                );
                simulated_call(simulation, GlCall::CopyBufferSubData, args);
            }
        }
    }

    /// バッファを消す。
    pub(super) fn delete_buffer(&self, object: Buffer) {
        self.delete(ObjectKind::Buffer, object.0);
    }

    /// framebuffer を作る。作れなければ `None`。
    pub(super) fn create_framebuffer(&self) -> Option<Framebuffer> {
        self.create(ObjectKind::Framebuffer).map(Framebuffer)
    }

    /// framebuffer を消す。
    pub(super) fn delete_framebuffer(&self, object: Framebuffer) {
        self.delete(ObjectKind::Framebuffer, object.0);
    }

    /// シェーダーを作る。作れなければ `None`。
    pub(super) fn create_shader(&self, stage: ShaderStage) -> Option<Shader> {
        let name = match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない段はエラーになるだけ。
            Calls::Driver(functions) => unsafe { (functions.0.create_shader)(stage as u32) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => simulation
                .answer(Call::Gl(GlCall::CreateShader), format!("{stage:?}"))
                .map_or(0, simulated_u32),
        };
        NonZeroU32::new(name).map(Shader)
    }

    /// `source` を `shader` に渡してコンパイルし、成功したかを返す。
    ///
    /// 失敗は `error` には出ない。成否が書かれなかったときも失敗とする。`source` の長さが `i32` に入らなければ、GL を呼ばずに失敗とする。
    pub(super) fn compile_shader(&self, shader: &Shader, source: &str) -> bool {
        match &self.calls {
            Calls::Driver(functions) => {
                let text = source.as_ptr().cast::<c_char>();
                let Ok(length) = i32::try_from(source.len()) else {
                    return false;
                };
                // SAFETY: context は current（`Current::new` の条件）。数は 1 で、`text` は `length` バイトを読める文字列。
                // 長さを渡すので NUL 終端は要らない。GL は呼び出しの中で写し終え、ポインタを残さない。
                unsafe {
                    (functions.0.shader_source)(
                        shader.0.get(),
                        1,
                        &raw const text,
                        &raw const length,
                    );
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{} {source}", shader.0);
                simulated_call(simulation, GlCall::ShaderSource, args);
            }
        }
        self.call_named(NamedCall::CompileShader, shader.0);
        self.succeeded(Status::Compile, shader.0)
    }

    /// シェーダーを消す。プログラムに付いている間は、プログラムが消えるまで残る。
    pub(super) fn delete_shader(&self, object: Shader) {
        self.call_named(NamedCall::DeleteShader, object.0);
    }

    /// 空のプログラムを作る。作れなければ `None`。
    pub(super) fn create_program(&self) -> Option<Program> {
        let name = match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。引数は無い。
            Calls::Driver(functions) => unsafe { (functions.0.create_program)() },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => simulation
                .answer(Call::Gl(GlCall::CreateProgram), "")
                .map_or(0, simulated_u32),
        };
        NonZeroU32::new(name).map(Program)
    }

    /// `shaders` を順に付けてリンクし、成功したかを返す。失敗の扱いは `compile_shader` と同じ。
    pub(super) fn link_program(&self, program: &Program, shaders: [&Shader; 2]) -> bool {
        for shader in shaders {
            match &self.calls {
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、在る物でない名前はエラーになるだけ。
                Calls::Driver(functions) => unsafe {
                    (functions.0.attach_shader)(program.0.get(), shader.0.get());
                },
                #[cfg(test)]
                Calls::Simulated { simulation, .. } => {
                    let args = format!("{} {}", program.0, shader.0);
                    simulated_call(simulation, GlCall::AttachShader, args);
                }
            }
        }
        self.call_named(NamedCall::LinkProgram, program.0);
        self.succeeded(Status::Link, program.0)
    }

    /// プログラムを消す。
    pub(super) fn delete_program(&self, object: Program) {
        self.call_named(NamedCall::DeleteProgram, object.0);
    }

    /// ここまでの命令の完了を知らせる sync を作る。作れなければ `None` で、理由は `error` にだけ出る。
    pub(super) fn create_sync(&self) -> Option<SyncObject> {
        let name = match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。条件と旗は、`glFenceSync` が受ける唯一の組。
            Calls::Driver(functions) => unsafe {
                (functions.0.fence_sync)(GL_SYNC_GPU_COMMANDS_COMPLETE, 0)
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => simulation
                .answer(Call::Gl(GlCall::FenceSync), "")
                .map_or(std::ptr::null_mut(), simulated_sync),
        };
        (!name.is_null()).then(|| SyncObject(AtomicPtr::new(name)))
    }

    /// `object` より前の命令が完了したか。待たない。ドライバーが値を書かなければ、完了していないとする。
    ///
    /// context が失われた後は、完了していなくても真になりうる。そのことは `error` に出る。
    pub(super) fn sync_signaled(&self, object: &SyncObject) -> bool {
        let status = match &self.calls {
            Calls::Driver(functions) => {
                let mut status = 0;
                // SAFETY: context は current（`Current::new` の条件）。`object` は `create_sync` がこの context で得た名前で
                // （`SyncObject` の条件）、消す呼び出しは値で受けるので、まだ消していない。数は 1 で、`status` は呼び出しの
                // 間だけ書かれる 1 つの `i32`。書いた数の行き先は null でよい。
                unsafe {
                    (functions.0.get_synciv)(
                        object.name(),
                        GL_SYNC_STATUS,
                        1,
                        std::ptr::null_mut(),
                        &raw mut status,
                    );
                }
                status
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => simulation
                .answer(
                    Call::Gl(GlCall::GetSynciv),
                    object.name().addr().to_string(),
                )
                .map_or(0, |status| {
                    i32::try_from(status).expect("a status fits in i32")
                }),
        };
        status == GL_SIGNALED
    }

    /// sync を消す。GPU が完了を知らせていない物も渡せる。
    pub(super) fn delete_sync(&self, object: SyncObject) {
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。`object` は `create_sync` がこの context で得た名前で
            // （`SyncObject` の条件）、消す呼び出しはここだけなので、まだ消していない。値で受けたのでこの後は使われない。
            Calls::Driver(functions) => unsafe { (functions.0.delete_sync)(object.name()) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let name = object.name().addr().to_string();
                simulated_call(simulation, GlCall::DeleteSync, name);
            }
        }
    }

    /// 名前 1 つだけを渡す `call` を呼ぶ。
    fn call_named(&self, call: NamedCall, name: NonZeroU32) {
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、在る物でない名前はエラーになるだけ。
            Calls::Driver(functions) => unsafe { functions.0.named(call)(name.get()) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match call {
                    NamedCall::CompileShader => GlCall::CompileShader,
                    NamedCall::LinkProgram => GlCall::LinkProgram,
                    NamedCall::DeleteShader => GlCall::DeleteShader,
                    NamedCall::DeleteProgram => GlCall::DeleteProgram,
                };
                simulated_call(simulation, call, name.to_string());
            }
        }
    }

    /// `name` の `status` が成功か。ドライバーが値を書かなければ失敗とする。
    fn succeeded(&self, status: Status, name: NonZeroU32) -> bool {
        let value = match &self.calls {
            Calls::Driver(functions) => {
                let mut value = 0;
                // SAFETY: context は current（`Current::new` の条件）。`Status` は値を 1 つだけ書く名前に限られ、
                // `value` は呼び出しの間だけ書かれる 1 つの `i32`。
                unsafe {
                    functions.0.status(status)(name.get(), status as u32, &raw mut value);
                }
                value
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match status {
                    Status::Compile => GlCall::GetShaderiv,
                    Status::Link => GlCall::GetProgramiv,
                };
                simulation
                    .answer(Call::Gl(call), name.to_string())
                    .map_or(0, |value| {
                        i32::try_from(value).expect("a status fits in i32")
                    })
            }
        };
        value != 0
    }

    /// `kind` の物の名前を 1 つ作る。ドライバーが名前を書かないか 0 を書けば `None`。
    fn create(&self, kind: ObjectKind) -> Option<NonZeroU32> {
        let name = match &self.calls {
            Calls::Driver(functions) => {
                let (generate, _) = functions.0.names(kind);
                let mut name = 0;
                // SAFETY: context は current（`Current::new` の条件）。数は 1 で、`name` は呼び出しの間だけ書かれる 1 つの `u32`。
                unsafe { generate(1, &raw mut name) };
                name
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match kind {
                    ObjectKind::VertexArray => GlCall::GenVertexArrays,
                    ObjectKind::Buffer => GlCall::GenBuffers,
                    ObjectKind::Framebuffer => GlCall::GenFramebuffers,
                };
                simulation
                    .answer(Call::Gl(call), "")
                    .map_or(0, simulated_u32)
            }
        };
        NonZeroU32::new(name)
    }

    /// `kind` の物を 1 つ消す。
    fn delete(&self, kind: ObjectKind, name: NonZeroU32) {
        match &self.calls {
            Calls::Driver(functions) => {
                let (_, delete) = functions.0.names(kind);
                let name = name.get();
                // SAFETY: context は current（`Current::new` の条件）。数は 1 で、`name` は呼び出しの間だけ読まれる 1 つの `u32`。
                unsafe { delete(1, &raw const name) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match kind {
                    ObjectKind::VertexArray => GlCall::DeleteVertexArrays,
                    ObjectKind::Buffer => GlCall::DeleteBuffers,
                    ObjectKind::Framebuffer => GlCall::DeleteFramebuffers,
                };
                simulated_call(simulation, call, name.to_string());
            }
        }
    }
}

/// 模擬に、値を返さない呼び出しを 1 回渡す。差し込んだ失敗は記録にだけ残る。
#[cfg(test)]
fn simulated_call(simulation: &Simulation, call: GlCall, args: String) {
    let _ = simulation.call_with(Call::Gl(call), args, || ());
}

/// 模擬が返した値を GL の番号にする。
#[cfg(test)]
fn simulated_u32(value: u64) -> u32 {
    u32::try_from(value).expect("a simulated name or code fits in u32")
}

/// 模擬が返した値を sync の名前にする。先を読み書きできるポインタではない。
#[cfg(test)]
fn simulated_sync(value: u64) -> *mut c_void {
    let address = usize::try_from(value).expect("a simulated sync fits in usize");
    std::ptr::without_provenance_mut(address)
}

/// ドライバーの文字列を写す。null は `None`。
///
/// # Safety
///
/// `text` は null か、この呼び出しの間は変わらない NUL 終端の文字列を指すこと。
unsafe fn copy_text(text: *const u8) -> Option<CString> {
    if text.is_null() {
        return None;
    }
    // SAFETY: null でなく、呼び出し側が NUL 終端と、呼び出しの間は変わらないことを保証している。
    let text = unsafe { CStr::from_ptr(text.cast::<c_char>()) };
    Some(text.to_owned())
}

/// UTF-8 でない並びを置き換えの文字にする。
fn replaced(text: CString) -> String {
    text.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::super::buffer::DataUsage;
    use super::super::simulation::{Failure, When};
    use super::super::values::SAMPLE;
    use super::*;

    /// 何も保たない値。ここの関数は context を使わない。
    struct Nothing;
    impl HoldsCurrent for Nothing {}

    /// drop の順を記録する値。
    struct Release<'a>(&'a RefCell<Vec<&'static str>>);
    impl HoldsCurrent for Release<'_> {}
    impl Drop for Release<'_> {
        fn drop(&mut self) {
            self.0.borrow_mut().push("released");
        }
    }

    thread_local! {
        /// `integer_of` が書く値。`None` は書かない。
        static INTEGER: Cell<Option<i32>> = const { Cell::new(None) };
        /// `generate_of` が書く名前。
        static NAME: Cell<u32> = const { Cell::new(0) };
        /// 値を返さない関数が受けた引数。
        static RECEIVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn receive(call: String) {
        RECEIVED.with_borrow_mut(|received| received.push(call));
    }

    extern "system" fn error_of() -> u32 {
        0x0505
    }

    extern "system" fn pixel_store_of(name: u32, value: i32) {
        receive(format!("pixel {name:#06X} {value}"));
    }

    extern "system" fn bind_vertex_array_of(name: u32) {
        receive(format!("bind vertex array {name}"));
    }

    extern "system" fn bind_buffer_of(target: u32, name: u32) {
        receive(format!("bind buffer {target:#06X} {name}"));
    }

    /// `glGen*` の模擬。`NAME` に種類の番号 `K` を足した名前を書く。`NAME` が 0 なら 0 を書く。
    ///
    /// # Safety
    ///
    /// `names` は、書き込める `u32` を 1 つ指すこと。
    unsafe extern "system" fn generate_of<const K: u32>(count: i32, names: *mut u32) {
        assert_eq!(count, 1);
        let name = NAME.get();
        // SAFETY: `Current::create` だけが呼び、生きている `u32` 1 つを渡す。
        unsafe { names.write(if name == 0 { 0 } else { name + K }) };
    }

    /// `glDelete*` の模擬。受けた名前を控える。
    ///
    /// # Safety
    ///
    /// `names` は、読める `u32` を 1 つ指すこと。
    unsafe extern "system" fn delete_of<const K: u32>(count: i32, names: *const u32) {
        assert_eq!(count, 1);
        // SAFETY: `Current::delete` だけが呼び、生きている `u32` 1 つを渡す。
        let name = unsafe { names.read() };
        receive(format!("delete {K} {name}"));
    }

    /// `glBufferData` の模擬。受けた中身を控える。null は中身なし。
    ///
    /// # Safety
    ///
    /// `data` は null か、読める `size` バイトを指すこと。
    unsafe extern "system" fn buffer_data_of(
        target: u32,
        size: isize,
        data: *const c_void,
        usage: u32,
    ) {
        if data.is_null() {
            return receive(format!("data {target:#06X} null {size} {usage:#06X}"));
        }
        let size = usize::try_from(size).unwrap();
        // SAFETY: `Current::buffer_data` だけが呼び、null でなければ、生きているスライスとその長さを渡す。
        let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) };
        receive(format!("data {target:#06X} {bytes:?} {usage:#06X}"));
    }

    extern "system" fn buffer_storage_of(
        target: u32,
        size: isize,
        data: *const c_void,
        flags: u32,
    ) {
        assert!(data.is_null());
        receive(format!("storage {target:#06X} {size} {flags:#06X}"));
    }

    extern "system" fn copy_buffer_of(from: u32, to: u32, read: isize, write: isize, size: isize) {
        receive(format!("copy {from:#06X} {to:#06X} {read} {write} {size}"));
    }

    extern "system" fn create_shader_of(stage: u32) -> u32 {
        receive(format!("create shader {stage:#06X}"));
        NAME.get()
    }

    extern "system" fn create_program_of() -> u32 {
        NAME.get()
    }

    /// 名前 1 つだけを受ける関数の模擬。
    extern "system" fn by_name_of<const K: u32>(name: u32) {
        receive(format!("named {K} {name}"));
    }

    extern "system" fn attach_shader_of(program: u32, shader: u32) {
        receive(format!("attach {program} {shader}"));
    }

    /// `glShaderSource` の模擬。受けた文字列を控える。
    ///
    /// # Safety
    ///
    /// `texts` と `lengths` は読める値を 1 つずつ指し、`texts` の先は `lengths` の値のバイト数を読めること。
    unsafe extern "system" fn shader_source_of(
        shader: u32,
        count: i32,
        texts: *const *const c_char,
        lengths: *const i32,
    ) {
        assert_eq!(count, 1);
        // SAFETY: `Current::compile_shader` だけが呼び、生きている文字列 1 つとその長さを渡す。
        let text = unsafe {
            let length = usize::try_from(lengths.read()).unwrap();
            std::slice::from_raw_parts(texts.read().cast::<u8>(), length)
        };
        receive(format!("source {shader} {}", str::from_utf8(text).unwrap()));
    }

    /// `glGetShaderiv`・`glGetProgramiv` の模擬。`INTEGER` の値を `value` へ書く。
    ///
    /// # Safety
    ///
    /// `value` は、書き込める `i32` を 1 つ指すこと。
    unsafe extern "system" fn status_of<const K: u32>(name: u32, status: u32, value: *mut i32) {
        receive(format!("status {K} {name} {status:#06X}"));
        if let Some(status) = INTEGER.get() {
            // SAFETY: `Current::succeeded` だけが呼び、生きている `i32` 1 つを渡す。
            unsafe { value.write(status) };
        }
    }

    extern "system" fn fence_sync_of(condition: u32, flags: u32) -> *mut c_void {
        receive(format!("fence sync {condition:#06X} {flags}"));
        simulated_sync(NAME.get().into())
    }

    /// `glGetSynciv` の模擬。`INTEGER` の値を `values` へ書く。
    ///
    /// # Safety
    ///
    /// `values` は、書き込める `i32` を 1 つ指すこと。
    unsafe extern "system" fn sync_status_of(
        sync: *mut c_void,
        name: u32,
        capacity: i32,
        length: *mut i32,
        values: *mut i32,
    ) {
        assert_eq!(capacity, 1);
        assert!(length.is_null());
        receive(format!("sync status {} {name:#06X}", sync.addr()));
        if let Some(status) = INTEGER.get() {
            // SAFETY: `Current::sync_signaled` だけが呼び、生きている `i32` 1 つを渡す。
            unsafe { values.write(status) };
        }
    }

    extern "system" fn delete_sync_of(sync: *mut c_void) {
        receive(format!("delete sync {}", sync.addr()));
    }

    extern "system" fn string_of(name: u32) -> *const u8 {
        match name {
            0x1F00 => c"vendor".as_ptr().cast(),
            // UTF-8 でない 1 バイトを含む。
            0x1F01 => c"r\xFFr".as_ptr().cast(),
            0x1F02 => c"3.3.0".as_ptr().cast(),
            _ => std::ptr::null(),
        }
    }

    extern "system" fn stringi_of(name: u32, index: u32) -> *const u8 {
        match (name, index) {
            (GL_EXTENSIONS, 0) => c"GL_A".as_ptr().cast(),
            (GL_EXTENSIONS, 1) => c"GL_B".as_ptr().cast(),
            _ => std::ptr::null(),
        }
    }

    /// `glGetIntegerv` の模擬。`INTEGER` の値を `data` へ書く。
    ///
    /// # Safety
    ///
    /// `data` は、呼び出しの間は書き込み可能な、有効で適切にアラインされた `i32` を指すこと。
    unsafe extern "system" fn integer_of(_name: u32, data: *mut i32) {
        if let Some(value) = INTEGER.get() {
            // SAFETY: `Current::integer` だけが呼び、生きている `i32` 1 つを渡す。
            unsafe { data.write(value) };
        }
    }

    fn functions() -> Functions {
        functions_with(Some(buffer_storage_of))
    }

    fn functions_with(storage: Option<BufferStorage>) -> Functions {
        // SAFETY: どれも同じ署名の、プロセスが終わるまで在る関数で、context を使わない。
        unsafe {
            Functions::new(FunctionPointers {
                get_string: string_of,
                get_stringi: stringi_of,
                get_integerv: integer_of,
                get_error: error_of,
                pixel_storei: pixel_store_of,
                gen_vertex_arrays: generate_of::<1>,
                bind_vertex_array: bind_vertex_array_of,
                delete_vertex_arrays: delete_of::<1>,
                gen_buffers: generate_of::<2>,
                bind_buffer: bind_buffer_of,
                buffer_data: buffer_data_of,
                buffer_storage: storage,
                copy_buffer_sub_data: copy_buffer_of,
                delete_buffers: delete_of::<2>,
                gen_framebuffers: generate_of::<3>,
                delete_framebuffers: delete_of::<3>,
                create_shader: create_shader_of,
                shader_source: shader_source_of,
                compile_shader: by_name_of::<1>,
                get_shaderiv: status_of::<1>,
                delete_shader: by_name_of::<2>,
                create_program: create_program_of,
                attach_shader: attach_shader_of,
                link_program: by_name_of::<3>,
                get_programiv: status_of::<2>,
                delete_program: by_name_of::<4>,
                fence_sync: fence_sync_of,
                get_synciv: sync_status_of,
                delete_sync: delete_sync_of,
            })
        }
    }

    fn driver(functions: &Functions) -> Current<'_> {
        // SAFETY: `functions` の関数は context を使わないので、current の条件は要らない。
        unsafe { Current::new(functions, Box::new(Nothing)) }
    }

    #[test]
    fn driver_strings_are_copied() {
        let functions = functions();
        let gl = driver(&functions);
        assert_eq!(gl.string(StringName::Vendor).as_deref(), Some("vendor"));
        assert_eq!(
            gl.string(StringName::Renderer).as_deref(),
            Some("r\u{FFFD}r")
        );
        assert_eq!(
            gl.raw_string(StringName::Renderer).as_deref(),
            Some(c"r\xFFr")
        );
        assert_eq!(gl.raw_string(StringName::ShadingLanguageVersion), None);
        assert_eq!(gl.string(StringName::Version).as_deref(), Some("3.3.0"));
        assert_eq!(gl.string(StringName::ShadingLanguageVersion), None);
    }

    #[test]
    fn driver_integer_is_zero_when_nothing_is_written() {
        let functions = functions();
        let gl = driver(&functions);
        INTEGER.set(None);
        assert_eq!(gl.integer(IntegerName::MAX_TEXTURE_SIZE), 0);
        INTEGER.set(Some(-7));
        assert_eq!(gl.integer(IntegerName::MAX_TEXTURE_SIZE), -7);
    }

    #[test]
    fn driver_extensions_need_every_name() {
        let functions = functions();
        let gl = driver(&functions);
        for (count, expected) in [
            (Some(2), Some(vec!["GL_A".to_string(), "GL_B".to_string()])),
            (Some(0), Some(vec![])),
            // 3 つ目は null。
            (Some(3), None),
            (Some(-1), None),
            (None, Some(vec![])),
        ] {
            INTEGER.set(count);
            assert_eq!(gl.extensions(), expected, "{count:?}");
        }
    }

    #[test]
    fn driver_objects_pass_their_names_and_data() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(10);
        let array = gl.create_vertex_array().unwrap();
        let buffer = gl.create_buffer().unwrap();
        let framebuffer = gl.create_framebuffer().unwrap();
        gl.bind_vertex_array(&array);
        gl.fill_buffer(&buffer, &[1, 2, 3]);
        gl.fill_buffer(&buffer, &[]);
        gl.delete_vertex_array(array);
        gl.delete_buffer(buffer);
        gl.delete_framebuffer(framebuffer);
        gl.set_pixel_alignment(PixelAlignment::Unpack, 1);
        gl.set_pixel_alignment(PixelAlignment::Pack, 2);
        assert_eq!(
            RECEIVED.take(),
            [
                "bind vertex array 11",
                "bind buffer 0x8F36 12",
                "data 0x8F36 [1, 2, 3] 0x88E4",
                "bind buffer 0x8F36 12",
                "data 0x8F36 [] 0x88E4",
                "delete 1 11",
                "delete 2 12",
                "delete 3 13",
                "pixel 0x0CF5 1",
                "pixel 0x0D05 2",
            ]
        );
        assert_eq!(gl.error(), 0x0505);
    }

    #[test]
    fn driver_buffers_are_allocated_without_contents_and_copied() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(10);
        let buffer = gl.create_buffer().unwrap();
        assert!(gl.has_buffer_storage());
        gl.bind_buffer(Target::Array, Some(&buffer));
        let storage = Allocation::Storage { flags: 0x0141 };
        assert_eq!(gl.allocate_buffer(Target::Array, i32::MAX, storage), Ok(()));
        let usage = DataUsage::StreamRead;
        let data = Allocation::Data { usage };
        assert_eq!(gl.allocate_buffer(Target::ElementArray, 7, data), Ok(()));
        gl.copy_to_buffer(Target::ElementArray, 4, 3);
        gl.bind_buffer(Target::Array, None);
        assert_eq!(
            RECEIVED.take(),
            [
                "bind buffer 0x8892 12",
                "storage 0x8892 2147483647 0x0141",
                "data 0x8893 null 7 0x88E1",
                "copy 0x8F36 0x8893 0 4 3",
                "bind buffer 0x8892 0",
            ]
        );
    }

    #[test]
    fn a_missing_storage_function_is_an_error_and_calls_no_gl_function() {
        let functions = functions_with(None);
        let gl = driver(&functions);
        assert!(!gl.has_buffer_storage());
        let storage = Allocation::Storage { flags: 0 };
        assert_eq!(
            gl.allocate_buffer(Target::Array, 4, storage),
            Err(MissingFunction)
        );
        assert!(RECEIVED.take().is_empty());
    }

    #[test]
    fn a_zero_name_is_no_object() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(0);
        assert_eq!(gl.create_vertex_array(), None);
        assert_eq!(gl.create_buffer(), None);
        assert_eq!(gl.create_framebuffer(), None);
        assert_eq!(gl.create_shader(ShaderStage::Vertex), None);
        assert_eq!(gl.create_program(), None);
    }

    #[test]
    fn driver_shaders_pass_their_names_and_sources() {
        let functions = functions();
        let gl = driver(&functions);
        INTEGER.set(Some(1));
        let mut made = [ShaderStage::Vertex, ShaderStage::Fragment]
            .into_iter()
            .zip([21, 22])
            .map(|(stage, name)| {
                NAME.set(name);
                gl.create_shader(stage).unwrap()
            });
        let (vertex, fragment) = (made.next().unwrap(), made.next().unwrap());
        NAME.set(23);
        let program = gl.create_program().unwrap();
        // 後ろに続くバイトは渡らない。
        assert!(gl.compile_shader(&vertex, &"void main() {}x"[..14]));
        assert!(gl.compile_shader(&fragment, ""));
        assert!(gl.link_program(&program, [&vertex, &fragment]));
        gl.delete_shader(fragment);
        gl.delete_shader(vertex);
        gl.delete_program(program);
        assert_eq!(
            RECEIVED.take(),
            [
                "create shader 0x8B31",
                "create shader 0x8B30",
                "source 21 void main() {}",
                "named 1 21",
                "status 1 21 0x8B81",
                "source 22 ",
                "named 1 22",
                "status 1 22 0x8B81",
                "attach 23 21",
                "attach 23 22",
                "named 3 23",
                "status 2 23 0x8B82",
                "named 2 22",
                "named 2 21",
                "named 4 23",
            ]
        );
    }

    #[test]
    fn a_status_that_is_zero_or_not_written_is_a_failure() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(21);
        let shaders = [ShaderStage::Vertex, ShaderStage::Fragment]
            .map(|stage| gl.create_shader(stage).unwrap());
        let program = gl.create_program().unwrap();
        for (status, succeeded) in [(Some(1), true), (Some(0), false), (None, false)] {
            INTEGER.set(status);
            assert_eq!(gl.compile_shader(&shaders[0], ""), succeeded, "{status:?}");
            let linked = gl.link_program(&program, [&shaders[0], &shaders[1]]);
            assert_eq!(linked, succeeded, "{status:?}");
        }
    }

    // GL-300・GL-301
    #[test]
    fn driver_syncs_pass_their_names() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(31);
        INTEGER.set(Some(GL_SIGNALED));
        let first = gl.create_sync().unwrap();
        NAME.set(32);
        let second = gl.create_sync().unwrap();
        assert!(gl.sync_signaled(&first));
        gl.delete_sync(second);
        gl.delete_sync(first);
        assert_eq!(
            RECEIVED.take(),
            [
                "fence sync 0x9117 0",
                "fence sync 0x9117 0",
                "sync status 31 0x9114",
                "delete sync 32",
                "delete sync 31",
            ]
        );
    }

    // GL-301
    #[test]
    fn a_null_sync_is_no_object() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(0);
        assert!(gl.create_sync().is_none());
    }

    // GL-302
    #[test]
    fn a_sync_is_signaled_only_when_the_driver_says_so() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(31);
        let sync = gl.create_sync().unwrap();
        for (status, signaled) in [
            (Some(0x9119), true),
            // `GL_UNSIGNALED`。
            (Some(0x9118), false),
            (Some(1), false),
            (None, false),
        ] {
            INTEGER.set(status);
            assert_eq!(gl.sync_signaled(&sync), signaled, "{status:?}");
        }
    }

    #[test]
    fn a_sync_can_move_between_threads() {
        fn movable<T: Send + Sync>() {}
        movable::<SyncObject>();
    }

    #[test]
    fn simulated_syncs_are_logged_with_their_names() {
        let status = Call::Gl(GlCall::GetSynciv);
        let create = Call::Gl(GlCall::FenceSync);
        let simulation = Simulation::new()
            .answering(create, &[7])
            .failing(create, When::Nth(2), 0x0505)
            .answering(status, &[0x9118, 0x9119])
            .failing(status, When::Nth(3), 0x0501);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let sync = gl.create_sync().unwrap();
        assert!(gl.create_sync().is_none());
        let signaled = [(); 3].map(|()| gl.sync_signaled(&sync));
        assert_eq!(signaled, [false, true, false]);
        gl.delete_sync(sync);
        let calls: Vec<String> = simulation
            .log()
            .iter()
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect();
        assert_eq!(
            calls,
            [
                "glFenceSync()",
                "glFenceSync()",
                "glGetSynciv(7)",
                "glGetSynciv(7)",
                "glGetSynciv(7)",
                "glDeleteSync(7)",
            ]
        );
        assert_eq!(simulation.unused_answers(), []);
        assert_eq!(simulation.unused_failures(), []);
    }

    #[test]
    fn dropping_the_mark_releases_the_holder() {
        let order = RefCell::new(Vec::new());
        let functions = functions();
        // SAFETY: `functions` の関数は context を使わないので、current の条件は要らない。
        let gl = unsafe { Current::new(&functions, Box::new(Release(&order))) };
        let _ = gl.string(StringName::Version);
        order.borrow_mut().push("used");
        drop(gl);
        assert_eq!(*order.borrow(), ["used", "released"]);
    }

    /// `T` が `Send` か `Sync` なら、`marker` の型が決まらずコンパイルが失敗する。
    trait NotSend<A> {
        fn marker() {}
    }
    trait NotSync<A> {
        fn marker() {}
    }
    impl<T: ?Sized> NotSend<()> for T {}
    impl<T: ?Sized + Send> NotSend<u8> for T {}
    impl<T: ?Sized> NotSync<()> for T {}
    impl<T: ?Sized + Sync> NotSync<u8> for T {}

    #[test]
    fn the_mark_stays_on_its_thread() {
        <Current<'static> as NotSend<_>>::marker();
        <Current<'static> as NotSync<_>>::marker();
    }

    #[test]
    fn simulated_values_match_the_table() {
        let simulation = Simulation::new();
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        for name in [
            StringName::Vendor,
            StringName::Renderer,
            StringName::Version,
            StringName::ShadingLanguageVersion,
        ] {
            assert_eq!(gl.string(name).as_deref(), SAMPLE.gl.string(name));
        }
        for (name, value) in SAMPLE.gl.integers {
            assert_eq!(gl.integer(*name), *value);
        }
        assert_eq!(gl.extensions().unwrap(), SAMPLE.gl.extensions);
        let calls: Vec<&str> = simulation.log().iter().map(|l| l.call.function()).collect();
        assert_eq!(calls[..4], ["glGetString"; 4]);
    }

    #[test]
    fn simulated_objects_are_logged_with_their_arguments() {
        let error = Call::Gl(GlCall::GetError);
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::GenVertexArrays), &[1])
            .answering(Call::Gl(GlCall::GenBuffers), &[2])
            .answering(Call::Gl(GlCall::GenFramebuffers), &[3, 0])
            .answering(error, &[0x0505])
            .failing(error, When::Nth(2), 0x0502);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        gl.set_pixel_alignment(PixelAlignment::Unpack, 1);
        let array = gl.create_vertex_array().unwrap();
        gl.bind_vertex_array(&array);
        let buffer = gl.create_buffer().unwrap();
        gl.fill_buffer(&buffer, &[0, 0]);
        gl.fill_buffer(&buffer, &[0, 1]);
        let framebuffer = gl.create_framebuffer().unwrap();
        assert_eq!(gl.create_framebuffer(), None);
        assert_eq!((gl.error(), gl.error()), (0x0505, 0x0502));
        gl.delete_framebuffer(framebuffer);
        gl.delete_buffer(buffer);
        gl.delete_vertex_array(array);
        let calls: Vec<String> = simulation
            .log()
            .iter()
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect();
        assert_eq!(
            calls,
            [
                "glPixelStorei(Unpack=1)",
                "glGenVertexArrays()",
                "glBindVertexArray(1)",
                "glGenBuffers()",
                "glBindBuffer(0x8F36 2)",
                "glBufferData(0x8F36 size=2 zeros=true usage=0x88E4)",
                "glBindBuffer(0x8F36 2)",
                "glBufferData(0x8F36 size=2 zeros=false usage=0x88E4)",
                "glGenFramebuffers()",
                "glGenFramebuffers()",
                "glGetError()",
                "glGetError()",
                "glDeleteFramebuffers(3)",
                "glDeleteBuffers(2)",
                "glDeleteVertexArrays(1)",
            ]
        );
        assert_eq!(simulation.unused_answers(), []);
        assert_eq!(simulation.unused_failures(), []);
    }

    #[test]
    fn simulated_shaders_are_logged_with_their_arguments() {
        let status = Call::Gl(GlCall::GetShaderiv);
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::CreateShader), &[1, 2, 0])
            .answering(status, &[1, 0])
            .answering(Call::Gl(GlCall::CreateProgram), &[3, 0])
            .answering(Call::Gl(GlCall::GetProgramiv), &[1, 0])
            .failing(status, When::Nth(3), 0x0501);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let vertex = gl.create_shader(ShaderStage::Vertex).unwrap();
        let fragment = gl.create_shader(ShaderStage::Fragment).unwrap();
        assert_eq!(gl.create_shader(ShaderStage::Fragment), None);
        assert!(gl.compile_shader(&vertex, "a"));
        assert!(!gl.compile_shader(&fragment, "b"));
        // 問い合わせの失敗は、成否が書かれなかったときと同じ。
        assert!(!gl.compile_shader(&fragment, "c"));
        let program = gl.create_program().unwrap();
        assert_eq!(gl.create_program(), None);
        assert!(gl.link_program(&program, [&vertex, &fragment]));
        assert!(!gl.link_program(&program, [&fragment, &vertex]));
        gl.delete_program(program);
        gl.delete_shader(vertex);
        let calls: Vec<String> = simulation
            .log()
            .iter()
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect();
        assert_eq!(
            calls,
            [
                "glCreateShader(Vertex)",
                "glCreateShader(Fragment)",
                "glCreateShader(Fragment)",
                "glShaderSource(1 a)",
                "glCompileShader(1)",
                "glGetShaderiv(1)",
                "glShaderSource(2 b)",
                "glCompileShader(2)",
                "glGetShaderiv(2)",
                "glShaderSource(2 c)",
                "glCompileShader(2)",
                "glGetShaderiv(2)",
                "glCreateProgram()",
                "glCreateProgram()",
                "glAttachShader(3 1)",
                "glAttachShader(3 2)",
                "glLinkProgram(3)",
                "glGetProgramiv(3)",
                "glAttachShader(3 2)",
                "glAttachShader(3 1)",
                "glLinkProgram(3)",
                "glGetProgramiv(3)",
                "glDeleteProgram(3)",
                "glDeleteShader(1)",
            ]
        );
        assert_eq!(simulation.unused_answers(), []);
        assert_eq!(simulation.unused_failures(), []);
    }

    #[test]
    fn simulated_failures_look_like_the_driver_ones() {
        let run = |call, when| {
            let simulation = Simulation::new().failing(Call::Gl(call), when, 0x0500);
            let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
            let got = (
                gl.string(StringName::Version).is_some(),
                gl.integer(IntegerName::MAX_TEXTURE_SIZE) != 0,
                gl.extensions().is_some(),
            );
            assert_eq!(simulation.unused_failures(), Vec::<Failure>::new());
            got
        };
        assert_eq!(run(GlCall::GetString, When::Always), (false, true, true));
        assert_eq!(run(GlCall::GetIntegerv, When::Nth(1)), (true, false, true));
        assert_eq!(run(GlCall::GetStringi, When::Nth(2)), (true, true, false));

        // 物を作る呼び出しの失敗は、名前が 0 のときと同じ `None` になる。
        let simulation = [
            GlCall::GenVertexArrays,
            GlCall::GenBuffers,
            GlCall::GenFramebuffers,
            GlCall::CreateShader,
            GlCall::CreateProgram,
        ]
        .into_iter()
        .fold(Simulation::new(), |simulation, call| {
            simulation.failing(Call::Gl(call), When::Always, 0x0505)
        });
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        assert_eq!(gl.create_vertex_array(), None);
        assert_eq!(gl.create_buffer(), None);
        assert_eq!(gl.create_framebuffer(), None);
        assert_eq!(gl.create_shader(ShaderStage::Vertex), None);
        assert_eq!(gl.create_program(), None);
        assert_eq!(simulation.unused_failures(), Vec::<Failure>::new());

        // 成否の問い合わせの失敗は、コンパイルやリンクの失敗と同じになる。
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::CreateShader), &[1])
            .answering(Call::Gl(GlCall::CreateProgram), &[2])
            .failing(Call::Gl(GlCall::GetShaderiv), When::Always, 0x0501)
            .failing(Call::Gl(GlCall::GetProgramiv), When::Always, 0x0501);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let shader = gl.create_shader(ShaderStage::Vertex).unwrap();
        let program = gl.create_program().unwrap();
        assert!(!gl.compile_shader(&shader, ""));
        assert!(!gl.link_program(&program, [&shader, &shader]));
        assert_eq!(simulation.unused_failures(), Vec::<Failure>::new());
    }
}
