//! GL の背後実装の、EGL と WGL の両方の側で使う子モジュール。
//!
//! GL の関数の表（`Functions`）と、GL を呼べる間だけ在る印（`Current`）を持つ。GL の関数は `Current` を通してだけ呼べる。
//! 印は、context を current にした側（`egl`・`wgl`）が `unsafe` で作る。

#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "GL calls for textures, samplers, queries, labels and indirect dispatch have no caller in product code"
    )
)]

pub(super) mod load;

use std::ffi::{CStr, CString, c_char, c_void};
use std::num::{NonZeroU32, NonZeroUsize};
use std::panic;
use std::sync::atomic::{AtomicPtr, AtomicU64, Ordering};

use fandhe_silicon_core::diagnostic_message::MESSAGE_BODY_LIMIT;

use super::buffer::{Allocation, Target};
use super::debug;
use super::format::Pixels;
use super::query;
use super::sampler::Setting;
#[cfg(test)]
use super::simulation::{Call, GlCall, Simulation};
use super::texture::{self, Image, Multisample};
#[cfg(test)]
use super::values::GlValues;
#[cfg(test)]
use super::version::{ContextVersion, required_version};

/// `glGetString`。
type GetString = unsafe extern "system" fn(name: u32) -> *const u8;
/// `glGetStringi`。
type GetStringi = unsafe extern "system" fn(name: u32, index: u32) -> *const u8;
/// `glGetIntegerv`。
type GetIntegerv = unsafe extern "system" fn(name: u32, data: *mut i32);
/// `glGetIntegeri_v`。
type GetIntegeriV = unsafe extern "system" fn(name: u32, index: u32, data: *mut i32);
/// `glObjectLabel`。
type ObjectLabel =
    unsafe extern "system" fn(identifier: u32, name: u32, length: i32, label: *const c_char);
/// `glGetError`。
type GetError = unsafe extern "system" fn() -> u32;
/// `glPixelStorei`。
type PixelStorei = unsafe extern "system" fn(name: u32, value: i32);
/// `glGenVertexArrays`・`glGenBuffers`・`glGenFramebuffers`・`glGenTextures`・`glGenRenderbuffers`・`glGenSamplers`・
/// `glGenQueries`。
type GenNames = unsafe extern "system" fn(count: i32, names: *mut u32);
/// `glDeleteVertexArrays`・`glDeleteBuffers`・`glDeleteFramebuffers`・`glDeleteTextures`・`glDeleteRenderbuffers`・
/// `glDeleteSamplers`・`glDeleteQueries`。
type DeleteNames = unsafe extern "system" fn(count: i32, names: *const u32);
/// `glBindVertexArray`。
type BindVertexArray = unsafe extern "system" fn(name: u32);
/// `glBindBuffer`・`glBindTexture`・`glBindRenderbuffer`。
type BindBuffer = unsafe extern "system" fn(target: u32, name: u32);
/// `glBufferData`。
type BufferData =
    unsafe extern "system" fn(target: u32, size: isize, data: *const c_void, usage: u32);
/// `glBufferSubData`。
type BufferSubData =
    unsafe extern "system" fn(target: u32, offset: isize, size: isize, data: *const c_void);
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
/// `glGetBufferSubData`。デスクトップの GL だけにある。
type GetBufferSubData =
    unsafe extern "system" fn(target: u32, offset: isize, size: isize, data: *mut c_void);
/// `glGetQueryObjectui64v`。デスクトップの GL だけにある。
type GetQueryObjectui64v = unsafe extern "system" fn(name: u32, parameter: u32, values: *mut u64);
/// `glGetQueryObjectuiv`。
type GetQueryObjectuiv = unsafe extern "system" fn(name: u32, parameter: u32, values: *mut u32);
/// `glMapBufferRange`。
type MapBufferRange = unsafe extern "system" fn(
    target: u32,
    offset: isize,
    length: isize,
    access: u32,
) -> *mut c_void;
/// `glUnmapBuffer`。戻り値は `GLboolean`。
type UnmapBuffer = unsafe extern "system" fn(target: u32) -> u8;
/// `glFlushMappedBufferRange`。`offset` は、対応付けた範囲の始まりからの位置。
type FlushMappedBufferRange = unsafe extern "system" fn(target: u32, offset: isize, length: isize);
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
/// `glGetShaderInfoLog`・`glGetProgramInfoLog`。
type GetInfoLog =
    unsafe extern "system" fn(name: u32, capacity: i32, length: *mut i32, log: *mut c_char);
/// `glGetUniformLocation`。
type GetUniformLocation = unsafe extern "system" fn(program: u32, name: *const c_char) -> i32;
/// `glGetProgramResourceIndex`。
type GetProgramResourceIndex =
    unsafe extern "system" fn(program: u32, interface: u32, name: *const c_char) -> u32;
/// `glShaderStorageBlockBinding`。
type ShaderStorageBlockBinding = unsafe extern "system" fn(program: u32, index: u32, binding: u32);
/// `glBindBufferRange`。
type BindBufferRange =
    unsafe extern "system" fn(target: u32, index: u32, buffer: u32, offset: isize, size: isize);
/// `glUniform1ui`。
type Uniform1ui = unsafe extern "system" fn(location: i32, value: u32);
/// `glDispatchCompute`。
type DispatchCompute = unsafe extern "system" fn(x: u32, y: u32, z: u32);
/// `glDispatchComputeIndirect`。
type DispatchComputeIndirect = unsafe extern "system" fn(indirect: isize);
/// `glAttachShader`。
type AttachShader = unsafe extern "system" fn(program: u32, shader: u32);
/// `glCompileShader`・`glLinkProgram`・`glDeleteShader`・`glDeleteProgram`・`glUseProgram`。
type ByName = unsafe extern "system" fn(name: u32);
/// `glFlush`・`glFinish`。
type WithoutArguments = unsafe extern "system" fn();
/// `glPushDebugGroup`。
type PushDebugGroup =
    unsafe extern "system" fn(source: u32, id: u32, length: i32, message: *const c_char);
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
/// `glClientWaitSync`。
type ClientWaitSync = unsafe extern "system" fn(sync: *mut c_void, flags: u32, timeout: u64) -> u32;
/// `glDeleteSync`。
type DeleteSync = unsafe extern "system" fn(sync: *mut c_void);
/// `glBeginQuery`。
type BeginQuery = unsafe extern "system" fn(target: u32, name: u32);
/// `glEndQuery`。
type EndQuery = unsafe extern "system" fn(target: u32);
/// `glQueryCounter`。引数の順は `glBeginQuery` と逆。
type QueryCounter = unsafe extern "system" fn(name: u32, target: u32);
/// `glEnable`。
type Enable = unsafe extern "system" fn(capability: u32);
/// GL がメッセージを渡す関数（`GLDEBUGPROC`・`GLDEBUGPROCKHR`）。
pub(super) type DebugProc = unsafe extern "system" fn(
    source: u32,
    kind: u32,
    id: u32,
    severity: u32,
    length: i32,
    message: *const c_char,
    user: *const c_void,
);
/// `glDebugMessageCallback`・`glDebugMessageCallbackKHR`。
type DebugMessageCallback =
    unsafe extern "system" fn(callback: Option<DebugProc>, user: *const c_void);
/// `glMemoryBarrier`。
type MemoryBarrier = unsafe extern "system" fn(barriers: u32);
/// `glTexParameteri`・`glSamplerParameteri`（`target` は sampler の名前）。
type TexParameteri = unsafe extern "system" fn(target: u32, name: u32, value: i32);
/// `glSamplerParameterfv`。
type SamplerParameterfv = unsafe extern "system" fn(sampler: u32, name: u32, values: *const f32);
/// `glRenderbufferStorage`。
type RenderbufferStorage =
    unsafe extern "system" fn(target: u32, internal: u32, width: i32, height: i32);
/// `glTexStorage2D`（数は段数）・`glRenderbufferStorageMultisample`（数は標本数）。
type CountedStorage2d =
    unsafe extern "system" fn(target: u32, count: i32, internal: u32, width: i32, height: i32);
/// `glTexStorage3D`。
type TexStorage3d = unsafe extern "system" fn(
    target: u32,
    levels: i32,
    internal: u32,
    width: i32,
    height: i32,
    depth: i32,
);
/// `glTexStorage2DMultisample`・`glTexImage2DMultisample`。
type TexMultisample = unsafe extern "system" fn(
    target: u32,
    samples: i32,
    internal: u32,
    width: i32,
    height: i32,
    fixed_locations: u8,
);
/// `glTexImage2D`。
type TexImage2d = unsafe extern "system" fn(
    target: u32,
    level: i32,
    internal: i32,
    width: i32,
    height: i32,
    border: i32,
    external: u32,
    data_type: u32,
    pixels: *const c_void,
);
/// `glTexImage3D`。
type TexImage3d = unsafe extern "system" fn(
    target: u32,
    level: i32,
    internal: i32,
    width: i32,
    height: i32,
    depth: i32,
    border: i32,
    external: u32,
    data_type: u32,
    pixels: *const c_void,
);

/// `glTexSubImage2D`。`pixels` は、`GL_PIXEL_UNPACK_BUFFER` に束縛があればバッファの中の位置、無ければホストのポインタ。
/// 下の 3 つの `pixels`・`data` も同じ。
type TexSubImage2d = unsafe extern "system" fn(
    target: u32,
    level: i32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    external: u32,
    data_type: u32,
    pixels: *const c_void,
);
/// `glTexSubImage3D`。
type TexSubImage3d = unsafe extern "system" fn(
    target: u32,
    level: i32,
    x: i32,
    y: i32,
    z: i32,
    width: i32,
    height: i32,
    depth: i32,
    external: u32,
    data_type: u32,
    pixels: *const c_void,
);
/// `glCompressedTexSubImage2D`。
type CompressedTexSubImage2d = unsafe extern "system" fn(
    target: u32,
    level: i32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    internal: u32,
    image_size: i32,
    data: *const c_void,
);
/// `glCompressedTexSubImage3D`。
type CompressedTexSubImage3d = unsafe extern "system" fn(
    target: u32,
    level: i32,
    x: i32,
    y: i32,
    z: i32,
    width: i32,
    height: i32,
    depth: i32,
    internal: u32,
    image_size: i32,
    data: *const c_void,
);

const GL_EXTENSIONS: u32 = 0x1F03;
const GL_STATIC_DRAW: u32 = 0x88E4;

/// `glEnable` で有効にする機能の名前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum Capability {
    /// `GL_FRAMEBUFFER_SRGB`。
    FramebufferSrgb = 0x8DB9,
    /// `GL_DEBUG_OUTPUT`。
    DebugOutput = 0x92E0,
}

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
    /// `GL_MAX_LABEL_LENGTH`。debug の関数を持つ context にだけ在る。
    pub(super) const MAX_LABEL_LENGTH: Self = Self(0x82E8);
    /// `GL_MAX_DEBUG_MESSAGE_LENGTH`。debug の関数を持つ context にだけ在る。
    pub(super) const MAX_DEBUG_MESSAGE_LENGTH: Self = Self(0x9143);
    /// `GL_MAX_DEBUG_GROUP_STACK_DEPTH`。同上。
    pub(super) const MAX_DEBUG_GROUP_STACK_DEPTH: Self = Self(0x826C);
    /// `GL_DEBUG_GROUP_STACK_DEPTH`。最初からある組を含むいまの深さ。同上。
    pub(super) const DEBUG_GROUP_STACK_DEPTH: Self = Self(0x826D);
    /// `GL_QUERY_BUFFER_BINDING`。`GL_QUERY_BUFFER` を持たない context は値を書かない。
    const QUERY_BUFFER_BINDING: Self = Self(0x9193);
    /// `GL_PIXEL_UNPACK_BUFFER_BINDING`。
    const PIXEL_UNPACK_BUFFER_BINDING: Self = Self(0x88EF);
}

/// `GL_MAX_COMPUTE_WORK_GROUP_COUNT`。次元の番号ごとに値を 1 つ持つ。compute を持つ context にだけ在る。
const GL_MAX_COMPUTE_WORK_GROUP_COUNT: u32 = 0x91BE;

/// workgroup の数の次元。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum WorkGroupAxis {
    X = 0,
    Y = 1,
    Z = 2,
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

/// `GL_UNPACK_ROW_LENGTH`。
const GL_UNPACK_ROW_LENGTH: u32 = 0x0CF2;
/// `GL_UNPACK_IMAGE_HEIGHT`。
const GL_UNPACK_IMAGE_HEIGHT: u32 = 0x806E;

/// テクスチャへ書く中身の元。
#[derive(Clone, Copy)]
pub(super) enum Unpack<'a> {
    /// CPU 側のメモリ。`GL_PIXEL_UNPACK_BUFFER` の束縛を 0 にして、先頭から読ませる。
    Memory(&'a [u8]),
    /// 大きさ `len` の `buffer` の、`offset` バイト目から読ませる。
    Buffer {
        buffer: &'a Buffer,
        len: u64,
        offset: u64,
    },
}

/// テクスチャの書き込み先の範囲。テクスチャは呼び手が束縛する。
#[derive(Debug, Clone, Copy)]
pub(super) struct Region {
    /// 画像の target。cube では面の番号。
    pub(super) target: u32,
    pub(super) level: i32,
    /// x と y。
    pub(super) origin: [i32; 2],
    /// 幅と高さ。
    pub(super) size: [i32; 2],
    /// 3 次元の命令で書く target では、z と枚数。ほかは `None`。
    pub(super) layers: Option<[i32; 2]>,
}

/// 非圧縮の元の並び。単位は行の画素の数と、枚の行の数。0 は、書く大きさのとおりに詰まっている。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Strides {
    pub(super) row_length: i32,
    pub(super) image_height: i32,
}

/// 元が読む長さに足りないか、`GL_PIXEL_UNPACK_BUFFER` を束縛できないので、GL に書かせなかった。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UnpackRefused;

/// `UNPACK_ALIGNMENT` が 1 で `strides` を設定したときに、GL が元の先頭から読むバイト数。`texel` は画素 1 つのバイト数。
///
/// 負の値があるか、数が `u64` に収まらなければ `None`。
fn unpacked_len(size: [i32; 3], texel: u32, strides: Strides) -> Option<u64> {
    let [width, height, depth] = size.map(|value| u64::try_from(value).ok());
    let (width, height, depth) = (width?, height?, depth?);
    let row = u64::try_from(strides.row_length).ok()?;
    let rows = u64::try_from(strides.image_height).ok()?;
    if width == 0 || height == 0 || depth == 0 {
        return Some(0);
    }
    let row = if row == 0 { width } else { row };
    let rows = if rows == 0 { height } else { rows };
    let texel = u64::from(texel);
    let stride = row.checked_mul(texel)?;
    let images = (depth - 1).checked_mul(stride.checked_mul(rows)?)?;
    let lines = (height - 1).checked_mul(stride)?;
    images
        .checked_add(lines)?
        .checked_add(width.checked_mul(texel)?)
}

/// 模擬の、GL が読むバイト。行と枚の間の詰め物は入らない。`data` は `unpacked_len` の長さを持つ。
#[cfg(test)]
fn simulated_texels(data: &[u8], size: [i32; 3], texel: u32, strides: Strides) -> Vec<u8> {
    let [width, height, depth] = size.map(|value| value as usize);
    if width == 0 || height == 0 || depth == 0 {
        return Vec::new();
    }
    let texel = texel as usize;
    let or = |value: i32, packed: usize| if value == 0 { packed } else { value as usize };
    let stride = or(strides.row_length, width) * texel;
    let image = stride * or(strides.image_height, height);
    let mut read = Vec::new();
    for layer in 0..depth {
        for line in 0..height {
            let start = layer * image + line * stride;
            read.extend_from_slice(&data[start..start + width * texel]);
        }
    }
    read
}

/// 模擬の記録の、元と書き込み先の書き方。
#[cfg(test)]
fn simulated_region(region: Region) -> String {
    let Region {
        target,
        level,
        origin: [x, y],
        size: [width, height],
        layers,
    } = region;
    match layers {
        Some([z, depth]) => format!("{target:#06X} {level} {x},{y},{z} {width}x{height}x{depth}"),
        None => format!("{target:#06X} {level} {x},{y} {width}x{height}"),
    }
}

/// 名前で指す GL の物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ObjectKind {
    VertexArray,
    Buffer,
    Framebuffer,
    Texture,
    Renderbuffer,
    Sampler,
    Query,
}

/// 作った vertex array object の名前。複製できず、消す呼び出しが値で受けるので、2 回は消せない。
///
/// 作った context の印にだけ渡す。落としても物は消えない。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct VertexArray(NonZeroU32);

/// 作ったバッファの名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Buffer(NonZeroU32);

/// バッファの中身の読み方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadPath {
    /// `glGetBufferSubData`。
    GetSubData,
    /// `glMapBufferRange` で読みの対応付けをして写し、`glUnmapBuffer` で外す。
    Map,
}

/// バッファを読み書きできなかった理由。GL のエラーは別に読む。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadFailure {
    /// 読む関数を context が持たない。GL は呼んでいない。
    MissingFunction,
    /// `glMapBufferRange` が null を返した。
    NullMap,
    /// `glUnmapBuffer` が偽を返した。対応付けの間に中身が壊れている。
    Corrupted,
}

/// 名前を付ける相手。GL の物として在る（束縛か設定をした後の）ものだけを渡す。
#[derive(Debug, Clone, Copy)]
pub(super) enum Named<'a> {
    Texture(&'a Texture),
    Renderbuffer(&'a Renderbuffer),
    Sampler(&'a Sampler),
}

impl Named<'_> {
    /// `glObjectLabel` に渡す種類と名前。
    fn parts(self) -> (u32, u32) {
        match self {
            Self::Texture(object) => (GL_TEXTURE, object.0.get()),
            Self::Renderbuffer(object) => (GL_RENDERBUFFER, object.0.get()),
            Self::Sampler(object) => (GL_SAMPLER, object.0.get()),
        }
    }
}

/// context が持たない GL の関数を要した。GL は呼んでいない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MissingFunction;

/// query の結果を書かせる先が無い。query の結果の読み出しは呼んでいない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NoResultBuffer;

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
    /// `GL_COMPUTE_SHADER`。GL 4.3 か GLES 3.1 以上の context が受ける。
    Compute = 0x91B9,
}

/// 作ったシェーダーの名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Shader(NonZeroU32);

/// 作ったプログラムの名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Program(NonZeroU32);

/// 作ったテクスチャの名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Texture(NonZeroU32);

/// 作った renderbuffer の名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Renderbuffer(NonZeroU32);

/// 作った sampler object の名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Sampler(NonZeroU32);

/// 作った query object の名前。扱いは `VertexArray` と同じ。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Query(NonZeroU32);

impl Query {
    /// 同じ名前を指す値。名前を消す側は context の順番を取るので、写しは順番を持つ間だけ使う。
    pub(super) fn copied(&self) -> Self {
        Self(self.0)
    }
}

const GL_RENDERBUFFER: u32 = 0x8D41;
const GL_SHADER_STORAGE_BUFFER: u32 = 0x90D2;
const GL_SHADER_STORAGE_BLOCK: u32 = 0x92E6;
const GL_INVALID_INDEX: u32 = 0xFFFF_FFFF;
const GL_MAP_READ_BIT: u32 = 0x0001;
const GL_QUERY_RESULT: u32 = 0x8866;
/// 書き戻しの対応付けの旗（`GL_MAP_WRITE_BIT`・`GL_MAP_FLUSH_EXPLICIT_BIT`・`GL_MAP_PERSISTENT_BIT`）。中身を捨てる旗は入れない。
const WRITE_BACK_ACCESS: u32 = 0x0002 | 0x0010 | 0x0040;
const GL_TEXTURE: u32 = 0x1702;
const GL_SAMPLER: u32 = 0x82E6;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_NEAREST: i32 = 0x2600;
/// 標本の位置を固定する（`GL_TRUE`）。
const FIXED_SAMPLE_LOCATIONS: u8 = 1;

/// 束縛の呼び出し。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BindCall {
    Buffer,
    Texture,
    Renderbuffer,
}

/// 数と 2 次元の大きさで確保する呼び出し。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CountedCall {
    /// `glTexStorage2D`。数は段数。
    TexStorage2d,
    /// `glRenderbufferStorageMultisample`。数は標本数。
    RenderbufferStorageMultisample,
}

const GL_SYNC_GPU_COMMANDS_COMPLETE: u32 = 0x9117;
const GL_SYNC_STATUS: u32 = 0x9114;
const GL_SIGNALED: i32 = 0x9119;
const GL_SYNC_FLUSH_COMMANDS_BIT: u32 = 0x0000_0001;
const GL_ALREADY_SIGNALED: u32 = 0x911A;
const GL_TIMEOUT_EXPIRED: u32 = 0x911B;
const GL_CONDITION_SATISFIED: u32 = 0x911C;
const GL_WAIT_FAILED: u32 = 0x911D;

/// sync を 1 回待った結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WaitStatus {
    /// 完了した。
    Signaled,
    /// 時間内に完了しなかった。
    TimedOut,
    /// 待てなかった。
    Failed,
    /// 上のどれでもない値。
    Unexpected(u32),
    /// 違う context の sync なので、GL を呼ばなかった。
    OtherContext,
}

/// 作った sync object の名前。null は持てず、扱いは `VertexArray` と同じ。
///
/// GL の sync の名前はポインタの形をしている。Rust の側では先を読み書きせず、値も変えない。
/// ドライバーが先を読みうるので、作った context の印にだけ渡す。作った印の context を `owner` に控え、状態を読む・待つ・消す
/// の前に照らす。違う context の印には、GL を呼ばせない。
/// `AtomicPtr` で持つのは、fence を持つ device をほかのスレッドへ渡せるようにするため。番地を出力に出さないよう、`Debug` は持たない。
pub(super) struct SyncObject {
    name: AtomicPtr<c_void>,
    /// 作った印の context の識別子（`Current::context_id`）。
    owner: u64,
}

impl SyncObject {
    /// GL に渡す名前。
    fn name(&self) -> *mut c_void {
        // 作った後は変わらないので、順序は要らない。
        self.name.load(Ordering::Relaxed)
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

/// ここまでの命令を送り出す呼び出し。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SendCall {
    Flush,
    Finish,
    PopDebugGroup,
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

/// ドライバーの記録の問い合わせ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InfoLog {
    /// シェーダーのコンパイルの記録。
    Shader,
    /// プログラムのリンクの記録。
    Program,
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
    /// `glGetIntegeri_v`。
    pub(super) get_integeri_v: GetIntegeriV,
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
    /// `glBufferSubData`。
    pub(super) buffer_sub_data: BufferSubData,
    /// `glBufferStorage` か `glBufferStorageEXT`。拡張が無い context では `None`。
    pub(super) buffer_storage: Option<BufferStorage>,
    /// `glCopyBufferSubData`。
    pub(super) copy_buffer_sub_data: CopyBufferSubData,
    /// `glDeleteBuffers`。
    pub(super) delete_buffers: DeleteNames,
    /// `glGetBufferSubData`。GLES の context では `None`。
    pub(super) get_buffer_sub_data: Option<GetBufferSubData>,
    /// `glMapBufferRange`。GL 3.0 または GLES 3.0 以上に在る。
    pub(super) map_buffer_range: MapBufferRange,
    /// `glUnmapBuffer`。
    pub(super) unmap_buffer: UnmapBuffer,
    /// `glFlushMappedBufferRange`。`glMapBufferRange` と同じ版から在る。
    pub(super) flush_mapped_buffer_range: FlushMappedBufferRange,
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
    /// `glGetShaderInfoLog`。
    pub(super) get_shader_info_log: GetInfoLog,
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
    /// `glGetProgramInfoLog`。
    pub(super) get_program_info_log: GetInfoLog,
    /// `glGetUniformLocation`。
    pub(super) get_uniform_location: GetUniformLocation,
    /// `glGetProgramResourceIndex`。GL 4.3・GLES 3.1 より前は `None`。
    pub(super) get_program_resource_index: Option<GetProgramResourceIndex>,
    /// `glShaderStorageBlockBinding`。GL 4.3 より前と GLES は `None`。
    pub(super) shader_storage_block_binding: Option<ShaderStorageBlockBinding>,
    /// `glUseProgram`。
    pub(super) use_program: ByName,
    /// `glBindBufferRange`。
    pub(super) bind_buffer_range: BindBufferRange,
    /// `glUniform1ui`。
    pub(super) uniform_1ui: Uniform1ui,
    /// `glDispatchCompute`。GL 4.3・GLES 3.1 より前は `None`。
    pub(super) dispatch_compute: Option<DispatchCompute>,
    /// `glDispatchComputeIndirect`。在る版は `glDispatchCompute` と同じ。
    pub(super) dispatch_compute_indirect: Option<DispatchComputeIndirect>,
    /// `glFenceSync`。GL 3.2 または GLES 3.0 以上に在る。
    pub(super) fence_sync: FenceSync,
    /// `glGetSynciv`。在る版は `glFenceSync` と同じ。
    pub(super) get_synciv: GetSynciv,
    /// `glClientWaitSync`。在る版は `glFenceSync` と同じ。
    pub(super) client_wait_sync: ClientWaitSync,
    /// `glDeleteSync`。在る版は `glFenceSync` と同じ。
    pub(super) delete_sync: DeleteSync,
    /// `glObjectLabel`。GLES 3.2 より前の版が拡張 `GL_KHR_debug` で持つときは `glObjectLabelKHR`。無ければ `None`。
    pub(super) object_label: Option<ObjectLabel>,
    /// `glPushDebugGroup`。名前は `glObjectLabel` と同じく、版と拡張で `glPushDebugGroupKHR` になる。無ければ `None`。
    pub(super) push_debug_group: Option<PushDebugGroup>,
    /// `glPopDebugGroup`（拡張では `glPopDebugGroupKHR`）。在る版は `glPushDebugGroup` と同じ。
    pub(super) pop_debug_group: Option<WithoutArguments>,
    /// `glEnable`。
    pub(super) enable: Enable,
    /// `glDebugMessageCallback`。名前は `glObjectLabel` と同じく、版と拡張で `glDebugMessageCallbackKHR` になる。無ければ
    /// `None`。
    pub(super) debug_message_callback: Option<DebugMessageCallback>,
    /// `glFlush`。
    pub(super) flush: WithoutArguments,
    /// `glFinish`。
    pub(super) finish: WithoutArguments,
    /// `glGenTextures`。
    pub(super) gen_textures: GenNames,
    /// `glBindTexture`。
    pub(super) bind_texture: BindBuffer,
    /// `glDeleteTextures`。
    pub(super) delete_textures: DeleteNames,
    /// `glTexParameteri`。
    pub(super) tex_parameteri: TexParameteri,
    /// `glTexImage2D`。
    pub(super) tex_image_2d: TexImage2d,
    /// `glTexImage3D`。
    pub(super) tex_image_3d: TexImage3d,
    /// `glTexSubImage2D`。
    pub(super) tex_sub_image_2d: TexSubImage2d,
    /// `glTexSubImage3D`。
    pub(super) tex_sub_image_3d: TexSubImage3d,
    /// `glCompressedTexSubImage2D`。
    pub(super) compressed_tex_sub_image_2d: CompressedTexSubImage2d,
    /// `glCompressedTexSubImage3D`。
    pub(super) compressed_tex_sub_image_3d: CompressedTexSubImage3d,
    /// `glTexStorage2D`。無い版では `None`（下の 3 つも同じ）。
    pub(super) tex_storage_2d: Option<CountedStorage2d>,
    /// `glTexStorage3D`。
    pub(super) tex_storage_3d: Option<TexStorage3d>,
    /// `glTexStorage2DMultisample`。
    pub(super) tex_storage_2d_multisample: Option<TexMultisample>,
    /// `glTexImage2DMultisample`。
    pub(super) tex_image_2d_multisample: Option<TexMultisample>,
    /// `glGenRenderbuffers`。
    pub(super) gen_renderbuffers: GenNames,
    /// `glBindRenderbuffer`。
    pub(super) bind_renderbuffer: BindBuffer,
    /// `glDeleteRenderbuffers`。
    pub(super) delete_renderbuffers: DeleteNames,
    /// `glRenderbufferStorage`。
    pub(super) renderbuffer_storage: RenderbufferStorage,
    /// `glRenderbufferStorageMultisample`。
    pub(super) renderbuffer_storage_multisample: CountedStorage2d,
    /// `glGenSamplers`。GL 3.3 または GLES 3.0 以上に在る（下の 3 つも同じ）。
    pub(super) gen_samplers: GenNames,
    /// `glSamplerParameteri`。
    pub(super) sampler_parameteri: TexParameteri,
    /// `glSamplerParameterfv`。
    pub(super) sampler_parameterfv: SamplerParameterfv,
    /// `glDeleteSamplers`。
    pub(super) delete_samplers: DeleteNames,
    /// `glGenQueries`。
    pub(super) gen_queries: GenNames,
    /// `glDeleteQueries`。
    pub(super) delete_queries: DeleteNames,
    /// `glBeginQuery`。
    pub(super) begin_query: BeginQuery,
    /// `glEndQuery`。
    pub(super) end_query: EndQuery,
    /// `glQueryCounter`。GL 3.3 以上に在る。無い context（GLES）では `None`。
    pub(super) query_counter: Option<QueryCounter>,
    /// `glGetQueryObjectui64v`。GLES の context では `None`。
    pub(super) get_query_object_ui64v: Option<GetQueryObjectui64v>,
    /// `glGetQueryObjectuiv`。
    pub(super) get_query_object_uiv: GetQueryObjectuiv,
    /// `glMemoryBarrier`。GL 4.2 以上、GLES 3.1 以上に在る。それより古い context では `None`。
    pub(super) memory_barrier: Option<MemoryBarrier>,
}

impl FunctionPointers {
    /// `kind` の物の名前を作る関数と、消す関数。
    fn names(&self, kind: ObjectKind) -> (GenNames, DeleteNames) {
        match kind {
            ObjectKind::VertexArray => (self.gen_vertex_arrays, self.delete_vertex_arrays),
            ObjectKind::Buffer => (self.gen_buffers, self.delete_buffers),
            ObjectKind::Framebuffer => (self.gen_framebuffers, self.delete_framebuffers),
            ObjectKind::Texture => (self.gen_textures, self.delete_textures),
            ObjectKind::Renderbuffer => (self.gen_renderbuffers, self.delete_renderbuffers),
            ObjectKind::Sampler => (self.gen_samplers, self.delete_samplers),
            ObjectKind::Query => (self.gen_queries, self.delete_queries),
        }
    }

    /// `call` の関数。
    fn binding(&self, call: BindCall) -> BindBuffer {
        match call {
            BindCall::Buffer => self.bind_buffer,
            BindCall::Texture => self.bind_texture,
            BindCall::Renderbuffer => self.bind_renderbuffer,
        }
    }

    /// `call` の関数。無ければ `None`。
    fn multisample(&self, call: Multisample) -> Option<TexMultisample> {
        match call {
            Multisample::Storage => self.tex_storage_2d_multisample,
            Multisample::Image => self.tex_image_2d_multisample,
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

    /// `call` の関数。
    fn sending(&self, call: SendCall) -> Option<WithoutArguments> {
        match call {
            SendCall::Flush => Some(self.flush),
            SendCall::Finish => Some(self.finish),
            SendCall::PopDebugGroup => self.pop_debug_group,
        }
    }

    /// `status` を答える関数。
    fn status(&self, status: Status) -> GetStatus {
        match status {
            Status::Compile => self.get_shaderiv,
            Status::Link => self.get_programiv,
        }
    }

    /// `log` を答える関数。
    fn info_log(&self, log: InfoLog) -> GetInfoLog {
        match log {
            InfoLog::Shader => self.get_shader_info_log,
            InfoLog::Program => self.get_program_info_log,
        }
    }
}

/// 呼べることが保証された GL の関数の表。呼ぶには `Current` が要る。
#[derive(Debug)]
pub(super) struct Functions(FunctionPointers, u64);

/// 次に作る関数の表の識別子。表ごとに重ならない。
static NEXT_TABLE_ID: AtomicU64 = AtomicU64::new(0);

impl Functions {
    /// 関数ポインタの組から表を作る。
    ///
    /// # Safety
    ///
    /// どのポインタも、欄の名前の GL の関数（GL 3.1 または GLES 3.0 以上。`fence_sync`・`get_synciv`・`client_wait_sync`・`delete_sync` は
    /// GL 3.2 または GLES 3.0 以上、`gen_samplers`・`sampler_parameteri`・`sampler_parameterfv`・`delete_samplers` は
    /// GL 3.3 または GLES 3.0 以上。`buffer_storage` は拡張の関数）を指し、この値が在る間は読み込まれたままであること。
    /// `Option` の欄を `Some` にするのは、context がその関数を持つときだけ。
    pub(super) unsafe fn new(pointers: FunctionPointers) -> Self {
        // 値が重ならないことだけが要るので、順序は要らない。
        Self(pointers, NEXT_TABLE_ID.fetch_add(1, Ordering::Relaxed))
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
    /// - 同じ `functions` で作る印は、どれも同じ context の印であること（sync を渡してよい印を、表で見分ける）。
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

    /// `object` に名前を付ける。関数が無い context では、GL を呼ばずに `Err` を返す。
    ///
    /// 長さの上限は見ない。GL が受けない名前と相手は `error` にだけ出る。
    pub(super) fn set_object_label(
        &self,
        object: Named<'_>,
        label: &CStr,
    ) -> Result<(), MissingFunction> {
        let (identifier, name) = object.parts();
        match &self.calls {
            Calls::Driver(functions) => {
                let object_label = functions.0.object_label.ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）。`label` は呼び出しの間だけ有効な NUL 終端の文字列で、
                // 長さ -1 は NUL まで読むことを指し、GL は呼び出しの中で写し終える。
                unsafe { object_label(identifier, name, -1, label.as_ptr()) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{identifier:#06X} {name} {label:?}");
                simulated_call(simulation, GlCall::ObjectLabel, args);
            }
        }
        Ok(())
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
                    if name == IntegerName::QUERY_BUFFER_BINDING {
                        simulated_result_buffer(simulation, values)
                    } else if name == IntegerName::PIXEL_UNPACK_BUFFER_BINDING {
                        simulated_binding(simulation, Target::PixelUnpack)
                    } else {
                        values.integer(name)
                    }
                })
                .unwrap_or(0),
        }
    }

    /// 1 回の dispatch で `axis` の向きに指定できる workgroup の数の上限（`GL_MAX_COMPUTE_WORK_GROUP_COUNT`）を読む。
    /// ドライバーが値を書かなかったときは 0。
    ///
    /// compute を持たない context では GL のエラーになる。エラーは読まず、値も直さない。呼び手は、エラーを読み、
    /// 0 以下の値を上限として使わないこと。
    pub(super) fn max_compute_work_group_count(&self, axis: WorkGroupAxis) -> i32 {
        let index = axis as u32;
        match &self.calls {
            Calls::Driver(functions) => {
                let mut value = 0;
                // SAFETY: context は current（`Current::new` の条件）。渡す名前は固定で、番号ごとに値を 1 つだけ書く。
                // 番号は型で 0・1・2 に限る。`value` は呼び出しの間だけ書かれる 1 つの `i32`。
                unsafe {
                    (functions.0.get_integeri_v)(
                        GL_MAX_COMPUTE_WORK_GROUP_COUNT,
                        index,
                        &raw mut value,
                    );
                }
                value
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{GL_MAX_COMPUTE_WORK_GROUP_COUNT:#06X} {index}");
                simulation
                    .answer(Call::Gl(GlCall::GetIntegeriV), args)
                    .map_or(0, |value| {
                        i32::try_from(value).expect("a simulated limit fits in i32")
                    })
            }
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
        self.pixel_store(name as u32, bytes, &format_args!("{name:?}"));
    }

    /// `glPixelStorei`。`label` は模擬の記録にだけ使う名前。
    ///
    /// `UNPACK_*` は GL が元から読む範囲を変えるので、この module の外からは `set_pixel_alignment` しか通さない。
    fn pixel_store(&self, name: u32, value: i32, label: &std::fmt::Arguments<'_>) {
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
            Calls::Driver(functions) => unsafe {
                let _ = label;
                (functions.0.pixel_storei)(name, value);
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                simulated_call(simulation, GlCall::PixelStorei, format!("{label}={value}"));
            }
        }
    }

    /// 束縛したテクスチャの `region` へ、非圧縮の画素を書く。
    ///
    /// - `source` が `strides` の並びで読まれる長さに足りなければ、GL を呼ばずに `Err` を返す。
    /// - `GL_PIXEL_UNPACK_BUFFER` と `UNPACK_*` の扱いは `unpacking` のとおり。
    /// - 大きさの外、形式の合わない組は、GL のエラーになるだけで、`error` にだけ出る。
    pub(super) fn write_texture_pixels(
        &self,
        region: Region,
        pixels: Pixels,
        source: Unpack<'_>,
        strides: Strides,
    ) -> Result<(), UnpackRefused> {
        let texel = pixels.texel_bytes().ok_or(UnpackRefused)?;
        let [width, height] = region.size;
        let depth = region.layers.map_or(1, |[_, depth]| depth);
        // `UNPACK_IMAGE_HEIGHT` は、3 次元の命令だけが読む。
        let strides = Strides {
            image_height: region.layers.map_or(0, |_| strides.image_height),
            ..strides
        };
        let needed = unpacked_len([width, height, depth], texel, strides).ok_or(UnpackRefused)?;
        let Pixels {
            external,
            data_type,
        } = pixels;
        let Region {
            target,
            level,
            origin: [x, y],
            layers,
            ..
        } = region;
        self.unpacking(source, needed, strides, |pointer, _data| {
            match &self.calls {
                Calls::Driver(functions) => {
                    if let Some([z, depth]) = layers {
                        // SAFETY: context は current（`Current::new` の条件）。`pointer` は `unpacking` が用意した元で、
                        // 束縛が 0 なら `needed` バイト以上を読めるスライスの先頭、束縛があるならバッファの中の位置。GL が
                        // 読むのは、ここで渡す大きさと `unpacking` が設定した `UNPACK_*` で決まる `needed` バイトまで
                        // （`unpacked_len`）。`UNPACK_SKIP_*` はこの module が変えないので 0。GL は呼び出しの中で写し終える。
                        unsafe {
                            (functions.0.tex_sub_image_3d)(
                                target, level, x, y, z, width, height, depth, external, data_type,
                                pointer,
                            );
                        }
                    } else {
                        // SAFETY: 上の `tex_sub_image_3d` と同じ。
                        unsafe {
                            (functions.0.tex_sub_image_2d)(
                                target, level, x, y, width, height, external, data_type, pointer,
                            );
                        }
                    }
                }
                #[cfg(test)]
                Calls::Simulated { simulation, .. } => {
                    let call = match layers {
                        Some(_) => GlCall::TexSubImage3D,
                        None => GlCall::TexSubImage2D,
                    };
                    let read = match _data {
                        Some(data) => {
                            let read =
                                simulated_texels(data, [width, height, depth], texel, strides);
                            format!("{read:?}")
                        }
                        None => format!("offset={}", pointer.addr()),
                    };
                    let region = simulated_region(region);
                    let args = format!("{region} {external:#06X} {data_type:#06X} {read}");
                    simulated_call(simulation, call, args);
                }
            }
        })
    }

    /// 束縛した圧縮のテクスチャの `region` へ、`image_size` バイトのブロックを詰めて渡して書く。
    ///
    /// - `source` が `image_size` バイトを持たなければ、GL を呼ばずに `Err` を返す。
    /// - 大きさと合わない `image_size` は、GL のエラーになるだけで、`error` にだけ出る。
    pub(super) fn write_compressed_texture(
        &self,
        region: Region,
        internal: u32,
        source: Unpack<'_>,
        image_size: i32,
    ) -> Result<(), UnpackRefused> {
        let needed = u64::try_from(image_size).map_err(|_| UnpackRefused)?;
        let [width, height] = region.size;
        let Region {
            target,
            level,
            origin: [x, y],
            layers,
            ..
        } = region;
        let strides = Strides::default();
        self.unpacking(source, needed, strides, |pointer, _data| {
            match &self.calls {
                Calls::Driver(functions) => {
                    if let Some([z, depth]) = layers {
                        // SAFETY: context は current（`Current::new` の条件）。`pointer` は `unpacking` が用意した元で、
                        // 束縛が 0 なら `image_size` バイト以上を読めるスライスの先頭、束縛があるならバッファの中の位置。
                        // `UNPACK_ROW_LENGTH`・`UNPACK_IMAGE_HEIGHT` は 0 で、圧縮のブロックの設定はこの module が変えない
                        // ので 0。GL が読むのは `image_size` バイトまでで、呼び出しの中で写し終える。
                        unsafe {
                            (functions.0.compressed_tex_sub_image_3d)(
                                target, level, x, y, z, width, height, depth, internal, image_size,
                                pointer,
                            );
                        }
                    } else {
                        // SAFETY: 上の `compressed_tex_sub_image_3d` と同じ。
                        unsafe {
                            (functions.0.compressed_tex_sub_image_2d)(
                                target, level, x, y, width, height, internal, image_size, pointer,
                            );
                        }
                    }
                }
                #[cfg(test)]
                Calls::Simulated { simulation, .. } => {
                    let call = match layers {
                        Some(_) => GlCall::CompressedTexSubImage3D,
                        None => GlCall::CompressedTexSubImage2D,
                    };
                    let read = match _data {
                        Some(data) => format!("{:?}", &data[..needed as usize]),
                        None => format!("offset={}", pointer.addr()),
                    };
                    let region = simulated_region(region);
                    let args = format!("{region} {internal:#06X} size={image_size} {read}");
                    simulated_call(simulation, call, args);
                }
            }
        })
    }

    /// テクスチャへ書く呼び出し `write` の前後で、元と `UNPACK_*` を整える。
    ///
    /// - `source` が先頭（バッファでは `offset`）から `needed` バイトを持たなければ、GL を何も呼ばずに `Err` を返す。
    /// - 元がメモリなら `GL_PIXEL_UNPACK_BUFFER` の束縛を 0 にし、`write` にスライスの先頭のポインタを渡す。
    /// - 元がバッファなら束縛し、束縛できたと GL が答えたときだけ、`write` にバッファの中の位置を渡す。終わりに解く。
    /// - `UNPACK_ALIGNMENT` は 1、`UNPACK_ROW_LENGTH`・`UNPACK_IMAGE_HEIGHT` は `strides` にし、終わりに後の 2 つを
    ///   0 へ戻す。
    /// - `write` の 2 つ目の引数は、元がメモリのときのスライス。
    fn unpacking(
        &self,
        source: Unpack<'_>,
        needed: u64,
        strides: Strides,
        write: impl FnOnce(*const c_void, Option<&[u8]>),
    ) -> Result<(), UnpackRefused> {
        let (pointer, data, buffer) = match source {
            Unpack::Memory(data) => {
                if u64::try_from(data.len()).map_err(|_| UnpackRefused)? < needed {
                    return Err(UnpackRefused);
                }
                (data.as_ptr().cast(), Some(data), None)
            }
            Unpack::Buffer {
                buffer,
                len,
                offset,
            } => {
                if offset.checked_add(needed).is_none_or(|end| end > len) {
                    return Err(UnpackRefused);
                }
                let offset = usize::try_from(offset).map_err(|_| UnpackRefused)?;
                (std::ptr::without_provenance(offset), None, Some(buffer))
            }
        };
        self.bind_buffer(Target::PixelUnpack, buffer);
        // 束縛が無いまま位置を渡すと、GL はホストの番地として読む。束縛は GL の答えで確かめる。
        let bound = buffer.is_none_or(|buffer| {
            let name = self.integer(IntegerName::PIXEL_UNPACK_BUFFER_BINDING);
            name.cast_unsigned() == buffer.0.get()
        });
        if bound {
            let row_length = &format_args!("RowLength");
            let image_height = &format_args!("ImageHeight");
            self.set_pixel_alignment(PixelAlignment::Unpack, 1);
            self.pixel_store(GL_UNPACK_ROW_LENGTH, strides.row_length, row_length);
            self.pixel_store(GL_UNPACK_IMAGE_HEIGHT, strides.image_height, image_height);
            write(pointer, data);
            self.pixel_store(GL_UNPACK_ROW_LENGTH, 0, row_length);
            self.pixel_store(GL_UNPACK_IMAGE_HEIGHT, 0, image_height);
        }
        if buffer.is_some() {
            self.bind_buffer(Target::PixelUnpack, None);
        }
        if bound { Ok(()) } else { Err(UnpackRefused) }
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
        let name = object.map(|object| object.0);
        self.bind(BindCall::Buffer, target as u32, name);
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

    /// `target` に束縛したバッファの `offset` へ、`data` の写しを書く。範囲の外なら、何も書かず `error` にだけ出る。
    pub(super) fn write_buffer(&self, target: Target, offset: i32, data: &[u8]) {
        match &self.calls {
            Calls::Driver(functions) => {
                let offset = isize::try_from(offset).expect("a GL size fits in isize");
                let size = isize::try_from(data.len()).expect("a slice length fits in isize");
                let pointer = data.as_ptr().cast();
                // SAFETY: context は current（`Current::new` の条件）。`data` は `size` バイトを読めるスライスで、GL は
                // 呼び出しの中で写し終え、ポインタを残さない。範囲がバッファの外なら、エラーになるだけで書かない。
                unsafe { (functions.0.buffer_sub_data)(target as u32, offset, size, pointer) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{:#06X} offset={offset} {data:?}", target as u32);
                simulated_call(simulation, GlCall::BufferSubData, args);
            }
        }
    }

    /// `GL_COPY_READ_BUFFER` に束縛したバッファの `offset` から、`into` の長さを読む。
    ///
    /// - 前提: バッファは対応付けをしていないこと。確保は `glBufferData` でも `glBufferStorage` でもよい。`Map` の経路は、
    ///   読みを許さない確保では対応付けが null になる。
    /// - `into` が空なら GL を呼ばない。
    /// - 戻り値: `Ok` でも GL のエラーが出ていれば `into` は使えない。呼び手はエラーを読んで確かめる。
    pub(super) fn read_buffer(
        &self,
        offset: i32,
        into: &mut [u8],
        path: ReadPath,
    ) -> Result<(), ReadFailure> {
        if into.is_empty() {
            return Ok(());
        }
        let target = Target::CopyRead as u32;
        let offset = isize::try_from(offset).expect("a GL size fits in isize");
        let length = isize::try_from(into.len()).expect("a slice length fits in isize");
        match &self.calls {
            Calls::Driver(functions) => match path {
                ReadPath::GetSubData => {
                    let read = functions.0.get_buffer_sub_data;
                    let read = read.ok_or(ReadFailure::MissingFunction)?;
                    // SAFETY: context は current（`Current::new` の条件）。`into` は `length` バイトを書ける排他の借用で、
                    // GL は呼び出しの中で書き終える。範囲がバッファの外なら、エラーになるだけで書かない。
                    unsafe { read(target, offset, length, into.as_mut_ptr().cast()) };
                }
                ReadPath::Map => {
                    // SAFETY: context は current（`Current::new` の条件）。渡すのは値だけで、受けない範囲には null が返る。
                    let mapped = unsafe {
                        (functions.0.map_buffer_range)(target, offset, length, GL_MAP_READ_BIT)
                    };
                    if mapped.is_null() {
                        return Err(ReadFailure::NullMap);
                    }
                    // SAFETY: null でない戻り値は、外すまで `length` バイトを読める対応付けの先頭。`into` は同じ長さの
                    // 排他の借用で、ドライバーのメモリと重ならない。
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            mapped.cast::<u8>(),
                            into.as_mut_ptr(),
                            into.len(),
                        );
                    }
                    // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さない。対応付けの先は、ここから後で使わない。
                    if unsafe { (functions.0.unmap_buffer)(target) } == 0 {
                        return Err(ReadFailure::Corrupted);
                    }
                }
            },
            #[cfg(test)]
            Calls::Simulated { simulation, values } => {
                // `glGetBufferSubData` は、版の文字列が GLES なら無いと答える。
                let es = values
                    .version
                    .is_some_and(|version| version.starts_with("OpenGL ES"));
                if es && matches!(path, ReadPath::GetSubData) {
                    return Err(ReadFailure::MissingFunction);
                }
                return simulated_read(simulation, offset, into, path);
            }
        }
        Ok(())
    }

    /// `GL_COPY_READ_BUFFER` に束縛したバッファの `offset` から `from` の長さを、対応付けて書き、書いた範囲を flush して外す。
    ///
    /// - 前提: バッファは対応付けをしていないこと。`glBufferStorage` の `GL_MAP_WRITE_BIT` と `GL_MAP_PERSISTENT_BIT` を持たない
    ///   バッファでは、対応付けが null になる。
    /// - 対応付けの旗は `WRITE_BACK_ACCESS` で、呼び手は変えられない。
    /// - `from` が空なら GL を呼ばない。
    /// - 戻り値: `Ok` でも GL のエラーが出ていれば、書けたとは言えない。呼び手はエラーを読んで確かめる。
    pub(super) fn write_mapped_buffer(&self, offset: i32, from: &[u8]) -> Result<(), ReadFailure> {
        if from.is_empty() {
            return Ok(());
        }
        let target = Target::CopyRead as u32;
        let offset = isize::try_from(offset).expect("a GL size fits in isize");
        let length = isize::try_from(from.len()).expect("a slice length fits in isize");
        match &self.calls {
            Calls::Driver(functions) => {
                // SAFETY: context は current（`Current::new` の条件）。渡すのは値だけで、受けない範囲には null が返る。
                let mapped = unsafe {
                    (functions.0.map_buffer_range)(target, offset, length, WRITE_BACK_ACCESS)
                };
                if mapped.is_null() {
                    return Err(ReadFailure::NullMap);
                }
                // SAFETY: null でない戻り値は、外すまで `length` バイトを書ける対応付けの先頭（`WRITE_BACK_ACCESS` は write を含む）。
                // `from` は同じ長さの借用で、ドライバーのメモリと重ならない。ドライバーのメモリは読まない。
                unsafe {
                    std::ptr::copy_nonoverlapping(from.as_ptr(), mapped.cast::<u8>(), from.len());
                }
                // SAFETY: context は current（`Current::new` の条件）。渡すのは値だけで、対応付けた範囲の全部を指す。
                unsafe { (functions.0.flush_mapped_buffer_range)(target, 0, length) };
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さない。対応付けの先は、ここから後で使わない。
                if unsafe { (functions.0.unmap_buffer)(target) } == 0 {
                    return Err(ReadFailure::Corrupted);
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                return simulated_write(simulation, offset, from);
            }
        }
        Ok(())
    }

    /// `GL_COPY_READ_BUFFER` に束縛したバッファの `from` から `size` バイトを、`target` に束縛したバッファの `offset` へ写す。
    ///
    /// どちらかの範囲の外なら、何も写さず `error` にだけ出る。
    pub(super) fn copy_to_buffer(&self, target: Target, from: i32, offset: i32, size: i32) {
        self.copy_buffer(Target::CopyRead, target, from, offset, size);
    }

    /// `from` に束縛したバッファの `read_offset` から `size` バイトを、`to` に束縛したバッファの `write_offset` へ写す。
    ///
    /// どちらかの範囲の外なら、何も写さず `error` にだけ出る。
    pub(super) fn copy_buffer(
        &self,
        from: Target,
        to: Target,
        read_offset: i32,
        write_offset: i32,
        size: i32,
    ) {
        match &self.calls {
            Calls::Driver(functions) => {
                let [read_offset, write_offset, size] = [read_offset, write_offset, size]
                    .map(|value| isize::try_from(value).expect("a GL size fits in isize"));
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、範囲の外はエラーになるだけ。
                unsafe {
                    (functions.0.copy_buffer_sub_data)(
                        from as u32,
                        to as u32,
                        read_offset,
                        write_offset,
                        size,
                    );
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                // 読む側の offset は、0 でないときだけ残す。
                let read = (read_offset != 0).then(|| format!(" from={read_offset}"));
                let args = format!(
                    "{:#06X} -> {:#06X} offset={write_offset} size={size}{}",
                    from as u32,
                    to as u32,
                    read.unwrap_or_default()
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

    /// `shader` のコンパイルの記録を返す。長くても `MESSAGE_BODY_LIMIT` バイトで、記録が無いか書かれなければ空。
    pub(super) fn shader_info_log(&self, shader: &Shader) -> String {
        self.info_log(InfoLog::Shader, shader.0)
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
    /// `shaders` が空なら、GL を呼ばずに `false`。
    pub(super) fn link_program(&self, program: &Program, shaders: &[&Shader]) -> bool {
        if shaders.is_empty() {
            return false;
        }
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

    /// `program` のリンクの記録を返す。上限と、記録が無いときの扱いは `shader_info_log` と同じ。
    pub(super) fn program_info_log(&self, program: &Program) -> String {
        self.info_log(InfoLog::Program, program.0)
    }

    /// リンクした `program` の uniform `name` の位置を返す。GL が -1 を返せば `None`。
    ///
    /// -1 は、名前の uniform が使われていないときに返る。GL のエラーのときの値は区別に使えないので、呼び手は返った値に
    /// かかわらずエラーを読んでから位置を使う。
    pub(super) fn uniform_location(&self, program: &Program, name: &CStr) -> Option<i32> {
        let location = match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。`name` は NUL 終端の文字列で、呼び出しの間生きている。
            // GL は読むだけで、ポインタを残さない。
            Calls::Driver(functions) => unsafe {
                (functions.0.get_uniform_location)(program.0.get(), name.as_ptr())
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{} {}", program.0, name.to_string_lossy());
                simulation
                    .answer(Call::Gl(GlCall::GetUniformLocation), args)
                    .map_or(-1, simulated_location)
            }
        };
        (location != -1).then_some(location)
    }

    /// `program` の storage block `name` の番号を返す。GL が `GL_INVALID_INDEX` を返せば `None`。
    /// 関数が無ければ、GL を呼ばずに `Err` を返す。
    ///
    /// GL のエラーのときの値は、在る block の番号と区別できないことがある。呼び手はエラーを読んでから番号を使う。
    pub(super) fn storage_block_index(
        &self,
        program: &Program,
        name: &CStr,
    ) -> Result<Option<u32>, MissingFunction> {
        let index = match &self.calls {
            Calls::Driver(functions) => {
                let get = functions
                    .0
                    .get_program_resource_index
                    .ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）で、この関数を持つ（`Functions::new` の条件）。
                // `name` は NUL 終端の文字列で、呼び出しの間生きている。GL は読むだけで、ポインタを残さない。
                unsafe { get(program.0.get(), GL_SHADER_STORAGE_BLOCK, name.as_ptr()) }
            }
            #[cfg(test)]
            Calls::Simulated {
                simulation, values, ..
            } => {
                if !required_version(values.version.map(str::to_owned))
                    .is_ok_and(ContextVersion::has_program_interface_query)
                {
                    return Err(MissingFunction);
                }
                let args = format!(
                    "{} {GL_SHADER_STORAGE_BLOCK:#06X} {}",
                    program.0,
                    name.to_string_lossy()
                );
                simulation
                    .answer(Call::Gl(GlCall::GetProgramResourceIndex), args)
                    .map_or(GL_INVALID_INDEX, simulated_u32)
            }
        };
        Ok((index != GL_INVALID_INDEX).then_some(index))
    }

    /// `program` の `index` の storage block が使う束縛の番号を `number` にする。関数が無ければ、GL を呼ばずに
    /// `Err` を返す。
    ///
    /// 在る block でない `index` と、上限以上の `number` は、GL のエラーになり、番号は変わらない。呼び手はエラーを
    /// 読んで確かめる。
    pub(super) fn storage_block_binding(
        &self,
        program: &Program,
        index: u32,
        number: u32,
    ) -> Result<(), MissingFunction> {
        match &self.calls {
            Calls::Driver(functions) => {
                let set = functions
                    .0
                    .shader_storage_block_binding
                    .ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）で、この関数を持つ（`Functions::new` の条件）。
                // 渡すのは整数だけで、この呼び出しで GL はホストのメモリを読み書きしない。
                unsafe { set(program.0.get(), index, number) };
            }
            #[cfg(test)]
            Calls::Simulated {
                simulation, values, ..
            } => {
                if !required_version(values.version.map(str::to_owned))
                    .is_ok_and(ContextVersion::has_storage_block_binding)
                {
                    return Err(MissingFunction);
                }
                let args = format!("{} {index} {number}", program.0);
                simulated_call(simulation, GlCall::ShaderStorageBlockBinding, args);
            }
        }
        Ok(())
    }

    /// 以後の uniform の設定と dispatch が使うプログラムを `program` にする。`None` は外す。
    ///
    /// リンクに成功していないプログラムは GL のエラーになり、前のプログラムが残る。呼び手はエラーを読んで確かめる。
    pub(super) fn use_program(&self, program: Option<&Program>) {
        let name = program.map_or(0, |program| program.0.get());
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。渡すのは整数だけで、この呼び出しで GL はホストの
            // メモリを読み書きしない。
            Calls::Driver(functions) => unsafe { (functions.0.use_program)(name) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                simulated_call(simulation, GlCall::UseProgram, name.to_string());
            }
        }
    }

    /// `buffer` の `offset` バイト目から `size` バイトを、storage の束縛の番号 `number` に束縛する。
    ///
    /// - 上限以上の `number`、負の `offset`、0 以下の `size`、整列の合わない `offset` は、GL のエラーになり、前の束縛が
    ///   残る。呼び手はエラーを読んで確かめる。
    /// - バッファの大きさを超える範囲は、束縛できることがある。シェーダーが読み書きできる範囲の条件は
    ///   `dispatch_compute` にある。
    pub(super) fn bind_storage_range(
        &self,
        number: u32,
        buffer: &Buffer,
        offset: isize,
        size: isize,
    ) {
        match &self.calls {
            Calls::Driver(functions) => {
                // SAFETY: context は current（`Current::new` の条件）。渡すのは整数だけで、この呼び出しで GL はホストの
                // メモリもバッファの中身も読み書きしない。受けない値はエラーになり、命令は無視される。`buffer` は、
                // 値で受ける `delete_buffer` で消した名前ではない（借りている間は消せない）。バッファの中身への
                // アクセスは dispatch で起き、その条件は `dispatch_compute` の呼び手が持つ。
                unsafe {
                    (functions.0.bind_buffer_range)(
                        GL_SHADER_STORAGE_BUFFER,
                        number,
                        buffer.0.get(),
                        offset,
                        size,
                    );
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!(
                    "{GL_SHADER_STORAGE_BUFFER:#06X} {number} {} {offset} {size}",
                    buffer.0
                );
                simulated_call(simulation, GlCall::BindBufferRange, args);
            }
        }
    }

    /// 使っているプログラムの、位置 `location` の `uint` の uniform を `value` にする。
    ///
    /// -1 の位置には何も書かれず、エラーにもならない。プログラムが無いときと、位置が合わないときは GL のエラーになり、
    /// 値は変わらない。呼び手はエラーを読んで確かめる。
    pub(super) fn set_uniform_u32(&self, location: i32, value: u32) {
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。渡すのは整数だけで、この呼び出しで GL はホストの
            // メモリを読み書きしない。
            Calls::Driver(functions) => unsafe { (functions.0.uniform_1ui)(location, value) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{location} {value}");
                simulated_call(simulation, GlCall::Uniform1ui, args);
            }
        }
    }

    /// 使っているプログラムの compute シェーダーを、`groups` の数の workgroup で走らせる。関数が無ければ、GL を
    /// 呼ばずに `Err` を返す。
    ///
    /// プログラムが無いときと、上限を超える数は、GL のエラーになる。
    ///
    /// # Safety
    ///
    /// GL は storage block の読み書きを束縛した範囲に収めない。呼び手は、呼び出しの時点で次を保つこと。
    ///
    /// - 使っているプログラムは、束縛した範囲と長さの uniform の内だけを読み書きする。
    /// - 使っているプログラムは、storage block と uniform のほかの資源（uniform block・atomic counter・image・sampler など）を
    ///   使わない。
    /// - そのプログラムが使う storage block の番号ごとに、生きているバッファの内に収まり、block の最小の大きさ以上の
    ///   範囲が束縛されている。
    /// - 長さの uniform の値は、その block に束縛した範囲のバイト数を超えない。
    /// - 束縛したバッファは、GL が使うことを許さない `glMapBufferRange` の対応付けの間ではない（`GL_MAP_PERSISTENT_BIT` を
    ///   持つ確保を同じ旗で対応付けている間は、使ってよい）。
    /// - `use_program`・束縛・uniform の設定の後にエラーを読み、1 つも無い（失敗した設定は、前の値を残す）。
    pub(super) unsafe fn dispatch_compute(&self, groups: [u32; 3]) -> Result<(), MissingFunction> {
        let [x, y, z] = groups;
        match &self.calls {
            Calls::Driver(functions) => {
                let dispatch = functions.0.dispatch_compute.ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）で、この関数を持つ（`Functions::new` の条件）。
                // 渡すのは整数だけ。シェーダーの読み書きが束縛した範囲の内に収まることは、呼び手の条件。
                unsafe { dispatch(x, y, z) };
            }
            #[cfg(test)]
            Calls::Simulated {
                simulation, values, ..
            } => {
                if !required_version(values.version.map(str::to_owned))
                    .is_ok_and(ContextVersion::has_compute_shaders)
                {
                    return Err(MissingFunction);
                }
                let args = format!("{x} {y} {z}");
                simulated_call(simulation, GlCall::DispatchCompute, args);
            }
        }
        Ok(())
    }

    /// 使っているプログラムの compute シェーダーを、`GL_DISPATCH_INDIRECT_BUFFER` に束縛したバッファの
    /// `offset` バイト目からの 3 つの `u32` の数の workgroup で走らせる。関数が無ければ、GL を呼ばずに `Err` を返す。
    ///
    /// プログラムや束縛が無いとき、負か 4 の倍数でない `offset`、バッファを超える読みは、GL のエラーになる。
    ///
    /// # Safety
    ///
    /// `dispatch_compute` の条件の全部（束縛の後のエラーの読みは `GL_DISPATCH_INDIRECT_BUFFER` の束縛を含む）に加えて、
    /// 呼び手は、呼び出しの時点で次を保つこと。
    ///
    /// - `GL_DISPATCH_INDIRECT_BUFFER` に生きているバッファが束縛されていて、`offset` は 0 以上の 4 の倍数で、そこから
    ///   12 バイトがそのバッファに収まる。
    /// - GL がそこから読む 3 つの数は、それぞれ `GL_MAX_COMPUTE_WORK_GROUP_COUNT` のその次元の値以下である（超えると
    ///   結果は未定義で、GL のエラーになるとは限らない）。
    /// - `dispatch_compute` の「対応付けの間ではない」の条件は、`GL_DISPATCH_INDIRECT_BUFFER` に束縛したバッファにも当たる。
    ///   persistent でない対応付けの間に GL が数を読むと、エラーになるとは限らず、結果が未定義になりうる。
    /// - GL が数を読み終わるまで、同期の無い書き込みでその値を変えない。
    /// - その数をシェーダーが書いたときは、書いた命令より後、この呼び出しより前に、そのバッファを
    ///   `GL_DISPATCH_INDIRECT_BUFFER` に束縛してから送った `GL_COMMAND_BARRIER_BIT` の barrier がある。
    pub(super) unsafe fn dispatch_compute_indirect(
        &self,
        offset: isize,
    ) -> Result<(), MissingFunction> {
        match &self.calls {
            Calls::Driver(functions) => {
                let dispatch = functions
                    .0
                    .dispatch_compute_indirect
                    .ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）で、この関数を持つ（`Functions::new` の条件）。
                // 渡すのはバッファの中の位置の整数だけで、ホストのメモリを指さない。読む数とシェーダーの読み書きの条件は、
                // 呼び手の条件。
                unsafe { dispatch(offset) };
            }
            #[cfg(test)]
            Calls::Simulated {
                simulation, values, ..
            } => {
                if !required_version(values.version.map(str::to_owned))
                    .is_ok_and(ContextVersion::has_compute_shaders)
                {
                    return Err(MissingFunction);
                }
                let args = offset.to_string();
                simulated_call(simulation, GlCall::DispatchComputeIndirect, args);
            }
        }
        Ok(())
    }

    /// プログラムを消す。
    pub(super) fn delete_program(&self, object: Program) {
        self.call_named(NamedCall::DeleteProgram, object.0);
    }

    /// 中身の無いテクスチャを作る。作れなければ `None`。
    pub(super) fn create_texture(&self) -> Option<Texture> {
        self.create(ObjectKind::Texture).map(Texture)
    }

    /// `object` を `target` に束縛する。`None` は束縛を外す。
    pub(super) fn bind_texture(&self, target: texture::Target, object: Option<&Texture>) {
        let name = object.map(|object| object.0);
        self.bind(BindCall::Texture, target as u32, name);
    }

    /// テクスチャを消す。
    pub(super) fn delete_texture(&self, object: Texture) {
        self.delete(ObjectKind::Texture, object.0);
    }

    /// 中身の無い renderbuffer を作る。作れなければ `None`。
    pub(super) fn create_renderbuffer(&self) -> Option<Renderbuffer> {
        self.create(ObjectKind::Renderbuffer).map(Renderbuffer)
    }

    /// `object` を束縛する。`None` は束縛を外す。
    pub(super) fn bind_renderbuffer(&self, object: Option<&Renderbuffer>) {
        let name = object.map(|object| object.0);
        self.bind(BindCall::Renderbuffer, GL_RENDERBUFFER, name);
    }

    /// renderbuffer を消す。
    pub(super) fn delete_renderbuffer(&self, object: Renderbuffer) {
        self.delete(ObjectKind::Renderbuffer, object.0);
    }

    /// `target` に束縛したテクスチャの、min と mag の filter を `GL_NEAREST` にする。
    pub(super) fn set_nearest_filters(&self, target: texture::Target) {
        let target = target as u32;
        for name in [GL_TEXTURE_MIN_FILTER, GL_TEXTURE_MAG_FILTER] {
            match &self.calls {
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
                Calls::Driver(functions) => unsafe {
                    (functions.0.tex_parameteri)(target, name, GL_NEAREST);
                },
                #[cfg(test)]
                Calls::Simulated { simulation, .. } => {
                    let args = format!("{target:#06X} {name:#06X}={GL_NEAREST:#06X}");
                    simulated_call(simulation, GlCall::TexParameteri, args);
                }
            }
        }
    }

    /// 作った直後の値を持つ sampler object を作る。作れなければ `None`。
    pub(super) fn create_sampler(&self) -> Option<Sampler> {
        self.create(ObjectKind::Sampler).map(Sampler)
    }

    /// `object` の項目を 1 つ設定する。束縛は要らない。受けない項目と値は `error` にだけ出る。
    pub(super) fn set_sampler(&self, object: &Sampler, setting: Setting) {
        let name = object.0.get();
        match &self.calls {
            Calls::Driver(functions) => match setting {
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
                Setting::Integer(parameter, value) => unsafe {
                    (functions.0.sampler_parameteri)(name, parameter as u32, value);
                },
                // SAFETY: context は current（`Current::new` の条件）。`FloatParameter` は、GL が読む値が 4 つ以下の項目に限られ、
                // `values` は 4 つの `f32`。GL は呼び出しの中で読み終え、ポインタを残さない。
                Setting::Float(parameter, values) => unsafe {
                    (functions.0.sampler_parameterfv)(name, parameter as u32, values.as_ptr());
                },
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let (call, args) = match setting {
                    Setting::Integer(parameter, value) => (
                        GlCall::SamplerParameteri,
                        format!("{name} {:#06X}={value:#06X}", parameter as u32),
                    ),
                    Setting::Float(parameter, values) => (
                        GlCall::SamplerParameterfv,
                        format!("{name} {:#06X}={values:?}", parameter as u32),
                    ),
                };
                simulated_call(simulation, call, args);
            }
        }
    }

    /// sampler object を消す。
    pub(super) fn delete_sampler(&self, object: Sampler) {
        self.delete(ObjectKind::Sampler, object.0);
    }

    /// query object を作る。種類は、最初に使う target で決まる。作れなければ `None`。
    pub(super) fn create_query(&self) -> Option<Query> {
        self.create(ObjectKind::Query).map(Query)
    }

    /// query object を消す。
    pub(super) fn delete_query(&self, object: Query) {
        self.delete(ObjectKind::Query, object.0);
    }

    /// `object` で `target` の問合せを始める。始められなければ `error` にだけ出る。
    pub(super) fn begin_query(&self, target: query::Target, object: &Query) {
        let (target, name) = (target as u32, object.0.get());
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。渡すのは整数だけで、ホストのメモリを指す値は無い。
            // 種類の違う名前と、始まっている間の開始は、エラーになるだけ。名前は、作った context の印にだけ渡す（`Query` の条件）。
            Calls::Driver(functions) => unsafe { (functions.0.begin_query)(target, name) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                simulated_call(
                    simulation,
                    GlCall::BeginQuery,
                    format!("{target:#06X} {name}"),
                );
            }
        }
    }

    /// `target` で始まっている問合せを終える。始まっていなければ `error` にだけ出る。
    pub(super) fn end_query(&self, target: query::Target) {
        let target = target as u32;
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。渡すのは整数だけで、始まっていない問合せの終了はエラーになるだけ。
            Calls::Driver(functions) => unsafe { (functions.0.end_query)(target) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                simulated_call(simulation, GlCall::EndQuery, format!("{target:#06X}"));
            }
        }
    }

    /// `glMemoryBarrier` が在るか。模擬は、版の文字列が持つ版なら在ると答える。
    pub(super) fn has_memory_barrier(&self) -> bool {
        match &self.calls {
            Calls::Driver(functions) => functions.0.memory_barrier.is_some(),
            #[cfg(test)]
            Calls::Simulated { values, .. } => required_version(values.version.map(str::to_owned))
                .is_ok_and(ContextVersion::has_memory_barriers),
        }
    }

    /// `capability` を有効にする。context の状態なので、外すまで残る。
    pub(super) fn enable(&self, capability: Capability) {
        match &self.calls {
            Calls::Driver(functions) => {
                // SAFETY: context は current（`Current::new` の条件）。渡すのは `Capability` の値だけで、GL はホストの
                // メモリを読み書きしない。
                unsafe { (functions.0.enable)(capability as u32) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                simulated_call(
                    simulation,
                    GlCall::Enable,
                    format!("{:#06X}", capability as u32),
                );
            }
        }
    }

    /// debug のメッセージの受け取りを、この context に登録する。`id` は受け取りの登録表の番号で、`None` は解除。
    ///
    /// GL が受け取る利用者データは番号を番地の形にしたもので、どこからも参照外ししない。
    pub(super) fn set_debug_callback(
        &self,
        id: Option<NonZeroUsize>,
    ) -> Result<(), MissingFunction> {
        let user = std::ptr::without_provenance::<c_void>(id.map_or(0, NonZeroUsize::get));
        match &self.calls {
            Calls::Driver(functions) => {
                let set = functions.0.debug_message_callback.ok_or(MissingFunction)?;
                let callback = id.map(|_| debug_message as DebugProc);
                // SAFETY: context は current（`Current::new` の条件）。`callback` は null か、`GLDEBUGPROC` と署名と
                // 呼び方が同じ `debug_message`（違えば未定義動作）。受け取りは context に 1 つで、`user` は context が持ち、
                // 呼び出しごとに渡る（KHR_debug）。`user` は番号で、GL も `debug_message` も参照外ししない。解除や破棄の
                // 後に遅れた呼び出しが残らないかは拡張の本文から確かめられないので、番号を表から外して捨てる。解除を飛ばした
                // context には登録が残るので、GL が呼びうる間はこの crate を含むライブラリが外されないことを前提にする。
                // この前提はこの crate の中では確かめられず、ライブラリを組み込む側が満たす条件になる。
                unsafe { set(callback, user) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                simulated_call(
                    simulation,
                    GlCall::DebugMessageCallback,
                    format!("{}", user.addr()),
                );
            }
        }
        Ok(())
    }

    /// これより前の shader の storage への書き込みを、`barriers` が指す後の使い方から見えるようにする。
    /// 関数が無ければ、GL を呼ばずに `Err` を返す。
    ///
    /// `barriers` は `GL_*_BARRIER_BIT` の和。知らない bit は GL のエラーになるだけ。
    pub(super) fn memory_barrier(&self, barriers: u32) -> Result<(), MissingFunction> {
        match &self.calls {
            Calls::Driver(functions) => {
                let barrier = functions.0.memory_barrier.ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）で、この関数を持つ（`Functions::new` の条件）。
                // 渡すのは整数だけで、GL はホストのメモリを読み書きしない。
                unsafe { barrier(barriers) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                if !self.has_memory_barrier() {
                    return Err(MissingFunction);
                }
                simulated_call(
                    simulation,
                    GlCall::MemoryBarrier,
                    format!("{barriers:#06X}"),
                );
            }
        }
        Ok(())
    }

    /// `glQueryCounter` が在るか。模擬は、版の文字列が GLES なら無いと答える。
    pub(super) fn has_query_counter(&self) -> bool {
        match &self.calls {
            Calls::Driver(functions) => functions.0.query_counter.is_some(),
            #[cfg(test)]
            Calls::Simulated { values, .. } => !values
                .version
                .is_some_and(|version| version.starts_with("OpenGL ES")),
        }
    }

    /// ここまでの命令を GPU が終えた時刻を、`object` に書く。関数が無ければ、GL を呼ばずに `Err` を返す。
    pub(super) fn write_timestamp(&self, object: &Query) -> Result<(), MissingFunction> {
        let (name, target) = (object.0.get(), query::Target::Timestamp as u32);
        match &self.calls {
            Calls::Driver(functions) => {
                let write = functions.0.query_counter.ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）で、この関数を持つ（`Functions::new` の条件）。
                // 渡すのは整数だけで、種類の違う名前はエラーになるだけ。名前は、作った context の印にだけ渡す（`Query` の条件）。
                unsafe { write(name, target) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                if !self.has_query_counter() {
                    return Err(MissingFunction);
                }
                simulated_call(
                    simulation,
                    GlCall::QueryCounter,
                    format!("{name} {target:#06X}"),
                );
            }
        }
        Ok(())
    }

    /// `results` の組ごとに、query の結果を `buffer` の `offset` バイト目から 8 バイトで書かせる。
    ///
    /// - `buffer` を `GL_QUERY_BUFFER` に束縛し、束縛できたと GL が答えたときだけ読み出しを呼ぶ。終わりに束縛を解く。
    /// - 関数が無い context と、束縛できない context では、読み出しを 1 回も呼ばずに `Err` を返す。
    /// - 大きさの外、始めたままの query、一度も使っていない名前には何も書かず、`error` にだけ出る。
    /// - 結果がまだ出ていなければ、書くのは後になる。呼び出しは待たない。
    pub(super) fn write_results_to_buffer(
        &self,
        buffer: &Buffer,
        results: &[(&Query, u32)],
    ) -> Result<(), NoResultBuffer> {
        if results.is_empty() {
            return Ok(());
        }
        let read = match &self.calls {
            Calls::Driver(functions) => functions.0.get_query_object_ui64v.is_some(),
            #[cfg(test)]
            Calls::Simulated { values, .. } => !values
                .version
                .is_some_and(|version| version.starts_with("OpenGL ES")),
        };
        if !read {
            return Err(NoResultBuffer);
        }
        self.bind_buffer(Target::Query, Some(buffer));
        // 束縛が無いまま読むと、GL は offset をホストの番地として書く。束縛は GL の答えで確かめる。
        let bound = self
            .integer(IntegerName::QUERY_BUFFER_BINDING)
            .cast_unsigned()
            == buffer.0.get();
        if bound {
            for &(query, offset) in results {
                let name = query.0.get();
                match &self.calls {
                    Calls::Driver(functions) => {
                        let read = functions
                            .0
                            .get_query_object_ui64v
                            .expect("the function was checked above");
                        let offset = std::ptr::without_provenance_mut(offset as usize);
                        // SAFETY: context は current（`Current::new` の条件）で、この関数を持つ（`Functions::new` の条件）。
                        // この呼び出しの前に `GL_QUERY_BUFFER` へ `buffer` が束縛できたことを確かめ、間に束縛を変える
                        // 呼び出しは無い（順番はこのスレッドが持つ）。束縛がある間、GL は最後の引数をバッファの中の
                        // offset として扱い、ホストのメモリには書かない。大きさの外はエラーになるだけ。
                        unsafe { read(name, GL_QUERY_RESULT, offset) };
                    }
                    #[cfg(test)]
                    Calls::Simulated { simulation, .. } => simulated_call(
                        simulation,
                        GlCall::GetQueryObjectui64v,
                        format!("{name} offset={offset}"),
                    ),
                }
            }
        }
        self.bind_buffer(Target::Query, None);
        if bound { Ok(()) } else { Err(NoResultBuffer) }
    }

    /// `object` の結果を CPU 側へ読む。結果が出るまで戻らない。
    ///
    /// - 64 ビットで読む関数の無い context では、32 ビットの値を広げる。
    /// - GL がエラーにした query は 0 で、理由は `error` にだけ出る。
    /// - `GL_QUERY_BUFFER` に束縛していないこと。束縛があると、値を読めず 0 になる。
    pub(super) fn query_result(&self, object: &Query) -> u64 {
        let name = object.0.get();
        match &self.calls {
            Calls::Driver(functions) => {
                if let Some(read) = functions.0.get_query_object_ui64v {
                    let mut value = 0_u64;
                    // SAFETY: context は current（`Current::new` の条件）で、この関数を持つ（`Functions::new` の条件）。
                    // `value` は呼び出しの間だけ書かれる 1 つの `u64`。`GL_QUERY_BUFFER` に束縛があるときは、GL は
                    // ポインタをバッファの中の offset とし、範囲の外のエラーになるだけで、ホストのメモリには書かない。
                    unsafe { read(name, GL_QUERY_RESULT, &raw mut value) };
                    value
                } else {
                    let mut value = 0_u32;
                    // SAFETY: context は current（`Current::new` の条件）。`value` は呼び出しの間だけ書かれる 1 つの
                    // `u32`。束縛があるときの扱いは、上と同じ。
                    unsafe {
                        (functions.0.get_query_object_uiv)(name, GL_QUERY_RESULT, &raw mut value)
                    };
                    u64::from(value)
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, values } => {
                let es = values
                    .version
                    .is_some_and(|version| version.starts_with("OpenGL ES"));
                let call = if es {
                    GlCall::GetQueryObjectuiv
                } else {
                    GlCall::GetQueryObjectui64v
                };
                let value = simulation
                    .answer(Call::Gl(call), name.to_string())
                    .unwrap_or(0);
                if es {
                    u64::from(simulated_u32(value))
                } else {
                    value
                }
            }
        }
    }

    /// 束縛した renderbuffer を確保する。`samples` が在れば、その標本数にする。
    ///
    /// この関数と下の確保は、どれも失敗が `error` にだけ出て、中身を決めない。
    pub(super) fn allocate_renderbuffer(
        &self,
        samples: Option<i32>,
        internal: u32,
        size: [i32; 2],
    ) -> Result<(), MissingFunction> {
        if let Some(samples) = samples {
            let call = CountedCall::RenderbufferStorageMultisample;
            return self.allocate_counted(call, GL_RENDERBUFFER, samples, internal, size);
        }
        let [width, height] = size;
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
            Calls::Driver(functions) => unsafe {
                (functions.0.renderbuffer_storage)(GL_RENDERBUFFER, internal, width, height);
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{GL_RENDERBUFFER:#06X} {internal:#06X} {width}x{height}");
                simulated_call(simulation, GlCall::RenderbufferStorage, args);
            }
        }
        Ok(())
    }

    /// `glTexStorage2D` と `glTexStorage3D` が在るか。
    pub(super) fn has_texture_storage(&self) -> bool {
        match &self.calls {
            Calls::Driver(functions) => {
                functions.0.tex_storage_2d.is_some() && functions.0.tex_storage_3d.is_some()
            }
            #[cfg(test)]
            Calls::Simulated { .. } => true,
        }
    }

    /// `call` の関数が在るか。
    pub(super) fn has_multisample(&self, call: Multisample) -> bool {
        match &self.calls {
            Calls::Driver(functions) => functions.0.multisample(call).is_some(),
            #[cfg(test)]
            Calls::Simulated { .. } => true,
        }
    }

    /// `target` に束縛したテクスチャの全部の段を、1 回で確保する。
    ///
    /// 要る関数が無ければ、GL を呼ばずに `Err` を返す。
    pub(super) fn allocate_texture_storage(
        &self,
        target: texture::Target,
        levels: i32,
        internal: u32,
        [width, height, depth]: [i32; 3],
    ) -> Result<(), MissingFunction> {
        if !target.is_layered() {
            let size = [width, height];
            return self.allocate_counted(
                CountedCall::TexStorage2d,
                target as u32,
                levels,
                internal,
                size,
            );
        }
        let target = target as u32;
        match &self.calls {
            Calls::Driver(functions) => {
                let storage = functions.0.tex_storage_3d.ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
                unsafe { storage(target, levels, internal, width, height, depth) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args =
                    format!("{target:#06X} {levels} {internal:#06X} {width}x{height}x{depth}");
                simulated_call(simulation, GlCall::TexStorage3D, args);
            }
        }
        Ok(())
    }

    /// `target` に束縛したテクスチャの画像を 1 枚、中身を渡さずに確保する。
    ///
    /// `image.target` は、cube では面の番号、ほかは `target` と同じ。
    pub(super) fn allocate_texture_image(
        &self,
        target: texture::Target,
        image: Image,
        internal: u32,
        pixels: Pixels,
    ) {
        let [width, height, depth] = image.size;
        let Pixels {
            external,
            data_type,
        } = pixels;
        match &self.calls {
            Calls::Driver(functions) => {
                // GL の番号は `i32` に入る。この 2 つの関数だけが、内部の形式を符号つきで受ける。
                let internal = internal.cast_signed();
                if target.is_layered() {
                    // SAFETY: context は current（`Current::new` の条件）。中身は null で、GL はホストのメモリを読まない。
                    // `GL_PIXEL_UNPACK_BUFFER` に束縛があれば位置 0 と読まれるが、範囲は GL が確かめ、外れはエラーになるだけ。
                    unsafe {
                        (functions.0.tex_image_3d)(
                            image.target,
                            image.level,
                            internal,
                            width,
                            height,
                            depth,
                            0,
                            external,
                            data_type,
                            std::ptr::null(),
                        );
                    }
                } else {
                    // SAFETY: 上の `tex_image_3d` と同じ。
                    unsafe {
                        (functions.0.tex_image_2d)(
                            image.target,
                            image.level,
                            internal,
                            width,
                            height,
                            0,
                            external,
                            data_type,
                            std::ptr::null(),
                        );
                    }
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let (call, depth) = if target.is_layered() {
                    (GlCall::TexImage3D, format!("x{depth}"))
                } else {
                    (GlCall::TexImage2D, String::new())
                };
                let args = format!(
                    "{:#06X} {} {internal:#06X} {width}x{height}{depth} {external:#06X} {data_type:#06X}",
                    image.target, image.level
                );
                simulated_call(simulation, call, args);
            }
        }
    }

    /// `GL_TEXTURE_2D_MULTISAMPLE` に束縛したテクスチャを確保する。標本の位置は固定する。
    ///
    /// `call` の関数が無ければ、GL を呼ばずに `Err` を返す。
    pub(super) fn allocate_multisampled(
        &self,
        call: Multisample,
        samples: i32,
        internal: u32,
        [width, height]: [i32; 2],
    ) -> Result<(), MissingFunction> {
        let target = texture::Target::D2Multisample as u32;
        match &self.calls {
            Calls::Driver(functions) => {
                let allocate = functions.0.multisample(call).ok_or(MissingFunction)?;
                let fixed = FIXED_SAMPLE_LOCATIONS;
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
                unsafe { allocate(target, samples, internal, width, height, fixed) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match call {
                    Multisample::Storage => GlCall::TexStorage2DMultisample,
                    Multisample::Image => GlCall::TexImage2DMultisample,
                };
                let args = format!(
                    "{target:#06X} {samples} {internal:#06X} {width}x{height} fixed={FIXED_SAMPLE_LOCATIONS}"
                );
                simulated_call(simulation, call, args);
            }
        }
        Ok(())
    }

    /// 数と 2 次元の大きさで確保する `call` を呼ぶ。関数が無ければ、GL を呼ばずに `Err` を返す。
    fn allocate_counted(
        &self,
        call: CountedCall,
        target: u32,
        count: i32,
        internal: u32,
        [width, height]: [i32; 2],
    ) -> Result<(), MissingFunction> {
        match &self.calls {
            Calls::Driver(functions) => {
                let allocate = match call {
                    CountedCall::TexStorage2d => {
                        functions.0.tex_storage_2d.ok_or(MissingFunction)?
                    }
                    CountedCall::RenderbufferStorageMultisample => {
                        functions.0.renderbuffer_storage_multisample
                    }
                };
                // SAFETY: context は current（`Current::new` の条件）。ポインタは渡さず、受けない値はエラーになるだけ。
                unsafe { allocate(target, count, internal, width, height) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match call {
                    CountedCall::TexStorage2d => GlCall::TexStorage2D,
                    CountedCall::RenderbufferStorageMultisample => {
                        GlCall::RenderbufferStorageMultisample
                    }
                };
                let args = format!("{target:#06X} {count} {internal:#06X} {width}x{height}");
                simulated_call(simulation, call, args);
            }
        }
        Ok(())
    }

    /// `call` で `name` を `target` に束縛する。`None` は束縛を外す。
    fn bind(&self, call: BindCall, target: u32, name: Option<NonZeroU32>) {
        let name = name.map_or(0, NonZeroU32::get);
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。渡すのは整数だけで、ホストのメモリを指す値は無い。
            // 名前は、作った context の印にだけ渡す（`Buffer`・`Texture`・`Renderbuffer` の条件。型では防がない）。
            Calls::Driver(functions) => unsafe { functions.0.binding(call)(target, name) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match call {
                    BindCall::Buffer => GlCall::BindBuffer,
                    BindCall::Texture => GlCall::BindTexture,
                    BindCall::Renderbuffer => GlCall::BindRenderbuffer,
                };
                simulated_call(simulation, call, format!("{target:#06X} {name}"));
            }
        }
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
        (!name.is_null()).then(|| SyncObject {
            name: AtomicPtr::new(name),
            owner: self.context_id(),
        })
    }

    /// 印の context の識別子。同じ関数の表で作った印は同じ値。模擬の印は、模擬 1 つにつき 1 つ。
    pub(super) fn context_id(&self) -> u64 {
        match &self.calls {
            Calls::Driver(functions) => functions.1,
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => std::ptr::from_ref(*simulation).addr() as u64,
        }
    }

    /// `object` より前の命令が完了したか。待たない。ドライバーが値を書かなければ、完了していないとする。
    ///
    /// 違う context の sync は、GL を呼ばずに `None`。
    /// context が失われた後は、完了していなくても真になりうる。そのことは `error` に出る。
    pub(super) fn sync_signaled(&self, object: &SyncObject) -> Option<bool> {
        if object.owner != self.context_id() {
            return None;
        }
        let status = match &self.calls {
            Calls::Driver(functions) => {
                let mut status = 0;
                // SAFETY: context は current（`Current::new` の条件）。`object` は `create_sync` がこの context で得た名前で
                // （上で `owner` を照らした）、消す呼び出しは値で受けるので、消されていない。数は 1 で、`status` は呼び出しの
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
        Some(status == GL_SIGNALED)
    }

    /// `object` より前の命令の完了を、`timeout_ns` ナノ秒まで待つ。送っていない命令は、送らせてから待つ。
    ///
    /// - `timeout_ns` は `i32::MAX` を上限にして渡す。
    /// - 違う context の sync は、GL を呼ばずに `OtherContext`。
    /// - context が失われた後の戻り値は決まっていない。そのことは `error` に出る。
    pub(super) fn client_wait_sync(&self, object: &SyncObject, timeout_ns: u32) -> WaitStatus {
        if object.owner != self.context_id() {
            return WaitStatus::OtherContext;
        }
        let timeout = u64::from(timeout_ns.min(i32::MAX.unsigned_abs()));
        let status = match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。`object` は `create_sync` がこの context で得た名前で
            // （上で `owner` を照らした）、消す呼び出しは値で受けるので、呼び出しの間は消されない。旗は
            // `glClientWaitSync` が受ける唯一の値で、ポインタはほかに渡さない。
            Calls::Driver(functions) => unsafe {
                (functions.0.client_wait_sync)(object.name(), GL_SYNC_FLUSH_COMMANDS_BIT, timeout)
            },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => simulation
                .answer(
                    Call::Gl(GlCall::ClientWaitSync),
                    format!("{} {timeout}", object.name().addr()),
                )
                .map_or(GL_WAIT_FAILED, simulated_u32),
        };
        match status {
            GL_ALREADY_SIGNALED | GL_CONDITION_SATISFIED => WaitStatus::Signaled,
            GL_TIMEOUT_EXPIRED => WaitStatus::TimedOut,
            GL_WAIT_FAILED => WaitStatus::Failed,
            other => WaitStatus::Unexpected(other),
        }
    }

    /// sync を消す。GPU が完了を知らせていない物も渡せる。消せば `None`。
    /// 違う context の sync は、GL を呼ばずに `Some` で返す。作った context の印で消せる。
    #[must_use = "a sync of another context is handed back, not deleted"]
    pub(super) fn delete_sync(&self, object: SyncObject) -> Option<SyncObject> {
        if object.owner != self.context_id() {
            return Some(object);
        }
        match &self.calls {
            // SAFETY: context は current（`Current::new` の条件）。`object` は `create_sync` がこの context で得た名前で
            // （上で `owner` を照らした）、消す呼び出しはここだけなので、消されていない。値で受けたのでこの後は使われない。
            Calls::Driver(functions) => unsafe { (functions.0.delete_sync)(object.name()) },
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let name = object.name().addr().to_string();
                simulated_call(simulation, GlCall::DeleteSync, name);
            }
        }
        None
    }

    /// ここまでの命令を GPU へ送り出す。完了は待たない。
    pub(super) fn flush(&self) {
        self.send(SendCall::Flush);
    }

    /// ここまでの命令が全部終わるまで、このスレッドで待つ。待つ時間に上限は無い。
    pub(super) fn finish(&self) {
        self.send(SendCall::Finish);
    }

    /// debug の組を始める関数と終える関数の両方を持つか。
    pub(super) fn has_debug_groups(&self) -> bool {
        match &self.calls {
            Calls::Driver(functions) => {
                functions.0.push_debug_group.is_some() && functions.0.pop_debug_group.is_some()
            }
            #[cfg(test)]
            Calls::Simulated { .. } => true,
        }
    }

    /// debug の組を始める。関数が無い context では、GL を呼ばずに `Err` を返す。
    ///
    /// 長さと深さの上限は見ない。GL が受けない組は `error` にだけ出て、始まらない。
    pub(super) fn push_debug_group(&self, message: &CStr) -> Result<(), MissingFunction> {
        /// `GL_DEBUG_SOURCE_APPLICATION`。
        const SOURCE: u32 = 0x824A;
        match &self.calls {
            Calls::Driver(functions) => {
                let push = functions.0.push_debug_group.ok_or(MissingFunction)?;
                // SAFETY: context は current（`Current::new` の条件）。`message` は呼び出しの間だけ有効な NUL 終端の文字列で、
                // 長さ -1 は NUL まで読むことを指し、GL は呼び出しの中で写し終える。
                unsafe { push(SOURCE, 0, -1, message.as_ptr()) };
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let args = format!("{SOURCE:#06X} {message:?}");
                simulated_call(simulation, GlCall::PushDebugGroup, args);
            }
        }
        Ok(())
    }

    /// 最後に始めた debug の組を終える。組を始められた context でだけ呼ぶ。
    pub(super) fn pop_debug_group(&self) {
        self.send(SendCall::PopDebugGroup);
    }

    /// 引数の無い `call` を呼ぶ。
    fn send(&self, call: SendCall) {
        match &self.calls {
            Calls::Driver(functions) => {
                if let Some(function) = functions.0.sending(call) {
                    // SAFETY: context は current（`Current::new` の条件）。引数も返る値も無く、ホストのメモリを指す値を渡さない。
                    unsafe { function() }
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match call {
                    SendCall::Flush => GlCall::Flush,
                    SendCall::Finish => GlCall::Finish,
                    SendCall::PopDebugGroup => GlCall::PopDebugGroup,
                };
                simulated_call(simulation, call, String::new());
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

    /// `name` の `log` を返す。上限と、記録が無いときの扱いは `shader_info_log` にある。
    fn info_log(&self, log: InfoLog, name: NonZeroU32) -> String {
        // 終端の NUL の分を 1 バイト足す。
        let mut buffer = [0_u8; MESSAGE_BODY_LIMIT + 1];
        let mut reported = 0_i32;
        match &self.calls {
            Calls::Driver(functions) => {
                let Ok(capacity) = i32::try_from(buffer.len()) else {
                    return String::new();
                };
                // SAFETY: context は current（`Current::new` の条件）。`InfoLog` が選ぶのは `glGetShaderInfoLog` と
                // `glGetProgramInfoLog` だけで、引数の並びも書く範囲の決まりも同じ。在る物でない名前はエラーになるだけ。
                // `reported` は書ける `i32` を 1 つ、第 4 引数は `capacity` バイトを書ける配列の先頭を指し、どちらも
                // 呼び出しの間生きている。GL は終端を含めて `capacity` バイトより多くは書かず、ポインタを残さない。
                // 書かれない分は 0 のままで、未初期化の読みは無い。
                unsafe {
                    functions.0.info_log(log)(
                        name.get(),
                        capacity,
                        &raw mut reported,
                        buffer.as_mut_ptr().cast::<c_char>(),
                    );
                }
            }
            #[cfg(test)]
            Calls::Simulated { simulation, .. } => {
                let call = match log {
                    InfoLog::Shader => GlCall::GetShaderInfoLog,
                    InfoLog::Program => GlCall::GetProgramInfoLog,
                };
                reported = simulation
                    .answer(Call::Gl(call), name.to_string())
                    .map_or(0, |value| {
                        u32::try_from(value)
                            .expect("a length fits in u32")
                            .cast_signed()
                    });
                simulation.copy_info_log(&mut buffer);
            }
        }
        bounded_log(&buffer, reported)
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
                    ObjectKind::Texture => GlCall::GenTextures,
                    ObjectKind::Renderbuffer => GlCall::GenRenderbuffers,
                    ObjectKind::Sampler => GlCall::GenSamplers,
                    ObjectKind::Query => GlCall::GenQueries,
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
                    ObjectKind::Texture => GlCall::DeleteTextures,
                    ObjectKind::Renderbuffer => GlCall::DeleteRenderbuffers,
                    ObjectKind::Sampler => GlCall::DeleteSamplers,
                    ObjectKind::Query => GlCall::DeleteQueries,
                };
                simulated_call(simulation, call, name.to_string());
            }
        }
    }
}

/// 模擬の読み戻し。`answering` の値で `into` を埋める。対応付けの 0 は null、`glUnmapBuffer` の 0 は偽。
///
/// 失敗を差し込んだ呼び出しは、`into` に触らない（失われた context のふるまい）。
#[cfg(test)]
fn simulated_read(
    simulation: &Simulation,
    offset: isize,
    into: &mut [u8],
    path: ReadPath,
) -> Result<(), ReadFailure> {
    let args = format!("{offset} {}", into.len());
    let fill = |into: &mut [u8], value: u64| {
        into.fill(u8::try_from(value).expect("a simulated byte"));
    };
    match path {
        ReadPath::GetSubData => {
            let call = Call::Gl(GlCall::GetBufferSubData);
            if let Ok(value) = simulation.answer(call, args) {
                fill(into, value);
            }
        }
        ReadPath::Map => {
            let call = Call::Gl(GlCall::MapBufferRange);
            match simulation.answer(call, args) {
                Ok(0) | Err(_) => return Err(ReadFailure::NullMap),
                Ok(value) => fill(into, value),
            }
            let call = Call::Gl(GlCall::UnmapBuffer);
            if simulation.answer(call, "").unwrap_or(0) == 0 {
                return Err(ReadFailure::Corrupted);
            }
        }
    }
    Ok(())
}

/// 模擬の書き込み。対応付けの答えの 0 は null、`glUnmapBuffer` の答えの 0 は偽。書いた中身は flush の記録に残す。
#[cfg(test)]
fn simulated_write(simulation: &Simulation, offset: isize, from: &[u8]) -> Result<(), ReadFailure> {
    let call = Call::Gl(GlCall::MapBufferRange);
    let args = format!("{offset} {} {WRITE_BACK_ACCESS:#06X}", from.len());
    if matches!(simulation.answer(call, args), Ok(0) | Err(_)) {
        return Err(ReadFailure::NullMap);
    }
    let args = format!("0 {} {from:?}", from.len());
    simulated_call(simulation, GlCall::FlushMappedBufferRange, args);
    let call = Call::Gl(GlCall::UnmapBuffer);
    if simulation.answer(call, "").unwrap_or(0) == 0 {
        return Err(ReadFailure::Corrupted);
    }
    Ok(())
}

/// 模擬に、値を返さない呼び出しを 1 回渡す。差し込んだ失敗は記録にだけ残る。
#[cfg(test)]
fn simulated_call(simulation: &Simulation, call: GlCall, args: String) {
    let _ = simulation.call_with(Call::Gl(call), args, || ());
}

/// 模擬の `GL_QUERY_BUFFER_BINDING`。拡張を持つ context で、最後に束縛した名前。持たなければ 0。
#[cfg(test)]
fn simulated_result_buffer(simulation: &Simulation, values: &GlValues) -> i32 {
    let offered = query::RESULT_BUFFER_EXTENSIONS
        .iter()
        .any(|name| values.extensions.contains(name));
    if !offered {
        return 0;
    }
    simulated_binding(simulation, Target::Query)
}

/// 模擬の、`target` に最後に束縛した名前。
#[cfg(test)]
fn simulated_binding(simulation: &Simulation, target: Target) -> i32 {
    let target = format!("{:#06X} ", target as u32);
    simulation
        .log()
        .iter()
        .rev()
        .filter(|logged| logged.call == Call::Gl(GlCall::BindBuffer) && !logged.failed)
        .find_map(|logged| logged.args.strip_prefix(&target)?.parse().ok())
        .unwrap_or(0)
}

/// 模擬が返した値を GL の番号にする。
#[cfg(test)]
fn simulated_u32(value: u64) -> u32 {
    u32::try_from(value).expect("a simulated name or code fits in u32")
}

/// 模擬が返した値を uniform の位置にする。0 以上の `i32` か、「無い」を表す 32 bit の -1（`0xFFFF_FFFF`）だけを受ける。
#[cfg(test)]
fn simulated_location(value: u64) -> i32 {
    if value == u64::from(u32::MAX) {
        return -1;
    }
    i32::try_from(value).expect("a simulated location is -1 or fits in a non-negative i32")
}

/// 模擬が返した値を sync の名前にする。先を読み書きできるポインタではない。
#[cfg(test)]
fn simulated_sync(value: u64) -> *mut c_void {
    let address = usize::try_from(value).expect("a simulated sync fits in usize");
    std::ptr::without_provenance_mut(address)
}

/// GL が debug のメッセージを渡す関数。
///
/// 同期の出力は有効にしないので、どのスレッドからも、同時にも、メッセージを生んだ命令が戻った後にも呼ばれうる
/// （KHR_debug）。GL・EGL・WGL は呼ばない（拡張はこの中の呼び出しを未定義とする）。`user` は番号として読むだけで、
/// 番号が表に無いメッセージは捨てる。
///
/// # Safety
///
/// `message` は、null か、`length` が 0 以上ならその長さのバイトを呼び出しの間読める番地であること。
unsafe extern "system" fn debug_message(
    _source: u32,
    _kind: u32,
    _id: u32,
    severity: u32,
    length: i32,
    message: *const c_char,
    user: *const c_void,
) {
    // panic を GL の側へ出さない。
    let _ = panic::catch_unwind(|| {
        let text = match usize::try_from(length) {
            Ok(length) if !message.is_null() => {
                let length = length.min(MESSAGE_BODY_LIMIT);
                // SAFETY: null でなく、長さは負でない `length` 以下なので、この範囲は呼び出しの間読める（呼び手の条件。
                // KHR_debug は `message` を呼び出しの間だけ有効とする）。借りは、戻る前に終わる。ドライバーが渡す `length` が
                // 実際の長さかは、この crate では確かめられない。
                Some(unsafe { std::slice::from_raw_parts(message.cast::<u8>(), length) })
            }
            _ => None,
        };
        debug::deliver(user.addr(), severity, text);
    });
}

/// 試験が、GL の代わりに受け取り関数（`debug_message`）を呼ぶ口。`length` は `message` の長さを超えない。
#[cfg(test)]
pub(super) fn call_debug_callback(severity: u32, length: i32, message: Option<&[u8]>, user: usize) {
    if let (Some(message), Ok(length)) = (message, usize::try_from(length)) {
        assert!(length <= message.len());
    }
    let message = message.map_or(std::ptr::null(), |bytes| bytes.as_ptr().cast());
    // SAFETY: 呼ぶのは `debug_message` で、その条件は `message` だけ。`message` は null か、呼び出しの間生きている並びの
    // 先頭で、負でない `length` はその長さを超えない（上で照らした）。`user` は参照外しされない番号。
    unsafe {
        debug_message(
            0x8246,
            0x824C,
            1,
            severity,
            length,
            message,
            std::ptr::without_provenance(user),
        );
    }
}

/// 試験が、受け取り関数そのものを指す口。
#[cfg(test)]
pub(super) fn debug_message_callback() -> DebugProc {
    debug_message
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

/// GL が書いた記録を文字列にする。
///
/// `reported`（GL が返す、終端を除く長さ）は信じない。負なら空、上限を超えれば上限にする。長さの中に NUL が
/// あれば、最初の NUL の手前で切る。UTF-8 でないバイトは置き換え文字にし、置き換えで上限を超えた分は文字の境界で切る。
fn bounded_log(buffer: &[u8], reported: i32) -> String {
    let length = usize::try_from(reported).unwrap_or(0).min(buffer.len());
    let (written, _) = buffer.split_at(length);
    let written = written.split(|&byte| byte == 0).next().unwrap_or_default();
    let mut log = String::from_utf8_lossy(written).into_owned();
    let mut end = log.len().min(MESSAGE_BODY_LIMIT);
    while !log.is_char_boundary(end) {
        end -= 1;
    }
    log.truncate(end);
    log
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::super::buffer::DataUsage;
    use super::super::sampler::{FloatParameter, IntegerParameter};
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
        /// 立てると `map_range_of` は null を返す。
        static MAP_FAILS: Cell<bool> = const { Cell::new(false) };
        /// 立てると `unmap_of` は偽を返す。
        static CORRUPTED: Cell<bool> = const { Cell::new(false) };
        /// `info_log_of` が書く記録と、返す長さ。
        static INFO_LOG: Cell<(&'static [u8], i32)> = const { Cell::new((b"", 0)) };
        /// 書きの対応付けの先。
        static WRITTEN: Cell<[u8; 8]> = const { Cell::new([0; 8]) };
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

    /// `glObjectLabel` の模擬。受けた値と文字列を記録する。
    ///
    /// # Safety
    ///
    /// `label` は、呼び出しの間は有効な NUL 終端の文字列を指すこと。
    unsafe extern "system" fn object_label_of(
        identifier: u32,
        name: u32,
        length: i32,
        label: *const c_char,
    ) {
        // SAFETY: `Current::set_object_label` だけが呼び、生きている NUL 終端の文字列を渡す。
        let label = unsafe { CStr::from_ptr(label) };
        receive(format!("label {identifier:#06X} {name} {length} {label:?}"));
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

    /// `glBufferSubData` の模擬。受けた中身を控える。
    ///
    /// # Safety
    ///
    /// `data` は、読める `size` バイトを指すこと。
    unsafe extern "system" fn buffer_sub_data_of(
        target: u32,
        offset: isize,
        size: isize,
        data: *const c_void,
    ) {
        let size = usize::try_from(size).expect("a size is not negative");
        // SAFETY: `Current::write_buffer` だけが呼び、生きているスライスとその長さを渡す。
        let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size) };
        receive(format!("sub data {target:#06X} {offset} {bytes:?}"));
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

    /// `glGetBufferSubData` の模擬。`data` を 7 で埋める。
    ///
    /// # Safety
    ///
    /// `data` は、呼び出しの間は `size` バイトを書ける、ほかから借りられていない先を指すこと。
    unsafe extern "system" fn get_sub_data_of(
        target: u32,
        offset: isize,
        size: isize,
        data: *mut c_void,
    ) {
        receive(format!("get sub data {target:#06X} {offset} {size}"));
        let len = usize::try_from(size).expect("a size is not negative");
        // SAFETY: `Current::read_buffer` だけが呼び、長さ `size` の排他の借用を渡す。
        unsafe { data.cast::<u8>().write_bytes(7, len) };
    }

    /// 模擬の対応付けの先。
    static MAPPED: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

    extern "system" fn map_range_of(
        target: u32,
        offset: isize,
        length: isize,
        access: u32,
    ) -> *mut c_void {
        receive(format!("map {target:#06X} {offset} {length} {access:#06X}"));
        if MAP_FAILS.get() {
            return std::ptr::null_mut();
        }
        // 下の 2 つの先は 8 バイトなので、超える長さはここで止める。
        assert!(length <= 8, "the simulated mapping is 8 bytes long");
        // 書きの旗があれば、このスレッドの書ける先を返す。
        if access & 0x0002 != 0 {
            return WRITTEN.with(|written| written.as_ptr().cast());
        }
        // 呼び手は読むだけ。
        MAPPED.as_ptr().cast_mut().cast()
    }

    extern "system" fn unmap_of(target: u32) -> u8 {
        receive(format!("unmap {target:#06X}"));
        u8::from(!CORRUPTED.get())
    }

    extern "system" fn flush_of(target: u32, offset: isize, length: isize) {
        receive(format!("flush {target:#06X} {offset} {length}"));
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

    /// `glPushDebugGroup` の模擬。受けた値と文字列を記録する。
    ///
    /// # Safety
    ///
    /// `message` は、呼び出しの間は有効な NUL 終端の文字列を指すこと。
    unsafe extern "system" fn push_debug_group_of(
        source: u32,
        id: u32,
        length: i32,
        message: *const c_char,
    ) {
        // SAFETY: `Current::push_debug_group` だけが呼び、生きている NUL 終端の文字列を渡す。
        let message = unsafe { CStr::from_ptr(message) };
        receive(format!("push {source:#06X} {id} {length} {message:?}"));
    }

    /// 引数の無い関数の模擬。
    extern "system" fn without_arguments_of<const K: u32>() {
        receive(format!("send {K}"));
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

    /// `glGetShaderInfoLog`（`K` = 1）・`glGetProgramInfoLog`（`K` = 2）の模擬。`INFO_LOG` の記録を `log` へ書き、
    /// 長さを `length` へ書く。
    ///
    /// # Safety
    ///
    /// `length` は書き込める `i32` を 1 つ指し、`log` は `capacity` バイトを書き込めること。
    unsafe extern "system" fn info_log_of<const K: u32>(
        name: u32,
        capacity: i32,
        length: *mut i32,
        log: *mut c_char,
    ) {
        receive(format!("info log {K} {name} {capacity}"));
        let (text, reported) = INFO_LOG.get();
        let written = text.len().min(usize::try_from(capacity).unwrap());
        // SAFETY: `Current::info_log` だけが呼び、生きている `i32` 1 つと `capacity` バイトの配列を渡す。
        // 書くのは `capacity` 以下で、写し元は別の領域。
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), log.cast::<u8>(), written);
            length.write(reported);
        }
    }

    /// `glGetUniformLocation` の模擬。名前を記録し、`INTEGER` の値を返す。
    ///
    /// # Safety
    ///
    /// `name` は、呼び出しの間は有効な NUL 終端の文字列を指すこと。
    unsafe extern "system" fn uniform_location_of(program: u32, name: *const c_char) -> i32 {
        // SAFETY: `Current::uniform_location` だけが呼び、生きている NUL 終端の文字列を渡す。
        let name = unsafe { CStr::from_ptr(name) };
        receive(format!("uniform location {program} {name:?}"));
        INTEGER.get().unwrap_or(-1)
    }

    /// `glGetProgramResourceIndex` の模擬。名前を記録し、`INTEGER` の値を返す。
    ///
    /// # Safety
    ///
    /// `name` は、呼び出しの間は有効な NUL 終端の文字列を指すこと。
    unsafe extern "system" fn resource_index_of(
        program: u32,
        interface: u32,
        name: *const c_char,
    ) -> u32 {
        // SAFETY: `Current::storage_block_index` だけが呼び、生きている NUL 終端の文字列を渡す。
        let name = unsafe { CStr::from_ptr(name) };
        receive(format!(
            "resource index {program} {interface:#06X} {name:?}"
        ));
        INTEGER.get().unwrap_or(0).cast_unsigned()
    }

    extern "system" fn block_binding_of(program: u32, index: u32, binding: u32) {
        receive(format!("block binding {program} {index} {binding}"));
    }

    extern "system" fn bind_range_of(
        target: u32,
        index: u32,
        buffer: u32,
        offset: isize,
        size: isize,
    ) {
        receive(format!(
            "bind range {target:#06X} {index} {buffer} {offset} {size}"
        ));
    }

    extern "system" fn uniform_of(location: i32, value: u32) {
        receive(format!("uniform {location} {value}"));
    }

    extern "system" fn dispatch_of(x: u32, y: u32, z: u32) {
        receive(format!("dispatch {x} {y} {z}"));
    }

    extern "system" fn dispatch_indirect_of(offset: isize) {
        receive(format!("dispatch indirect {offset}"));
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

    extern "system" fn client_wait_sync_of(sync: *mut c_void, flags: u32, timeout: u64) -> u32 {
        receive(format!("client wait {} {flags} {timeout}", sync.addr()));
        INTEGER.get().map_or(0, i32::cast_unsigned)
    }

    extern "system" fn delete_sync_of(sync: *mut c_void) {
        receive(format!("delete sync {}", sync.addr()));
    }

    extern "system" fn begin_query_of(target: u32, name: u32) {
        receive(format!("begin query {target:#06X} {name}"));
    }

    extern "system" fn end_query_of(target: u32) {
        receive(format!("end query {target:#06X}"));
    }

    extern "system" fn query_counter_of(name: u32, target: u32) {
        receive(format!("query counter {name} {target:#06X}"));
    }

    /// `glGetQueryObjectuiv` の模擬。値は `u32` の最大。
    ///
    /// # Safety
    ///
    /// `values` は、書き込める `u32` を 1 つ指すこと。
    unsafe extern "system" fn query_uint_of(name: u32, parameter: u32, values: *mut u32) {
        receive(format!("query uint {name} {parameter:#06X}"));
        // SAFETY: `Current::query_result` だけが呼び、生きている `u32` 1 つを渡す。
        unsafe { values.write(u32::MAX) };
    }

    extern "system" fn query_result_of(name: u32, parameter: u32, values: *mut u64) {
        // 束縛がある間、`values` は番地でなくバッファの中の offset。
        receive(format!(
            "query result {name} {parameter:#06X} {}",
            values.addr()
        ));
    }

    /// `glDebugMessageCallback` の模擬。受けた関数が受け取り関数かと、利用者データを控える。
    extern "system" fn debug_callback_of(callback: Option<DebugProc>, user: *const c_void) {
        let ours = callback.map(|f| f as usize == debug_message_callback() as usize);
        receive(format!("debug callback {ours:?} {}", user.addr()));
    }

    extern "system" fn enable_of(capability: u32) {
        receive(format!("enable {capability:#06X}"));
    }

    extern "system" fn memory_barrier_of(barriers: u32) {
        receive(format!("memory barrier {barriers:#06X}"));
    }

    extern "system" fn bind_texture_of(target: u32, name: u32) {
        receive(format!("bind texture {target:#06X} {name}"));
    }

    extern "system" fn bind_renderbuffer_of(target: u32, name: u32) {
        receive(format!("bind renderbuffer {target:#06X} {name}"));
    }

    extern "system" fn tex_parameter_of(target: u32, name: u32, value: i32) {
        receive(format!("parameter {target:#06X} {name:#06X} {value:#06X}"));
    }

    extern "system" fn sampler_integer_of(sampler: u32, name: u32, value: i32) {
        receive(format!("sampler {sampler} {name:#06X} {value:#06X}"));
    }

    /// `glSamplerParameterfv` の模擬。受けた 4 つの値を控える。
    ///
    /// # Safety
    ///
    /// `values` は、読める `f32` を 4 つ指すこと。
    unsafe extern "system" fn sampler_floats_of(sampler: u32, name: u32, values: *const f32) {
        // SAFETY: `Current::set_sampler` だけが呼び、生きている `f32` 4 つの並びを渡す。
        let values = unsafe { values.cast::<[f32; 4]>().read() };
        receive(format!("sampler {sampler} {name:#06X} {values:?}"));
    }

    extern "system" fn renderbuffer_of(target: u32, internal: u32, width: i32, height: i32) {
        receive(format!(
            "renderbuffer {target:#06X} {internal:#06X} {width} {height}"
        ));
    }

    /// 数と 2 次元の大きさで確保する関数の模擬。
    extern "system" fn counted_of<const K: u32>(
        target: u32,
        count: i32,
        internal: u32,
        width: i32,
        height: i32,
    ) {
        receive(format!(
            "counted {K} {target:#06X} {count} {internal:#06X} {width} {height}"
        ));
    }

    extern "system" fn storage_3d_of(
        target: u32,
        levels: i32,
        internal: u32,
        width: i32,
        height: i32,
        depth: i32,
    ) {
        receive(format!(
            "storage 3d {target:#06X} {levels} {internal:#06X} {width} {height} {depth}"
        ));
    }

    extern "system" fn multisample_of<const K: u32>(
        target: u32,
        samples: i32,
        internal: u32,
        width: i32,
        height: i32,
        fixed_locations: u8,
    ) {
        receive(format!(
            "multisample {K} {target:#06X} {samples} {internal:#06X} {width} {height} {fixed_locations}"
        ));
    }

    extern "system" fn image_2d_of(
        target: u32,
        level: i32,
        internal: i32,
        width: i32,
        height: i32,
        border: i32,
        external: u32,
        data_type: u32,
        pixels: *const c_void,
    ) {
        assert!(pixels.is_null());
        receive(format!(
            "image 2d {target:#06X} {level} {internal:#06X} {width} {height} {border} {external:#06X} {data_type:#06X}"
        ));
    }

    extern "system" fn sub_image_2d_of(
        target: u32,
        level: i32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        external: u32,
        data_type: u32,
        pixels: *const c_void,
    ) {
        receive(format!(
            "sub 2d {target:#06X} {level} {x},{y} {width}x{height} {external:#06X} {data_type:#06X} {}",
            pixels.addr()
        ));
    }

    extern "system" fn sub_image_3d_of(
        target: u32,
        level: i32,
        x: i32,
        y: i32,
        z: i32,
        width: i32,
        height: i32,
        depth: i32,
        external: u32,
        data_type: u32,
        pixels: *const c_void,
    ) {
        receive(format!(
            "sub 3d {target:#06X} {level} {x},{y},{z} {width}x{height}x{depth} {external:#06X} {data_type:#06X} {}",
            pixels.addr()
        ));
    }

    extern "system" fn compressed_2d_of(
        target: u32,
        level: i32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        internal: u32,
        image_size: i32,
        data: *const c_void,
    ) {
        receive(format!(
            "compressed 2d {target:#06X} {level} {x},{y} {width}x{height} {internal:#06X} {image_size} {}",
            data.addr()
        ));
    }

    extern "system" fn compressed_3d_of(
        target: u32,
        level: i32,
        x: i32,
        y: i32,
        z: i32,
        width: i32,
        height: i32,
        depth: i32,
        internal: u32,
        image_size: i32,
        data: *const c_void,
    ) {
        receive(format!(
            "compressed 3d {target:#06X} {level} {x},{y},{z} {width}x{height}x{depth} {internal:#06X} {image_size} {}",
            data.addr()
        ));
    }

    extern "system" fn image_3d_of(
        target: u32,
        level: i32,
        internal: i32,
        width: i32,
        height: i32,
        depth: i32,
        border: i32,
        external: u32,
        data_type: u32,
        pixels: *const c_void,
    ) {
        assert!(pixels.is_null());
        receive(format!(
            "image 3d {target:#06X} {level} {internal:#06X} {width} {height} {depth} {border} {external:#06X} {data_type:#06X}"
        ));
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

    /// `glGetIntegeri_v` の模擬。受けた名前と番号を控え、`INTEGER` の値を `data` へ書く。
    ///
    /// # Safety
    ///
    /// `data` は、呼び出しの間は書き込み可能な、有効で適切にアラインされた `i32` を指すこと。
    unsafe extern "system" fn integer_indexed_of(name: u32, index: u32, data: *mut i32) {
        receive(format!("integer {name:#06X} {index}"));
        if let Some(value) = INTEGER.get() {
            // SAFETY: `Current::max_compute_work_group_count` だけが呼び、生きている `i32` 1 つを渡す。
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
                get_integeri_v: integer_indexed_of,
                get_error: error_of,
                pixel_storei: pixel_store_of,
                gen_vertex_arrays: generate_of::<1>,
                bind_vertex_array: bind_vertex_array_of,
                delete_vertex_arrays: delete_of::<1>,
                gen_buffers: generate_of::<2>,
                bind_buffer: bind_buffer_of,
                buffer_data: buffer_data_of,
                buffer_sub_data: buffer_sub_data_of,
                buffer_storage: storage,
                copy_buffer_sub_data: copy_buffer_of,
                delete_buffers: delete_of::<2>,
                get_buffer_sub_data: Some(get_sub_data_of),
                map_buffer_range: map_range_of,
                unmap_buffer: unmap_of,
                flush_mapped_buffer_range: flush_of,
                gen_framebuffers: generate_of::<3>,
                delete_framebuffers: delete_of::<3>,
                create_shader: create_shader_of,
                shader_source: shader_source_of,
                compile_shader: by_name_of::<1>,
                get_shaderiv: status_of::<1>,
                delete_shader: by_name_of::<2>,
                get_shader_info_log: info_log_of::<1>,
                create_program: create_program_of,
                attach_shader: attach_shader_of,
                link_program: by_name_of::<3>,
                get_programiv: status_of::<2>,
                delete_program: by_name_of::<4>,
                get_program_info_log: info_log_of::<2>,
                get_uniform_location: uniform_location_of,
                get_program_resource_index: Some(resource_index_of),
                shader_storage_block_binding: Some(block_binding_of),
                use_program: by_name_of::<5>,
                bind_buffer_range: bind_range_of,
                uniform_1ui: uniform_of,
                dispatch_compute: Some(dispatch_of),
                dispatch_compute_indirect: Some(dispatch_indirect_of),
                fence_sync: fence_sync_of,
                get_synciv: sync_status_of,
                client_wait_sync: client_wait_sync_of,
                delete_sync: delete_sync_of,
                object_label: Some(object_label_of),
                push_debug_group: Some(push_debug_group_of),
                pop_debug_group: Some(without_arguments_of::<3>),
                enable: enable_of,
                debug_message_callback: Some(debug_callback_of),
                flush: without_arguments_of::<1>,
                finish: without_arguments_of::<2>,
                gen_textures: generate_of::<4>,
                bind_texture: bind_texture_of,
                delete_textures: delete_of::<4>,
                tex_parameteri: tex_parameter_of,
                tex_image_2d: image_2d_of,
                tex_image_3d: image_3d_of,
                tex_sub_image_2d: sub_image_2d_of,
                tex_sub_image_3d: sub_image_3d_of,
                compressed_tex_sub_image_2d: compressed_2d_of,
                compressed_tex_sub_image_3d: compressed_3d_of,
                tex_storage_2d: Some(counted_of::<1>),
                tex_storage_3d: Some(storage_3d_of),
                tex_storage_2d_multisample: Some(multisample_of::<1>),
                tex_image_2d_multisample: Some(multisample_of::<2>),
                gen_renderbuffers: generate_of::<5>,
                bind_renderbuffer: bind_renderbuffer_of,
                delete_renderbuffers: delete_of::<5>,
                renderbuffer_storage: renderbuffer_of,
                renderbuffer_storage_multisample: counted_of::<2>,
                gen_samplers: generate_of::<6>,
                sampler_parameteri: sampler_integer_of,
                sampler_parameterfv: sampler_floats_of,
                delete_samplers: delete_of::<6>,
                gen_queries: generate_of::<7>,
                delete_queries: delete_of::<7>,
                begin_query: begin_query_of,
                end_query: end_query_of,
                query_counter: Some(query_counter_of),
                get_query_object_ui64v: Some(query_result_of),
                get_query_object_uiv: query_uint_of,
                memory_barrier: Some(memory_barrier_of),
            })
        }
    }

    fn driver(functions: &Functions) -> Current<'_> {
        // SAFETY: `functions` の関数は context を使わないので、current の条件も、表と context の対応の条件も要らない。
        unsafe { Current::new(functions, Box::new(Nothing)) }
    }

    const BYTES: Pixels = Pixels {
        external: 0x1908,
        data_type: 0x1401,
    };
    const FLAT: Region = Region {
        target: 0x0DE1,
        level: 1,
        origin: [2, 3],
        size: [2, 2],
        layers: None,
    };
    const LAYERED: Region = Region {
        layers: Some([4, 2]),
        ..FLAT
    };

    /// 行の長さが幅より小さい並びと、枚の高さが高さより小さい並び。画素は 4 バイトで、行も枚も 2 つ以上。
    const OVERLAPPING: [([i32; 3], Strides, u64); 2] = [
        // 行の間隔は 2*4=8、枚の間隔は 8*2=16。最後の行は 16+8=24 から、幅の 3*4=12 バイト。
        (
            [3, 2, 2],
            Strides {
                row_length: 2,
                image_height: 0,
            },
            36,
        ),
        // 行の間隔は 2*4=8、枚の間隔は 8*1=8。最後の行は 8+2*8=24 から、幅の 2*4=8 バイト。
        (
            [2, 3, 2],
            Strides {
                row_length: 0,
                image_height: 1,
            },
            32,
        ),
    ];

    #[test]
    fn a_simulated_read_with_overlapping_strides_stops_at_the_read_length() {
        for (size, strides, len) in OVERLAPPING {
            assert_eq!(unpacked_len(size, 4, strides), Some(len), "{size:?}");
            let data: Vec<u8> = (0..len).map(|index| u8::try_from(index).unwrap()).collect();
            let read = simulated_texels(&data, size, 4, strides);
            let [width, height, depth] = size.map(|value| usize::try_from(value).unwrap());
            assert_eq!(read.len(), width * height * depth * 4, "{size:?}");
            assert_eq!(read.last(), data.last(), "{size:?}");
            let short = &data[..data.len() - 1];
            let outside = std::panic::catch_unwind(|| simulated_texels(short, size, 4, strides));
            assert!(outside.is_err(), "{size:?}");
        }
    }

    #[test]
    fn the_read_length_follows_the_size_and_the_strides() {
        let packed = Strides::default();
        let padded = Strides {
            row_length: 5,
            image_height: 3,
        };
        let cases: [([i32; 3], Strides, Option<u64>); 7] = [
            ([2, 2, 1], packed, Some(16)),
            // 最後の行と最後の枚は、詰め物を読まない。
            ([2, 2, 1], padded, Some(28)),
            ([2, 2, 3], padded, Some(2 * 60 + 28)),
            ([0, 2, 1], padded, Some(0)),
            ([-1, 2, 1], packed, None),
            (
                [1, 1, 1],
                Strides {
                    row_length: -1,
                    image_height: 0,
                },
                None,
            ),
            (
                [i32::MAX, i32::MAX, i32::MAX],
                Strides {
                    row_length: i32::MAX,
                    image_height: i32::MAX,
                },
                None,
            ),
        ];
        let overlapping = OVERLAPPING.map(|(size, strides, len)| (size, strides, Some(len)));
        for (size, strides, expected) in cases.into_iter().chain(overlapping) {
            assert_eq!(
                unpacked_len(size, 4, strides),
                expected,
                "{size:?} {strides:?}"
            );
        }
    }

    #[test]
    fn a_simulated_read_of_no_texels_needs_no_data() {
        let strides = Strides {
            row_length: 3,
            image_height: 3,
        };
        for size in [[0, 2, 2], [2, 0, 2], [2, 2, 0]] {
            assert_eq!(unpacked_len(size, 4, strides), Some(0), "{size:?}");
            assert!(simulated_texels(&[], size, 4, strides).is_empty());
        }
    }

    #[test]
    fn a_driver_write_from_memory_unbinds_the_unpack_buffer_and_restores_the_strides() {
        let functions = functions();
        let gl = driver(&functions);
        let data = [0_u8; 128];
        let address = data.as_ptr().addr();
        RECEIVED.take();
        let strides = Strides {
            row_length: 4,
            image_height: 3,
        };
        let source = Unpack::Memory(&data);
        assert_eq!(
            gl.write_texture_pixels(FLAT, BYTES, source, strides),
            Ok(())
        );
        let around = |call: String, image_height: i32| {
            vec![
                "bind buffer 0x88EC 0".to_owned(),
                "pixel 0x0CF5 1".to_owned(),
                "pixel 0x0CF2 4".to_owned(),
                format!("pixel 0x806E {image_height}"),
                call,
                "pixel 0x0CF2 0".to_owned(),
                "pixel 0x806E 0".to_owned(),
            ]
        };
        let call = format!("sub 2d 0x0DE1 1 2,3 2x2 0x1908 0x1401 {address}");
        // 2 次元の命令では、`UNPACK_IMAGE_HEIGHT` を使わない。
        assert_eq!(RECEIVED.take(), around(call, 0));
        assert_eq!(
            gl.write_texture_pixels(LAYERED, BYTES, source, strides),
            Ok(())
        );
        let call = format!("sub 3d 0x0DE1 1 2,3,4 2x2x2 0x1908 0x1401 {address}");
        assert_eq!(RECEIVED.take(), around(call, 3));
    }

    #[test]
    fn a_driver_write_from_a_buffer_passes_the_offset_only_while_it_is_bound() {
        let functions = functions();
        NAME.set(10);
        let gl = driver(&functions);
        let buffer = gl.create_buffer().unwrap();
        RECEIVED.take();
        let source = Unpack::Buffer {
            buffer: &buffer,
            len: 64,
            offset: 16,
        };
        INTEGER.set(Some(12));
        let written = gl.write_compressed_texture(FLAT, 0x83F1, source, 8);
        assert_eq!(written, Ok(()));
        assert_eq!(
            RECEIVED.take(),
            [
                "bind buffer 0x88EC 12",
                "pixel 0x0CF5 1",
                "pixel 0x0CF2 0",
                "pixel 0x806E 0",
                "compressed 2d 0x0DE1 1 2,3 2x2 0x83F1 8 16",
                "pixel 0x0CF2 0",
                "pixel 0x806E 0",
                "bind buffer 0x88EC 0",
            ]
        );
        assert_eq!(
            gl.write_compressed_texture(LAYERED, 0x83F1, source, 16),
            Ok(())
        );
        let call = "compressed 3d 0x0DE1 1 2,3,4 2x2x2 0x83F1 16 16".to_owned();
        assert!(RECEIVED.take().contains(&call));
        // GL が束縛できたと答えないときは、書かせない。
        for answer in [None, Some(0), Some(13)] {
            INTEGER.set(answer);
            let strides = Strides::default();
            let written = gl.write_texture_pixels(FLAT, BYTES, source, strides);
            assert_eq!(written, Err(UnpackRefused), "{answer:?}");
            assert_eq!(
                RECEIVED.take(),
                ["bind buffer 0x88EC 12", "bind buffer 0x88EC 0"],
                "{answer:?}"
            );
        }
    }

    #[test]
    fn a_source_shorter_than_the_read_length_calls_no_gl_function() {
        let functions = functions();
        NAME.set(10);
        let gl = driver(&functions);
        let buffer = gl.create_buffer().unwrap();
        INTEGER.set(Some(12));
        RECEIVED.take();
        let data = [0_u8; 15];
        let strides = Strides::default();
        let inside = |offset, len| Unpack::Buffer {
            buffer: &buffer,
            len,
            offset,
        };
        let sources = [Unpack::Memory(&data), inside(4, 19), inside(u64::MAX, 64)];
        for source in sources {
            let written = gl.write_texture_pixels(FLAT, BYTES, source, strides);
            assert_eq!(written, Err(UnpackRefused));
            let written = gl.write_compressed_texture(FLAT, 0x83F1, source, 16);
            assert_eq!(written, Err(UnpackRefused));
        }
        let written = gl.write_compressed_texture(FLAT, 0x83F1, Unpack::Memory(&data), -1);
        assert_eq!(written, Err(UnpackRefused));
        let unknown = Pixels {
            external: 0x1908,
            data_type: 0,
        };
        let long = [0_u8; 64];
        let written = gl.write_texture_pixels(FLAT, unknown, Unpack::Memory(&long), strides);
        assert_eq!(written, Err(UnpackRefused));
        assert_eq!(RECEIVED.take(), [""; 0]);
    }

    #[test]
    fn a_simulated_write_logs_the_bytes_without_the_padding() {
        let simulation = Simulation::new();
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        // 2x2 の 1 バイトの画素。行は 3 画素分で、枚は 3 行分。9 は詰め物。
        let data = [1, 2, 9, 3, 4, 9, 9, 9, 9, 5, 6, 9, 7, 8];
        let pixels = Pixels {
            external: 0x1903,
            data_type: 0x1401,
        };
        let strides = Strides {
            row_length: 3,
            image_height: 3,
        };
        let written = gl.write_texture_pixels(LAYERED, pixels, Unpack::Memory(&data), strides);
        assert_eq!(written, Ok(()));
        let sent = simulation
            .log()
            .into_iter()
            .find(|logged| logged.call == Call::Gl(GlCall::TexSubImage3D))
            .unwrap();
        assert_eq!(
            sent.args,
            "0x0DE1 1 2,3,4 2x2x2 0x1903 0x1401 [1, 2, 3, 4, 5, 6, 7, 8]"
        );
    }

    #[test]
    fn driver_reads_fill_the_slice_through_both_paths() {
        let functions = functions();
        let gl = driver(&functions);
        let mut bytes = [0; 4];
        assert_eq!(gl.read_buffer(2, &mut bytes, ReadPath::GetSubData), Ok(()));
        assert_eq!(bytes, [7; 4]);
        assert_eq!(RECEIVED.take(), ["get sub data 0x8F36 2 4"]);
        assert_eq!(gl.read_buffer(2, &mut bytes, ReadPath::Map), Ok(()));
        assert_eq!(bytes, [1, 2, 3, 4]);
        assert_eq!(RECEIVED.take(), ["map 0x8F36 2 4 0x0001", "unmap 0x8F36"]);

        CORRUPTED.set(true);
        let result = gl.read_buffer(0, &mut bytes, ReadPath::Map);
        assert_eq!(result, Err(ReadFailure::Corrupted));
        CORRUPTED.set(false);
        RECEIVED.take();
        MAP_FAILS.set(true);
        let mut kept = [9; 4];
        let result = gl.read_buffer(0, &mut kept, ReadPath::Map);
        assert_eq!((result, kept), (Err(ReadFailure::NullMap), [9; 4]));
        assert_eq!(RECEIVED.take(), ["map 0x8F36 0 4 0x0001"]);
        MAP_FAILS.set(false);
    }

    #[test]
    fn a_driver_write_maps_copies_flushes_and_unmaps() {
        let functions = functions();
        let gl = driver(&functions);
        assert_eq!(gl.write_mapped_buffer(8, &[5, 6, 7]), Ok(()));
        assert_eq!(WRITTEN.get(), [5, 6, 7, 0, 0, 0, 0, 0]);
        assert_eq!(
            RECEIVED.take(),
            ["map 0x8F36 8 3 0x0052", "flush 0x8F36 0 3", "unmap 0x8F36"]
        );
        assert_eq!(gl.write_mapped_buffer(8, &[]), Ok(()));
        assert_eq!(RECEIVED.take(), Vec::<String>::new());
        CORRUPTED.set(true);
        let result = gl.write_mapped_buffer(0, &[9]);
        assert_eq!(result, Err(ReadFailure::Corrupted));
        CORRUPTED.set(false);
        RECEIVED.take();
        MAP_FAILS.set(true);
        let result = gl.write_mapped_buffer(0, &[1]);
        assert_eq!(result, Err(ReadFailure::NullMap));
        assert_eq!(RECEIVED.take(), ["map 0x8F36 0 1 0x0052"]);
        assert_eq!(WRITTEN.get()[0], 9);
        MAP_FAILS.set(false);
    }

    #[test]
    fn driver_reads_of_nothing_or_without_the_function_call_no_gl() {
        let mut functions = functions();
        functions.0.get_buffer_sub_data = None;
        let gl = driver(&functions);
        for path in [ReadPath::GetSubData, ReadPath::Map] {
            assert_eq!(gl.read_buffer(0, &mut [], path), Ok(()));
        }
        let result = gl.read_buffer(0, &mut [0; 2], ReadPath::GetSubData);
        assert_eq!(result, Err(ReadFailure::MissingFunction));
        assert_eq!(RECEIVED.take(), Vec::<String>::new());
    }

    // GL-29
    #[test]
    fn a_driver_debug_callback_is_registered_and_released_with_the_id() {
        let mut functions = functions();
        let gl = driver(&functions);
        assert_eq!(gl.set_debug_callback(NonZeroUsize::new(7)), Ok(()));
        assert_eq!(gl.set_debug_callback(None), Ok(()));
        gl.enable(Capability::DebugOutput);
        drop(gl);
        assert_eq!(
            RECEIVED.take(),
            [
                "debug callback Some(true) 7",
                "debug callback None 0",
                "enable 0x92E0"
            ]
        );
        functions.0.debug_message_callback = None;
        let gl = driver(&functions);
        assert_eq!(
            gl.set_debug_callback(NonZeroUsize::new(7)),
            Err(MissingFunction)
        );
        drop(gl);
        assert_eq!(RECEIVED.take(), [""; 0]);
    }

    /// 受け取り関数を、新しい番号の置き場へ向けて呼び、置き場の中身を返す。
    fn received(length: i32, message: Option<&[u8]>) -> Vec<String> {
        let registration = debug::Registration::new_for_test();
        call_debug_callback(0x9146, length, message, registration.id());
        registration.drain()
    }

    // GL-29
    #[test]
    fn the_debug_callback_reads_only_a_present_message_of_a_length_that_is_not_negative() {
        let none = ["GL debug message: <none>"];
        assert_eq!(received(2, Some(b"abc")), ["GL debug message: ab"]);
        assert_eq!(received(0, Some(b"abc")), ["GL debug message: "]);
        assert_eq!(received(-1, Some(b"abc")), none);
        assert_eq!(received(5, None), none);
    }

    // GL-29
    #[test]
    fn the_debug_callback_cuts_a_message_at_the_body_limit() {
        let long = vec![b'm'; MESSAGE_BODY_LIMIT + 1];
        let length = i32::try_from(long.len()).unwrap();
        let expected = format!("GL debug message: {}", "m".repeat(MESSAGE_BODY_LIMIT));
        assert_eq!(received(length, Some(&long)), [expected]);
    }

    // GL-29
    #[test]
    fn the_debug_callback_is_safe_to_call_from_another_thread() {
        let registration = debug::Registration::new_for_test();
        let id = registration.id();
        std::thread::spawn(move || {
            call_debug_callback(0x9146, 1, Some(b"x"), id);
        })
        .join()
        .unwrap();
        assert_eq!(registration.drain(), ["GL debug message: x"]);
    }

    #[test]
    fn a_panic_in_the_delivery_does_not_leave_the_debug_callback() {
        let registration = debug::Registration::new_for_test();
        debug::FAIL_DELIVERY.set(true);
        call_debug_callback(0x9146, 1, Some(b"x"), registration.id());
        debug::FAIL_DELIVERY.set(false);
        assert_eq!(registration.drain(), [""; 0]);
    }

    #[test]
    fn driver_enable_passes_the_capability() {
        let functions = functions();
        driver(&functions).enable(Capability::FramebufferSrgb);
        assert_eq!(RECEIVED.take(), ["enable 0x8DB9"]);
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
        gl.copy_to_buffer(Target::ElementArray, 0, 4, 3);
        gl.copy_buffer(Target::CopyRead, Target::CopyWrite, 8, 4, 12);
        gl.write_buffer(Target::CopyWrite, 4, &[5, 6]);
        gl.bind_buffer(Target::Array, None);
        assert_eq!(
            RECEIVED.take(),
            [
                "bind buffer 0x8892 12",
                "storage 0x8892 2147483647 0x0141",
                "data 0x8893 null 7 0x88E1",
                "copy 0x8F36 0x8893 0 4 3",
                "copy 0x8F36 0x8F37 8 4 12",
                "sub data 0x8F37 4 [5, 6]",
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
        assert!(gl.link_program(&program, &[&vertex, &fragment]));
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

    // 渡す容量は上限に終端の 1 を足した値。返った長さの分だけを読む。
    #[test]
    fn the_driver_info_log_is_read_up_to_the_reported_length() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(21);
        let shader = gl.create_shader(ShaderStage::Compute).unwrap();
        for (reported, expected) in [(3, "0:1"), (0, ""), (-1, "")] {
            INFO_LOG.set((b"0:1 rest", reported));
            assert_eq!(gl.shader_info_log(&shader), expected, "{reported}");
        }
        assert_eq!(
            RECEIVED.take(),
            [
                "create shader 0x91B9",
                "info log 1 21 4097",
                "info log 1 21 4097",
                "info log 1 21 4097",
            ]
        );
    }

    // プログラムの記録は、プログラムの側の関数で同じように読む。
    #[test]
    fn the_driver_program_log_is_read_up_to_the_reported_length() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(23);
        let program = gl.create_program().unwrap();
        for (reported, expected) in [(3, "0:1"), (0, ""), (-1, "")] {
            INFO_LOG.set((b"0:1 rest", reported));
            assert_eq!(gl.program_info_log(&program), expected, "{reported}");
        }
        assert_eq!(
            RECEIVED.take(),
            [
                "info log 2 23 4097",
                "info log 2 23 4097",
                "info log 2 23 4097",
            ]
        );
    }

    #[test]
    fn a_simulated_program_log_is_returned_for_the_program() {
        let call = Call::Gl(GlCall::GetProgramInfoLog);
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::CreateProgram), &[23])
            .answering(call, &[3])
            .with_info_log(b"0:1 rest");
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let program = gl.create_program().unwrap();
        assert_eq!(gl.program_info_log(&program), "0:1");
        let log = simulation.log();
        let last = log.last().unwrap();
        assert_eq!((last.call, last.args.as_str()), (call, "23"));
    }

    #[test]
    fn the_driver_block_queries_pass_the_names_and_numbers() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(23);
        let program = gl.create_program().unwrap();
        INTEGER.set(Some(0));
        assert_eq!(gl.uniform_location(&program, c"n0"), Some(0));
        assert_eq!(gl.storage_block_index(&program, c"B0"), Ok(Some(0)));
        // `GL_INVALID_INDEX` と -1 は同じ 32 bit の並び。
        INTEGER.set(Some(-1));
        assert_eq!(gl.uniform_location(&program, c"n0"), None);
        assert_eq!(gl.storage_block_index(&program, c"B0"), Ok(None));
        assert_eq!(gl.storage_block_binding(&program, 2, 5), Ok(()));
        assert_eq!(
            RECEIVED.take(),
            [
                "uniform location 23 \"n0\"",
                "resource index 23 0x92E6 \"B0\"",
                "uniform location 23 \"n0\"",
                "resource index 23 0x92E6 \"B0\"",
                "block binding 23 2 5",
            ]
        );
    }

    #[test]
    fn missing_block_functions_are_told_and_call_no_gl_function() {
        let mut functions = functions();
        functions.0.get_program_resource_index = None;
        functions.0.shader_storage_block_binding = None;
        let gl = driver(&functions);
        NAME.set(23);
        let program = gl.create_program().unwrap();
        assert_eq!(
            gl.storage_block_index(&program, c"B0"),
            Err(MissingFunction)
        );
        assert_eq!(
            gl.storage_block_binding(&program, 0, 0),
            Err(MissingFunction)
        );
        assert_eq!(RECEIVED.take(), Vec::<String>::new());
    }

    #[test]
    fn simulated_block_functions_follow_the_version_of_the_context() {
        for (version, index, binding) in [
            ("3.3 (Core Profile)", false, false),
            ("4.3 (Core Profile)", true, true),
            ("OpenGL ES 3.0", false, false),
            ("OpenGL ES 3.1", true, false),
        ] {
            let mut values = SAMPLE.gl;
            values.version = Some(version);
            let simulation = Simulation::new()
                .answering(Call::Gl(GlCall::CreateProgram), &[23])
                .answering(Call::Gl(GlCall::GetUniformLocation), &[4])
                .answering(Call::Gl(GlCall::GetProgramResourceIndex), &[1]);
            let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
            let program = gl.create_program().unwrap();
            assert_eq!(gl.uniform_location(&program, c"n0"), Some(4), "{version}");
            let found = gl.storage_block_index(&program, c"B0");
            assert_eq!(found == Ok(Some(1)), index, "{version}");
            let set = gl.storage_block_binding(&program, 1, 2);
            assert_eq!(set.is_ok(), binding, "{version}");
            let log = simulation.log();
            assert_eq!(log.len(), 2 + usize::from(index) + usize::from(binding));
        }
    }

    #[test]
    fn a_failed_simulated_query_finds_no_uniform_and_no_block() {
        let location = Call::Gl(GlCall::GetUniformLocation);
        let block = Call::Gl(GlCall::GetProgramResourceIndex);
        let mut values = SAMPLE.gl;
        values.version = Some("4.3 (Core Profile)");
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::CreateProgram), &[23])
            .failing(location, When::Always, 0x0501)
            .failing(block, When::Always, 0x0501);
        let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
        let program = gl.create_program().unwrap();
        assert_eq!(gl.uniform_location(&program, c"n0"), None);
        assert_eq!(gl.storage_block_index(&program, c"B0"), Ok(None));
        assert_eq!(simulation.unused_failures(), []);
    }

    /// 模擬の `glGetUniformLocation` に `value` を返させて、位置を引く。
    fn simulated_uniform(value: u64) -> Option<i32> {
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::CreateProgram), &[23])
            .answering(Call::Gl(GlCall::GetUniformLocation), &[value]);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let program = gl.create_program().unwrap();
        gl.uniform_location(&program, c"n0")
    }

    #[test]
    fn a_simulated_location_is_not_negative() {
        let max = u64::from(i32::MAX.cast_unsigned());
        assert_eq!(simulated_uniform(0), Some(0));
        assert_eq!(simulated_uniform(max), Some(i32::MAX));
        assert_eq!(simulated_uniform(u64::from(u32::MAX)), None);
    }

    #[test]
    #[should_panic(expected = "a simulated location is -1 or fits in a non-negative i32")]
    fn a_simulated_location_past_the_range_is_rejected() {
        let _ = simulated_uniform(0x8000_0000);
    }

    #[test]
    fn the_driver_dispatch_calls_pass_their_values() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(23);
        let program = gl.create_program().unwrap();
        let buffer = gl.create_buffer().unwrap();
        RECEIVED.take();
        gl.use_program(Some(&program));
        gl.bind_storage_range(2, &buffer, 256, 64);
        gl.set_uniform_u32(4, u32::MAX);
        // SAFETY: 模擬の関数はシェーダーを走らせず、メモリを読み書きしない。
        let dispatched = unsafe { gl.dispatch_compute([1, 2, 3]) };
        assert_eq!(dispatched, Ok(()));
        gl.use_program(None);
        assert_eq!(
            RECEIVED.take(),
            [
                "named 5 23",
                "bind range 0x90D2 2 25 256 64",
                "uniform 4 4294967295",
                "dispatch 1 2 3",
                "named 5 0",
            ]
        );
    }

    #[test]
    fn a_missing_dispatch_function_is_told_and_calls_no_gl_function() {
        let mut functions = functions();
        functions.0.dispatch_compute = None;
        let gl = driver(&functions);
        // SAFETY: 関数が無いので、GL を呼ばない。
        let dispatched = unsafe { gl.dispatch_compute([1, 1, 1]) };
        assert_eq!(dispatched, Err(MissingFunction));
        assert_eq!(RECEIVED.take(), Vec::<String>::new());
    }

    #[test]
    fn a_simulated_dispatch_follows_the_version_of_the_context() {
        for (version, found) in [
            ("3.3 (Core Profile)", false),
            ("4.3 (Core Profile)", true),
            ("OpenGL ES 3.0", false),
            ("OpenGL ES 3.1", true),
        ] {
            let mut values = SAMPLE.gl;
            values.version = Some(version);
            let simulation = Simulation::new();
            let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
            // SAFETY: 模擬はシェーダーを走らせず、メモリを読み書きしない。
            let dispatched = unsafe { gl.dispatch_compute([1, 2, 3]) };
            assert_eq!(dispatched.is_ok(), found, "{version}");
            assert_eq!(simulation.log().len(), usize::from(found), "{version}");
        }
    }

    #[test]
    fn the_driver_indirect_dispatch_calls_pass_their_values() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(23);
        let buffer = gl.create_buffer().unwrap();
        RECEIVED.take();
        gl.bind_buffer(Target::DispatchIndirect, Some(&buffer));
        // SAFETY: 模擬の関数はシェーダーを走らせず、メモリを読み書きしない。
        let dispatched = unsafe { gl.dispatch_compute_indirect(260) };
        assert_eq!(dispatched, Ok(()));
        gl.bind_buffer(Target::DispatchIndirect, None);
        assert_eq!(
            RECEIVED.take(),
            [
                "bind buffer 0x90EE 25",
                "dispatch indirect 260",
                "bind buffer 0x90EE 0",
            ]
        );
    }

    #[test]
    fn each_axis_of_the_work_group_limit_is_read_by_its_own_index() {
        let functions = functions();
        let gl = driver(&functions);
        RECEIVED.take();
        for (axis, value) in [
            (WorkGroupAxis::X, Some(65535)),
            (WorkGroupAxis::Y, Some(-1)),
            // 値を書かないドライバーは、0 になる。
            (WorkGroupAxis::Z, None),
        ] {
            INTEGER.set(value);
            let read = gl.max_compute_work_group_count(axis);
            assert_eq!(read, value.unwrap_or(0), "{axis:?}");
        }
        assert_eq!(
            RECEIVED.take(),
            ["integer 0x91BE 0", "integer 0x91BE 1", "integer 0x91BE 2"]
        );
    }

    #[test]
    fn a_missing_indirect_dispatch_function_is_told_and_calls_no_gl_function() {
        let mut functions = functions();
        functions.0.dispatch_compute_indirect = None;
        let gl = driver(&functions);
        RECEIVED.take();
        // SAFETY: 関数が無いので、GL を呼ばない。
        let dispatched = unsafe { gl.dispatch_compute_indirect(0) };
        assert_eq!(dispatched, Err(MissingFunction));
        assert_eq!(RECEIVED.take(), Vec::<String>::new());
    }

    #[test]
    fn a_simulated_indirect_dispatch_follows_the_version_of_the_context() {
        for (version, found) in [
            ("4.2 (Core Profile)", false),
            ("4.3 (Core Profile)", true),
            ("OpenGL ES 3.0", false),
            ("OpenGL ES 3.1", true),
        ] {
            let mut values = SAMPLE.gl;
            values.version = Some(version);
            let simulation = Simulation::new();
            let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
            // SAFETY: 模擬はシェーダーを走らせず、メモリを読み書きしない。
            let dispatched = unsafe { gl.dispatch_compute_indirect(8) };
            assert_eq!(dispatched.is_ok(), found, "{version}");
            let args: Vec<String> = simulation.log().into_iter().map(|one| one.args).collect();
            assert_eq!(args, vec!["8"; usize::from(found)], "{version}");
        }
    }

    #[test]
    fn a_simulated_work_group_limit_takes_the_next_answer_or_stays_zero_on_a_failure() {
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::GetIntegeriV), &[65535])
            .failing(Call::Gl(GlCall::GetIntegeriV), When::Nth(2), 0x0500);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        assert_eq!(gl.max_compute_work_group_count(WorkGroupAxis::Y), 65535);
        assert_eq!(gl.max_compute_work_group_count(WorkGroupAxis::Z), 0);
        let args: Vec<String> = simulation.log().into_iter().map(|one| one.args).collect();
        assert_eq!(args, ["0x91BE 1", "0x91BE 2"]);
    }

    // 返る長さは信じず、置き換え文字で伸びても上限のバイト数を超えない。
    #[test]
    fn a_log_is_bounded_and_keeps_to_character_boundaries() {
        let buffer = [b'x'; MESSAGE_BODY_LIMIT + 1];
        let over = i32::try_from(MESSAGE_BODY_LIMIT + 1).unwrap();
        for reported in [over, i32::MAX] {
            assert_eq!(bounded_log(&buffer, reported).len(), MESSAGE_BODY_LIMIT);
        }
        for negative in [-1, i32::MIN] {
            assert_eq!(bounded_log(&buffer, negative), "", "{negative}");
        }
        assert_eq!(bounded_log(b"ab", 100), "ab");
        assert_eq!(bounded_log(b"ab\0cd\0", 6), "ab");
        assert_eq!(bounded_log(b"\0cd", 3), "");
        assert_eq!(bounded_log(b"a\xffb", 3), "a\u{fffd}b");
        let invalid = [0xff_u8; MESSAGE_BODY_LIMIT];
        let log = bounded_log(&invalid, i32::try_from(invalid.len()).unwrap());
        assert_eq!(log, "\u{fffd}".repeat(MESSAGE_BODY_LIMIT / 3));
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
            let linked = gl.link_program(&program, &[&shaders[0], &shaders[1]]);
            assert_eq!(linked, succeeded, "{status:?}");
        }
    }

    /// 確保の関数を 1 回ずつ呼ぶ。どれも違う値を渡す。
    fn allocate_every_way(gl: &Current<'_>) {
        use texture::Target::{CubeMap, D2, D2Array, D3};
        let image = |target, level, size| Image {
            target,
            level,
            size,
        };
        let pixels = Pixels {
            external: 0x1908,
            data_type: 0x1401,
        };
        let texture = gl.create_texture().unwrap();
        gl.bind_texture(D2, Some(&texture));
        gl.set_nearest_filters(D2);
        gl.allocate_texture_storage(D2, 3, 0x8058, [8, 4, 1])
            .unwrap();
        gl.allocate_texture_storage(D2Array, 2, 0x8C43, [8, 4, 5])
            .unwrap();
        gl.allocate_texture_image(CubeMap, image(0x8516, 1, [7, 6, 6]), 0x8058, pixels);
        gl.allocate_texture_image(D3, image(0x806F, 2, [7, 6, 3]), 0x8058, pixels);
        gl.allocate_multisampled(Multisample::Storage, 4, 0x8058, [9, 5])
            .unwrap();
        gl.allocate_multisampled(Multisample::Image, 2, 0x8058, [9, 5])
            .unwrap();
        gl.bind_texture(D2, None);
        gl.delete_texture(texture);
        let renderbuffer = gl.create_renderbuffer().unwrap();
        gl.bind_renderbuffer(Some(&renderbuffer));
        gl.allocate_renderbuffer(None, 0x8CAC, [3, 2]).unwrap();
        gl.allocate_renderbuffer(Some(4), 0x8CAC, [3, 2]).unwrap();
        gl.bind_renderbuffer(None);
        gl.delete_renderbuffer(renderbuffer);
    }

    // GL-194〜GL-198
    #[test]
    fn driver_textures_pass_their_sizes_and_no_pixels() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(10);
        allocate_every_way(&gl);
        assert_eq!(
            RECEIVED.take(),
            [
                "bind texture 0x0DE1 14",
                "parameter 0x0DE1 0x2801 0x2600",
                "parameter 0x0DE1 0x2800 0x2600",
                "counted 1 0x0DE1 3 0x8058 8 4",
                "storage 3d 0x8C1A 2 0x8C43 8 4 5",
                "image 2d 0x8516 1 0x8058 7 6 0 0x1908 0x1401",
                "image 3d 0x806F 2 0x8058 7 6 3 0 0x1908 0x1401",
                "multisample 1 0x9100 4 0x8058 9 5 1",
                "multisample 2 0x9100 2 0x8058 9 5 1",
                "bind texture 0x0DE1 0",
                "delete 4 14",
                "bind renderbuffer 0x8D41 15",
                "renderbuffer 0x8D41 0x8CAC 3 2",
                "counted 2 0x8D41 4 0x8CAC 3 2",
                "bind renderbuffer 0x8D41 0",
                "delete 5 15",
            ]
        );
    }

    #[test]
    fn missing_texture_functions_are_told() {
        let mut functions = functions();
        let storage = |functions: &Functions| driver(functions).has_texture_storage();
        let multisample = |functions: &Functions| {
            [Multisample::Storage, Multisample::Image]
                .map(|call| driver(functions).has_multisample(call))
        };
        assert!(storage(&functions));
        assert_eq!(multisample(&functions), [true, true]);
        functions.0.tex_storage_2d_multisample = None;
        assert_eq!(multisample(&functions), [false, true]);
        functions.0.tex_image_2d_multisample = None;
        assert_eq!(multisample(&functions), [false, false]);
        let two = functions.0.tex_storage_2d.take();
        assert!(!storage(&functions));
        functions.0.tex_storage_2d = two;
        functions.0.tex_storage_3d = None;
        assert!(!storage(&functions));
    }

    #[test]
    fn a_missing_texture_function_is_not_called() {
        let mut functions = functions();
        functions.0.tex_storage_2d = None;
        functions.0.tex_storage_3d = None;
        functions.0.tex_storage_2d_multisample = None;
        functions.0.tex_image_2d_multisample = None;
        let gl = driver(&functions);
        for target in [texture::Target::D2, texture::Target::D2Array] {
            assert_eq!(
                gl.allocate_texture_storage(target, 1, 0x8058, [1, 1, 1]),
                Err(MissingFunction)
            );
        }
        for call in [Multisample::Storage, Multisample::Image] {
            assert_eq!(
                gl.allocate_multisampled(call, 4, 0x8058, [1, 1]),
                Err(MissingFunction)
            );
        }
        assert_eq!(RECEIVED.take(), [""; 0]);
    }

    #[test]
    fn simulated_textures_are_logged_with_their_arguments() {
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::GenTextures), &[1, 0])
            .answering(Call::Gl(GlCall::GenRenderbuffers), &[2, 0]);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        allocate_every_way(&gl);
        assert_eq!(gl.create_texture(), None);
        assert_eq!(gl.create_renderbuffer(), None);
        assert!(gl.has_texture_storage() && gl.has_multisample(Multisample::Image));
        let calls: Vec<String> = simulation
            .log()
            .iter()
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect();
        assert_eq!(
            calls,
            [
                "glGenTextures()",
                "glBindTexture(0x0DE1 1)",
                "glTexParameteri(0x0DE1 0x2801=0x2600)",
                "glTexParameteri(0x0DE1 0x2800=0x2600)",
                "glTexStorage2D(0x0DE1 3 0x8058 8x4)",
                "glTexStorage3D(0x8C1A 2 0x8C43 8x4x5)",
                "glTexImage2D(0x8516 1 0x8058 7x6 0x1908 0x1401)",
                "glTexImage3D(0x806F 2 0x8058 7x6x3 0x1908 0x1401)",
                "glTexStorage2DMultisample(0x9100 4 0x8058 9x5 fixed=1)",
                "glTexImage2DMultisample(0x9100 2 0x8058 9x5 fixed=1)",
                "glBindTexture(0x0DE1 0)",
                "glDeleteTextures(1)",
                "glGenRenderbuffers()",
                "glBindRenderbuffer(0x8D41 2)",
                "glRenderbufferStorage(0x8D41 0x8CAC 3x2)",
                "glRenderbufferStorageMultisample(0x8D41 4 0x8CAC 3x2)",
                "glBindRenderbuffer(0x8D41 0)",
                "glDeleteRenderbuffers(2)",
                "glGenTextures()",
                "glGenRenderbuffers()",
            ]
        );
        assert_eq!(simulation.unused_answers(), []);
    }

    /// sampler を 1 つ作り、整数と小数の項目を設定して消す。どれも違う値を渡す。
    fn use_a_sampler(gl: &Current<'_>) {
        let sampler = gl.create_sampler().unwrap();
        for setting in [
            Setting::Integer(IntegerParameter::MinFilter, 0x2703),
            Setting::Integer(IntegerParameter::WrapR, 0x812D),
            Setting::Float(FloatParameter::BorderColor, [0.25, 0.5, 0.75, 1.0]),
            Setting::Float(FloatParameter::MaxLod, [7.5, 0.0, 0.0, 0.0]),
        ] {
            gl.set_sampler(&sampler, setting);
        }
        gl.delete_sampler(sampler);
    }

    // GL-71
    #[test]
    fn driver_labels_pass_the_kind_the_name_and_the_text() {
        let mut functions = functions();
        let name = |value| NonZeroU32::new(value).unwrap();
        let (texture, renderbuffer) = (Texture(name(4)), Renderbuffer(name(5)));
        let sampler = Sampler(name(6));
        for (object, expected) in [
            (Named::Texture(&texture), "label 0x1702 4 -1 \"a b\""),
            (
                Named::Renderbuffer(&renderbuffer),
                "label 0x8D41 5 -1 \"a b\"",
            ),
            (Named::Sampler(&sampler), "label 0x82E6 6 -1 \"a b\""),
        ] {
            assert_eq!(driver(&functions).set_object_label(object, c"a b"), Ok(()));
            assert_eq!(RECEIVED.take(), [expected]);
        }
        functions.0.object_label = None;
        let gl = driver(&functions);
        let result = gl.set_object_label(Named::Sampler(&sampler), c"a");
        assert_eq!(result, Err(MissingFunction));
        assert_eq!(RECEIVED.take(), Vec::<String>::new());
    }

    // GL-307
    #[test]
    fn driver_debug_groups_need_both_functions_and_pass_the_text() {
        let mut functions = functions();
        let gl = driver(&functions);
        assert!(gl.has_debug_groups());
        assert_eq!(gl.push_debug_group(c"a b"), Ok(()));
        gl.pop_debug_group();
        drop(gl);
        assert_eq!(RECEIVED.take(), ["push 0x824A 0 -1 \"a b\"", "send 3"]);
        functions.0.pop_debug_group = None;
        assert!(!driver(&functions).has_debug_groups());
        functions.0.push_debug_group = None;
        let gl = driver(&functions);
        assert_eq!(gl.push_debug_group(c"a"), Err(MissingFunction));
        gl.pop_debug_group();
        assert_eq!(RECEIVED.take(), Vec::<String>::new());
    }

    // GL-205・GL-206・GL-210
    #[test]
    fn driver_samplers_pass_their_names_and_all_values() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(10);
        use_a_sampler(&gl);
        assert_eq!(
            RECEIVED.take(),
            [
                "sampler 16 0x2801 0x2703",
                "sampler 16 0x8072 0x812D",
                "sampler 16 0x1004 [0.25, 0.5, 0.75, 1.0]",
                "sampler 16 0x813B [7.5, 0.0, 0.0, 0.0]",
                "delete 6 16",
            ]
        );
        NAME.set(0);
        assert_eq!(gl.create_sampler(), None);
    }

    #[test]
    fn simulated_samplers_are_logged_with_their_arguments() {
        let create = Call::Gl(GlCall::GenSamplers);
        let simulation =
            Simulation::new()
                .answering(create, &[1, 0])
                .failing(create, When::Nth(3), 0x0505);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        use_a_sampler(&gl);
        assert_eq!([gl.create_sampler(), gl.create_sampler()], [None, None]);
        let calls: Vec<String> = simulation
            .log()
            .iter()
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect();
        assert_eq!(
            calls,
            [
                "glGenSamplers()",
                "glSamplerParameteri(1 0x2801=0x2703)",
                "glSamplerParameteri(1 0x8072=0x812D)",
                "glSamplerParameterfv(1 0x1004=[0.25, 0.5, 0.75, 1.0])",
                "glSamplerParameterfv(1 0x813B=[7.5, 0.0, 0.0, 0.0])",
                "glDeleteSamplers(1)",
                "glGenSamplers()",
                "glGenSamplers()",
            ]
        );
        assert_eq!(simulation.unused_answers(), []);
        assert_eq!(simulation.unused_failures(), []);
    }

    // GL-312・GL-316
    #[test]
    fn driver_queries_pass_their_names() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(10);
        gl.delete_query(gl.create_query().unwrap());
        assert_eq!(RECEIVED.take(), ["delete 7 17"]);
        NAME.set(0);
        assert_eq!(gl.create_query(), None);
    }

    // GL-313
    #[test]
    fn driver_queries_are_begun_ended_and_timed() {
        let mut functions = functions();
        NAME.set(10);
        let query = driver(&functions).create_query().unwrap();
        let gl = driver(&functions);
        assert!(gl.has_query_counter());
        gl.begin_query(query::Target::AnySamplesPassed, &query);
        gl.end_query(query::Target::AnySamplesPassedConservative);
        assert_eq!(gl.write_timestamp(&query), Ok(()));
        let expected = [
            "begin query 0x8C2F 17",
            "end query 0x8D6A",
            "query counter 17 0x8E28",
        ];
        assert_eq!(RECEIVED.take(), expected);

        drop(gl);
        functions.0.query_counter = None;
        let gl = driver(&functions);
        assert!(!gl.has_query_counter());
        assert_eq!(gl.write_timestamp(&query), Err(MissingFunction));
        assert_eq!(RECEIVED.take(), [""; 0]);
    }

    // GL-314
    #[test]
    fn driver_query_results_are_written_only_while_the_buffer_is_bound() {
        let mut functions = functions();
        NAME.set(10);
        let gl = driver(&functions);
        let buffer = gl.create_buffer().unwrap();
        let query = gl.create_query().unwrap();
        RECEIVED.take();

        INTEGER.set(Some(12));
        let results = [(&query, 0), (&query, 8)];
        assert_eq!(gl.write_results_to_buffer(&buffer, &results), Ok(()));
        let expected = [
            "bind buffer 0x9192 12",
            "query result 17 0x8866 0",
            "query result 17 0x8866 8",
            "bind buffer 0x9192 0",
        ];
        assert_eq!(RECEIVED.take(), expected);
        assert_eq!(gl.write_results_to_buffer(&buffer, &[]), Ok(()));
        assert_eq!(RECEIVED.take(), [""; 0]);

        // GL が束縛できたと答えないときは、読み出しを呼ばない。
        for answer in [None, Some(0), Some(13)] {
            INTEGER.set(answer);
            let result = gl.write_results_to_buffer(&buffer, &results);
            assert_eq!(result, Err(NoResultBuffer), "{answer:?}");
            assert_eq!(
                RECEIVED.take(),
                ["bind buffer 0x9192 12", "bind buffer 0x9192 0"],
                "{answer:?}"
            );
        }

        drop(gl);
        functions.0.get_query_object_ui64v = None;
        INTEGER.set(Some(12));
        let gl = driver(&functions);
        let result = gl.write_results_to_buffer(&buffer, &results);
        assert_eq!(result, Err(NoResultBuffer));
        assert_eq!(RECEIVED.take(), [""; 0]);
    }

    // GL-98・GL-314
    #[test]
    fn simulated_query_results_need_one_of_the_extensions() {
        let cases: [(&[&'static str], bool); 4] = [
            (&["GL_ARB_query_buffer_object"], true),
            (&["GL_AMD_query_buffer_object"], true),
            (&["GL_ARB_timer_query"], false),
            (&[], false),
        ];
        for (extensions, offered) in cases {
            let simulation = Simulation::new()
                .answering(Call::Gl(GlCall::GenBuffers), &[5])
                .answering(Call::Gl(GlCall::GenQueries), &[7]);
            let values = GlValues {
                extensions,
                ..SAMPLE.gl
            };
            let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
            let buffer = gl.create_buffer().unwrap();
            let query = gl.create_query().unwrap();
            let (result, calls) =
                simulation.during(|| gl.write_results_to_buffer(&buffer, &[(&query, 8)]));
            assert_eq!(result.is_ok(), offered, "{extensions:?}");
            let calls: Vec<String> = calls
                .iter()
                .map(|logged| format!("{}({})", logged.call.function(), logged.args))
                .collect();
            let mut expected = vec![
                "glBindBuffer(0x9192 5)".to_owned(),
                "glGetIntegerv(0x9193)".to_owned(),
            ];
            if offered {
                expected.push("glGetQueryObjectui64v(7 offset=8)".to_owned());
            }
            expected.push("glBindBuffer(0x9192 0)".to_owned());
            assert_eq!(calls, expected, "{extensions:?}");
        }
    }

    // GL-314
    #[test]
    fn simulated_query_results_are_refused_on_es_without_any_call() {
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::GenBuffers), &[5])
            .answering(Call::Gl(GlCall::GenQueries), &[7]);
        let values = GlValues {
            version: Some("OpenGL ES 3.2 Simulated"),
            extensions: &["GL_ARB_query_buffer_object"],
            ..SAMPLE.gl
        };
        let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
        let buffer = gl.create_buffer().unwrap();
        let query = gl.create_query().unwrap();
        let (result, calls) =
            simulation.during(|| gl.write_results_to_buffer(&buffer, &[(&query, 0)]));
        assert_eq!(result, Err(NoResultBuffer));
        assert_eq!(calls.len(), 0);
    }

    // GL-315
    #[test]
    fn driver_query_results_pass_their_arguments() {
        let mut functions = functions();
        NAME.set(10);
        let query = driver(&functions).create_query().unwrap();
        RECEIVED.take();
        // 64 ビットの模擬は値を書かない。
        assert_eq!(driver(&functions).query_result(&query), 0);
        functions.0.get_query_object_ui64v = None;
        let gl = driver(&functions);
        assert_eq!(gl.query_result(&query), u64::from(u32::MAX));
        let received = RECEIVED.take();
        assert_eq!(received.len(), 2, "{received:?}");
        assert!(
            received[0].starts_with("query result 17 0x8866 "),
            "{received:?}"
        );
        assert_eq!(received[1], "query uint 17 0x8866");
    }

    // GL-315
    #[test]
    fn simulated_query_results_are_widened_on_es() {
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::GenQueries), &[7])
            .answering(Call::Gl(GlCall::GetQueryObjectui64v), &[u64::MAX])
            .answering(Call::Gl(GlCall::GetQueryObjectuiv), &[1]);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let query = gl.create_query().unwrap();
        assert_eq!(gl.query_result(&query), u64::MAX);
        let values = GlValues {
            version: Some("OpenGL ES 3.0 Simulated"),
            ..SAMPLE.gl
        };
        let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
        assert_eq!(gl.query_result(&query), 1);
        assert_eq!(simulation.unused_answers(), []);
    }

    // GL-277
    #[test]
    fn a_driver_memory_barrier_passes_the_bits_and_needs_its_function() {
        let mut functions = functions();
        let gl = driver(&functions);
        assert!(gl.has_memory_barrier());
        assert_eq!(gl.memory_barrier(0x2001), Ok(()));
        assert_eq!(RECEIVED.take(), ["memory barrier 0x2001"]);

        drop(gl);
        functions.0.memory_barrier = None;
        let gl = driver(&functions);
        assert!(!gl.has_memory_barrier());
        assert_eq!(gl.memory_barrier(0x2001), Err(MissingFunction));
        assert_eq!(RECEIVED.take(), [""; 0]);
    }

    // GL-277
    #[test]
    fn a_simulated_memory_barrier_exists_from_gl_4_2_and_gles_3_1() {
        for (version, expected) in [
            ("3.3", false),
            ("4.1", false),
            ("4.2", true),
            ("OpenGL ES 3.0", false),
            ("OpenGL ES 3.1", true),
        ] {
            let simulation = Simulation::new();
            let mut values = SAMPLE.gl;
            values.version = Some(version);
            let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
            assert_eq!(gl.has_memory_barrier(), expected, "{version}");
            assert_eq!(gl.memory_barrier(0x0008).is_ok(), expected, "{version}");
            let sent: Vec<String> = simulation.log().into_iter().map(|call| call.args).collect();
            assert_eq!(sent.len(), usize::from(expected), "{version}");
        }
    }

    #[test]
    fn simulated_queries_are_logged_with_their_arguments() {
        let simulation = Simulation::new().answering(Call::Gl(GlCall::GenQueries), &[7]);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let query = gl.create_query().unwrap();
        gl.begin_query(query::Target::AnySamplesPassed, &query);
        gl.end_query(query::Target::AnySamplesPassed);
        assert_eq!(gl.write_timestamp(&query), Ok(()));
        let values = GlValues {
            version: Some("OpenGL ES 3.2 Simulated"),
            ..SAMPLE.gl
        };
        let gl = Current::simulated(&simulation, &values, Box::new(Nothing));
        assert_eq!(gl.write_timestamp(&query), Err(MissingFunction));
        let calls: Vec<String> = simulation
            .log()
            .iter()
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect();
        assert_eq!(
            calls,
            [
                "glGenQueries()",
                "glBeginQuery(0x8C2F 7)",
                "glEndQuery(0x8C2F)",
                "glQueryCounter(7 0x8E28)",
            ]
        );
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
        assert_eq!(gl.sync_signaled(&first), Some(true));
        assert!(gl.delete_sync(second).is_none());
        assert!(gl.delete_sync(first).is_none());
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

    // GL-308・GL-310
    #[test]
    fn flush_and_finish_reach_their_own_functions() {
        let functions = functions();
        let gl = driver(&functions);
        gl.flush();
        gl.finish();
        assert_eq!(RECEIVED.take(), ["send 1", "send 2"]);

        let simulation = Simulation::new();
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        gl.finish();
        gl.flush();
        let log = simulation.log();
        let calls: Vec<Call> = log.iter().map(|logged| logged.call).collect();
        assert_eq!(calls, [Call::Gl(GlCall::Finish), Call::Gl(GlCall::Flush)]);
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
            assert_eq!(gl.sync_signaled(&sync), Some(signaled), "{status:?}");
        }
    }

    // GL-305
    #[test]
    fn a_wait_flushes_and_passes_at_most_the_largest_signed_timeout() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(31);
        let sync = gl.create_sync().unwrap();
        RECEIVED.take();
        INTEGER.set(Some(0x911A));
        for timeout in [0, 5, 0x7FFF_FFFF, 0x8000_0000, u32::MAX] {
            assert_eq!(gl.client_wait_sync(&sync, timeout), WaitStatus::Signaled);
        }
        assert_eq!(
            RECEIVED.take(),
            [
                "client wait 31 1 0",
                "client wait 31 1 5",
                "client wait 31 1 2147483647",
                "client wait 31 1 2147483647",
                "client wait 31 1 2147483647",
            ]
        );
    }

    // GL-305
    #[test]
    fn a_wait_tells_the_four_results_and_any_other_apart() {
        let functions = functions();
        let gl = driver(&functions);
        NAME.set(31);
        let sync = gl.create_sync().unwrap();
        for (result, status) in [
            (Some(0x911A), WaitStatus::Signaled),
            (Some(0x911B), WaitStatus::TimedOut),
            (Some(0x911C), WaitStatus::Signaled),
            (Some(0x911D), WaitStatus::Failed),
            (Some(0x9119), WaitStatus::Unexpected(0x9119)),
            (None, WaitStatus::Unexpected(0)),
        ] {
            INTEGER.set(result);
            assert_eq!(gl.client_wait_sync(&sync, 1), status, "{result:?}");
        }
    }

    #[test]
    fn a_sync_of_another_function_table_reaches_no_gl_function() {
        let (own, other) = (functions(), functions());
        let (gl, stranger) = (driver(&own), driver(&other));
        NAME.set(31);
        INTEGER.set(Some(GL_SIGNALED));
        let sync = gl.create_sync().unwrap();
        RECEIVED.take();
        assert_eq!(stranger.sync_signaled(&sync), None);
        assert_eq!(
            stranger.client_wait_sync(&sync, 1),
            WaitStatus::OtherContext
        );
        let returned = stranger.delete_sync(sync).unwrap_or_else(|| unreachable!());
        assert_eq!(RECEIVED.take(), [""; 0]);
        // 返ってきた物は、作った印で消せる。
        assert!(gl.delete_sync(returned).is_none());
        assert_eq!(RECEIVED.take(), ["delete sync 31"]);
    }

    #[test]
    fn a_sync_of_another_simulation_reaches_no_gl_function() {
        let simulation = Simulation::new().answering(Call::Gl(GlCall::FenceSync), &[7]);
        let other = Simulation::new();
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let again = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let stranger = Current::simulated(&other, &SAMPLE.gl, Box::new(Nothing));
        let sync = gl.create_sync().unwrap();
        assert_eq!(stranger.sync_signaled(&sync), None);
        assert_eq!(
            stranger.client_wait_sync(&sync, 1),
            WaitStatus::OtherContext
        );
        assert_eq!(other.log().len(), 0);
        // 同じ模擬の別の印には渡せる。
        assert!(again.delete_sync(sync).is_none());
        assert_eq!(simulation.log().len(), 2);
    }

    // GL-305
    #[test]
    fn simulated_waits_are_logged_with_their_names_and_timeouts() {
        let wait = Call::Gl(GlCall::ClientWaitSync);
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::FenceSync), &[7])
            .answering(wait, &[0x911B, 0x911C])
            .failing(wait, When::Nth(3), 0x0501);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let sync = gl.create_sync().unwrap();
        let results = [5, u32::MAX, 0].map(|timeout| gl.client_wait_sync(&sync, timeout));
        assert_eq!(
            results,
            [
                WaitStatus::TimedOut,
                WaitStatus::Signaled,
                WaitStatus::Failed
            ]
        );
        let calls: Vec<String> = simulation
            .log()
            .iter()
            .map(|logged| format!("{}({})", logged.call.function(), logged.args))
            .collect();
        assert_eq!(
            calls,
            [
                "glFenceSync()",
                "glClientWaitSync(7 5)",
                "glClientWaitSync(7 2147483647)",
                "glClientWaitSync(7 0)",
            ]
        );
        assert_eq!(simulation.unused_answers(), []);
        assert_eq!(simulation.unused_failures(), []);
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
        assert_eq!(signaled, [Some(false), Some(true), Some(false)]);
        assert!(gl.delete_sync(sync).is_none());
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
        // SAFETY: `functions` の関数は context を使わないので、current の条件も、表と context の対応の条件も要らない。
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
        assert!(gl.link_program(&program, &[&vertex, &fragment]));
        assert!(!gl.link_program(&program, &[&fragment, &vertex]));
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
        assert!(!gl.link_program(&program, &[&shader, &shader]));
        assert_eq!(simulation.unused_failures(), Vec::<Failure>::new());
    }

    #[test]
    fn a_program_without_shaders_is_not_linked() {
        let simulation = Simulation::new()
            .answering(Call::Gl(GlCall::CreateProgram), &[81])
            .answering(Call::Gl(GlCall::GetProgramiv), &[1]);
        let gl = Current::simulated(&simulation, &SAMPLE.gl, Box::new(Nothing));
        let program = gl.create_program().unwrap();
        let (linked, logged) = simulation.during(|| gl.link_program(&program, &[]));
        assert!(!linked);
        assert!(logged.is_empty());
        // 成否の答えは、問い合わせていないので残る。
        assert_eq!(simulation.unused_answers().len(), 1);
    }
}
