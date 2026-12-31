//! GL の関数を番地から読み込み、context の版と拡張で関数の表を作る（TASK-2599 のポインタ）。
//!
//! 番地の引き方（EGL・WGL・利用者の context）は呼び手が持つ。版か拡張が持たない関数は、番地が引けても表に入れない。
//! `eglGetProcAddress` は、context が持たない関数の名前にも null でない番地を返すことがあるため。

use std::ffi::{CStr, c_void};
use std::mem::{size_of, transmute_copy};

use super::super::version::{ContextVersion, Rejection, required_version};
use super::*;

/// 表を作れなかった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in super::super) enum LoadError {
    /// 版を読めないか、下限に満たない。
    Version(Rejection),
    /// context の版か拡張が持つはずの、無くては動かない関数の番地を引けない。中は関数の名前。
    MissingFunction(&'static CStr),
}

impl LoadError {
    /// 失敗の文に載せる原因。版の失敗は、値の形でなく文にする。
    pub(in super::super) fn cause(&self) -> String {
        match self {
            Self::Version(rejection) => rejection.to_string(),
            other => format!("{other:?}"),
        }
    }
}

/// `address` を関数の番地として扱えるか。0 のほか、1・2・3・-1 も、引けなかったことを表す値とする。
pub(in super::super) fn is_function_address(address: *const c_void) -> bool {
    !matches!(address.addr(), 0..=3 | usize::MAX)
}

/// 番地の引き方。名前は GL の関数の名前。
struct Addresses<'a>(&'a mut dyn FnMut(&CStr) -> *const c_void);

impl Addresses<'_> {
    /// `name` の番地を関数ポインタにする。名前が `None` か、番地を引けなければ `None`。
    ///
    /// # Safety
    ///
    /// `F` は、`name` の GL の関数の宣言と同じ署名の関数ポインタであること。
    unsafe fn optional<F: Copy>(&mut self, name: Option<&CStr>) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        let address = (self.0)(name?);
        if !is_function_address(address) {
            return None;
        }
        // SAFETY: 番地は null でなく、`F` は呼び手が保証する署名の関数ポインタで、大きさはポインタと同じ。
        Some(unsafe { transmute_copy::<*const c_void, F>(&address) })
    }

    /// `optional` と同じ番地を引き、引けなければ名前を返す。
    ///
    /// # Safety
    ///
    /// `optional` と同じ。
    unsafe fn required<F: Copy>(&mut self, name: &'static CStr) -> Result<F, LoadError> {
        // SAFETY: 呼び手が `optional` の条件を保証している。
        unsafe { self.optional(Some(name)) }.ok_or(LoadError::MissingFunction(name))
    }
}

/// context の版と拡張。版で分かれる関数を表に入れるかを決める。
struct Offered {
    context: ContextVersion,
    extensions: Vec<String>,
}

impl Offered {
    fn extension(&self, name: &str) -> bool {
        self.extensions.iter().any(|listed| listed == name)
    }

    /// デスクトップの GL が `version` 以上か。GLES では偽。
    fn desktop(&self, version: (u8, u8)) -> bool {
        matches!(self.context, ContextVersion::Desktop(found, _) if found >= version)
    }

    /// GLES が `version` 以上か。デスクトップの GL では偽。
    fn es(&self, version: (u8, u8)) -> bool {
        matches!(self.context, ContextVersion::Es(found) if found >= version)
    }

    fn is_es(&self) -> bool {
        matches!(self.context, ContextVersion::Es(_))
    }

    /// `glBufferStorage` の名前。持たなければ `None`。版では決めず、`storage_offered` と同じく拡張の名前で決める。
    fn buffer_storage(&self) -> Option<&'static CStr> {
        if !super::super::buffer::storage_offered(Some(&self.extensions)) {
            None
        } else if self.is_es() {
            Some(c"glBufferStorageEXT")
        } else {
            Some(c"glBufferStorage")
        }
    }

    /// debug の関数の名前。持たなければ `None`。GLES 3.2 より前の版が拡張で持つときは `es_extension`、ほかは `standard`。
    fn debug(&self, standard: &'static CStr, es_extension: &'static CStr) -> Option<&'static CStr> {
        if self.desktop((4, 3)) || self.es((3, 2)) {
            Some(standard)
        } else if !self.extension("GL_KHR_debug") {
            None
        } else if self.is_es() {
            Some(es_extension)
        } else {
            Some(standard)
        }
    }

    /// `glTexStorage2D`・`glTexStorage3D` を持つか。
    fn texture_storage(&self) -> bool {
        self.desktop((4, 2)) || self.es((3, 0)) || self.extension("GL_ARB_texture_storage")
    }

    /// `glTexStorage2DMultisample` を持つか。
    fn multisample_storage(&self) -> bool {
        self.desktop((4, 3))
            || self.es((3, 1))
            || (!self.is_es() && self.extension("GL_ARB_texture_storage_multisample"))
    }
}

/// context の版と拡張の名前を読む。
///
/// # Safety
///
/// `load` と同じ。
unsafe fn offered(addresses: &mut Addresses<'_>) -> Result<Offered, LoadError> {
    // SAFETY: `GetString` は `glGetString` の宣言と同じ署名。
    let get_string = unsafe { addresses.required::<GetString>(c"glGetString") }?;
    // SAFETY: context は current（`load` の条件）。`GL_VERSION` は `glGetString` が受ける値。
    let text = unsafe { get_string(StringName::Version as u32) };
    // SAFETY: `text` は null か、context が在る間は変わらない NUL 終端の文字列。
    let text = unsafe { copy_text(text) }.map(replaced);
    // 下限に満たない版は `glGetStringi` を持たないことがあるので、版を先に照らす。
    let context = required_version(text).map_err(LoadError::Version)?;
    // SAFETY: 型は、それぞれの名前の GL の関数の宣言と同じ署名。
    let (get_stringi, get_integerv) = unsafe {
        (
            addresses.required::<GetStringi>(c"glGetStringi")?,
            addresses.required::<GetIntegerv>(c"glGetIntegerv")?,
        )
    };
    let mut count = 0;
    // SAFETY: context は current（版は下限以上）。`GL_NUM_EXTENSIONS` は値を 1 つだけ書き、`count` はその 1 つの `i32`。
    unsafe { get_integerv(IntegerName::NUM_EXTENSIONS.0, &raw mut count) };
    let extensions = (0..u32::try_from(count).unwrap_or(0))
        .map(|index| {
            // SAFETY: context は current。`GL_EXTENSIONS` は `glGetStringi` が受ける名前で、範囲の外には null が返る。
            let text = unsafe { get_stringi(GL_EXTENSIONS, index) };
            // SAFETY: `text` は null か、context が在る間は変わらない NUL 終端の文字列。
            unsafe { copy_text(text) }.map(replaced)
        })
        .collect::<Option<Vec<_>>>()
        // 一覧を読み切れないときは、どの拡張も持たないとする。
        .unwrap_or_default();
    Ok(Offered {
        context,
        extensions,
    })
}

/// このスレッドで current の context の関数の表を作る。表は、その context だけの印を作るのに使う。
///
/// # Safety
///
/// - GL の context がこのスレッドで current で、この呼び出しの間は current のままであること。
/// - `address` は、GL の関数の名前に、その context のその関数（仕様の宣言どおりの署名で、`extern "system"` の呼び方）の番地か、
///   引けないことを示す値（null。1・2・3・-1 も有効な関数のアドレスとして扱わない）を返すこと。context が持たない名前には、
///   呼ばれない限り何を返してもよい。
/// - 返した番地は、表が在る間、読み込まれたままであること。
/// - 表は context ごとに作り、別の context の印に使わないこと（`Current::new` の条件）。
pub(in super::super) unsafe fn load(
    address: &mut dyn FnMut(&CStr) -> *const c_void,
) -> Result<Functions, LoadError> {
    let mut a = Addresses(address);
    // SAFETY: 呼び手が `load` の条件を保証している。
    let has = unsafe { offered(&mut a) }?;
    let when = |offered: bool, name: &'static CStr| offered.then_some(name);
    // 版か拡張で分かれる関数の名前。`None` は、context が持たないので引かない。
    let buffer_storage = has.buffer_storage();
    let object_label = has.debug(c"glObjectLabel", c"glObjectLabelKHR");
    let push_debug_group = has.debug(c"glPushDebugGroup", c"glPushDebugGroupKHR");
    let pop_debug_group = has.debug(c"glPopDebugGroup", c"glPopDebugGroupKHR");
    let debug_message_callback = has.debug(c"glDebugMessageCallback", c"glDebugMessageCallbackKHR");
    let tex_storage_2d = when(has.texture_storage(), c"glTexStorage2D");
    let tex_storage_3d = when(has.texture_storage(), c"glTexStorage3D");
    let tex_storage_2d_multisample = when(has.multisample_storage(), c"glTexStorage2DMultisample");
    let memory_barrier = when(has.context.has_memory_barriers(), c"glMemoryBarrier");
    let get_program_resource_index = when(
        has.context.has_program_interface_query(),
        c"glGetProgramResourceIndex",
    );
    let shader_storage_block_binding = when(
        has.context.has_storage_block_binding(),
        c"glShaderStorageBlockBinding",
    );
    let dispatch_compute = when(has.context.has_compute_shaders(), c"glDispatchCompute");
    let dispatch_compute_indirect = when(
        has.context.has_compute_shaders(),
        c"glDispatchComputeIndirect",
    );
    // デスクトップの下限の版が必ず持ち、GLES には無い関数。
    let get_buffer_sub_data = when(!has.is_es(), c"glGetBufferSubData");
    let tex_image_2d_multisample = when(!has.is_es(), c"glTexImage2DMultisample");
    let query_counter = when(!has.is_es(), c"glQueryCounter");
    let get_query_object_ui64v = when(!has.is_es(), c"glGetQueryObjectui64v");
    // SAFETY: 欄の型は、引く名前の GL の関数の宣言と同じ署名（`FunctionPointers` の欄の名前と型が対応する）。
    let pointers = unsafe {
        FunctionPointers {
            get_string: a.required(c"glGetString")?,
            get_stringi: a.required(c"glGetStringi")?,
            get_integerv: a.required(c"glGetIntegerv")?,
            get_integeri_v: a.required(c"glGetIntegeri_v")?,
            get_error: a.required(c"glGetError")?,
            pixel_storei: a.required(c"glPixelStorei")?,
            gen_vertex_arrays: a.required(c"glGenVertexArrays")?,
            bind_vertex_array: a.required(c"glBindVertexArray")?,
            delete_vertex_arrays: a.required(c"glDeleteVertexArrays")?,
            gen_buffers: a.required(c"glGenBuffers")?,
            bind_buffer: a.required(c"glBindBuffer")?,
            buffer_data: a.required(c"glBufferData")?,
            buffer_sub_data: a.required(c"glBufferSubData")?,
            buffer_storage: a.optional(buffer_storage),
            copy_buffer_sub_data: a.required(c"glCopyBufferSubData")?,
            delete_buffers: a.required(c"glDeleteBuffers")?,
            get_buffer_sub_data: a.optional(get_buffer_sub_data),
            map_buffer_range: a.required(c"glMapBufferRange")?,
            unmap_buffer: a.required(c"glUnmapBuffer")?,
            flush_mapped_buffer_range: a.required(c"glFlushMappedBufferRange")?,
            gen_framebuffers: a.required(c"glGenFramebuffers")?,
            delete_framebuffers: a.required(c"glDeleteFramebuffers")?,
            create_shader: a.required(c"glCreateShader")?,
            shader_source: a.required(c"glShaderSource")?,
            compile_shader: a.required(c"glCompileShader")?,
            get_shaderiv: a.required(c"glGetShaderiv")?,
            delete_shader: a.required(c"glDeleteShader")?,
            get_shader_info_log: a.required(c"glGetShaderInfoLog")?,
            create_program: a.required(c"glCreateProgram")?,
            attach_shader: a.required(c"glAttachShader")?,
            link_program: a.required(c"glLinkProgram")?,
            get_programiv: a.required(c"glGetProgramiv")?,
            delete_program: a.required(c"glDeleteProgram")?,
            get_program_info_log: a.required(c"glGetProgramInfoLog")?,
            get_uniform_location: a.required(c"glGetUniformLocation")?,
            get_program_resource_index: a.optional(get_program_resource_index),
            shader_storage_block_binding: a.optional(shader_storage_block_binding),
            use_program: a.required(c"glUseProgram")?,
            bind_buffer_range: a.required(c"glBindBufferRange")?,
            uniform_1ui: a.required(c"glUniform1ui")?,
            dispatch_compute: a.optional(dispatch_compute),
            dispatch_compute_indirect: a.optional(dispatch_compute_indirect),
            fence_sync: a.required(c"glFenceSync")?,
            get_synciv: a.required(c"glGetSynciv")?,
            client_wait_sync: a.required(c"glClientWaitSync")?,
            delete_sync: a.required(c"glDeleteSync")?,
            object_label: a.optional(object_label),
            push_debug_group: a.optional(push_debug_group),
            pop_debug_group: a.optional(pop_debug_group),
            enable: a.required(c"glEnable")?,
            debug_message_callback: a.optional(debug_message_callback),
            flush: a.required(c"glFlush")?,
            finish: a.required(c"glFinish")?,
            gen_textures: a.required(c"glGenTextures")?,
            bind_texture: a.required(c"glBindTexture")?,
            delete_textures: a.required(c"glDeleteTextures")?,
            tex_parameteri: a.required(c"glTexParameteri")?,
            tex_image_2d: a.required(c"glTexImage2D")?,
            tex_image_3d: a.required(c"glTexImage3D")?,
            tex_sub_image_2d: a.required(c"glTexSubImage2D")?,
            tex_sub_image_3d: a.required(c"glTexSubImage3D")?,
            compressed_tex_sub_image_2d: a.required(c"glCompressedTexSubImage2D")?,
            compressed_tex_sub_image_3d: a.required(c"glCompressedTexSubImage3D")?,
            tex_storage_2d: a.optional(tex_storage_2d),
            tex_storage_3d: a.optional(tex_storage_3d),
            tex_storage_2d_multisample: a.optional(tex_storage_2d_multisample),
            tex_image_2d_multisample: a.optional(tex_image_2d_multisample),
            gen_renderbuffers: a.required(c"glGenRenderbuffers")?,
            bind_renderbuffer: a.required(c"glBindRenderbuffer")?,
            delete_renderbuffers: a.required(c"glDeleteRenderbuffers")?,
            renderbuffer_storage: a.required(c"glRenderbufferStorage")?,
            renderbuffer_storage_multisample: a.required(c"glRenderbufferStorageMultisample")?,
            gen_samplers: a.required(c"glGenSamplers")?,
            sampler_parameteri: a.required(c"glSamplerParameteri")?,
            sampler_parameterfv: a.required(c"glSamplerParameterfv")?,
            delete_samplers: a.required(c"glDeleteSamplers")?,
            gen_queries: a.required(c"glGenQueries")?,
            delete_queries: a.required(c"glDeleteQueries")?,
            begin_query: a.required(c"glBeginQuery")?,
            end_query: a.required(c"glEndQuery")?,
            query_counter: a.optional(query_counter),
            get_query_object_ui64v: a.optional(get_query_object_ui64v),
            get_query_object_uiv: a.required(c"glGetQueryObjectuiv")?,
            memory_barrier: a.optional(memory_barrier),
        }
    };
    // デスクトップで必ず要る関数の番地が引けなければ、表を作らない。
    let desktop_only = [
        (get_buffer_sub_data, pointers.get_buffer_sub_data.is_some()),
        (
            tex_image_2d_multisample,
            pointers.tex_image_2d_multisample.is_some(),
        ),
        (query_counter, pointers.query_counter.is_some()),
        (
            get_query_object_ui64v,
            pointers.get_query_object_ui64v.is_some(),
        ),
    ];
    for (name, found) in desktop_only {
        if let (Some(name), false) = (name, found) {
            return Err(LoadError::MissingFunction(name));
        }
    }
    // SAFETY: どの欄も、欄の名前の GL の関数の番地（`load` の条件）。必須の欄の関数は下限の版（GL 3.3・GLES 3.0）に在り、
    // `Option` の欄は版か拡張が持つときだけ `Some`。
    Ok(unsafe { Functions::new(pointers) })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// 模擬の context の版と拡張。
    #[derive(Clone, Default)]
    struct Context {
        version: Option<&'static CStr>,
        extensions: &'static [&'static CStr],
    }

    thread_local! {
        static CONTEXT: RefCell<Context> = RefCell::default();
    }

    unsafe extern "system" fn get_string(name: u32) -> *const u8 {
        let version = CONTEXT.with_borrow(|context| context.version);
        match version {
            Some(text) if name == StringName::Version as u32 => text.as_ptr().cast(),
            _ => std::ptr::null(),
        }
    }

    unsafe extern "system" fn get_stringi(name: u32, index: u32) -> *const u8 {
        assert_eq!(name, GL_EXTENSIONS);
        let text = CONTEXT.with_borrow(|context| context.extensions.get(index as usize).copied());
        text.map_or(std::ptr::null(), |text| text.as_ptr().cast())
    }

    unsafe extern "system" fn get_integerv(name: u32, data: *mut i32) {
        assert_eq!(name, IntegerName::NUM_EXTENSIONS.0);
        let count = CONTEXT.with_borrow(|context| context.extensions.len());
        // SAFETY: 呼び手は、書ける 1 つの `i32` を渡す。
        unsafe { *data = i32::try_from(count).unwrap() };
    }

    /// 読み込みの結果と、引いた名前の順。版と拡張を読む 3 つ以外の番地は、呼ばれない目印（名前の順の番号）。
    fn run(
        version: &'static CStr,
        extensions: &'static [&'static CStr],
        missing: &[&CStr],
        null: usize,
    ) -> (Result<Functions, LoadError>, Vec<String>) {
        CONTEXT.set(Context {
            version: Some(version),
            extensions,
        });
        let mut names: Vec<String> = Vec::new();
        let mut address = |name: &CStr| -> *const c_void {
            let text = name.to_str().unwrap().to_owned();
            let index = names.iter().position(|listed| *listed == text);
            let index = index.unwrap_or_else(|| {
                names.push(text);
                names.len() - 1
            });
            if missing.contains(&name) {
                return std::ptr::without_provenance(null);
            }
            match name.to_bytes() {
                b"glGetString" => get_string as *const c_void,
                b"glGetStringi" => get_stringi as *const c_void,
                b"glGetIntegerv" => get_integerv as *const c_void,
                _ => std::ptr::without_provenance(0x1000 + 16 * index),
            }
        };
        // SAFETY: 3 つは上の模擬の関数で署名が同じ。ほかの番地は、この試験では呼ばない。
        let result = unsafe { load(&mut address) };
        (result, names)
    }

    /// 表の欄と、その欄に入るべき番地の名前。欄が増えると、分解でコンパイルに失敗する。
    fn fields(functions: &Functions) -> Vec<(Option<usize>, &'static str)> {
        let FunctionPointers {
            // 版と拡張を読む 3 つは、模擬の関数が入るので、呼ぶ側で照らす。
            get_string: _,
            get_stringi: _,
            get_integerv: _,
            get_integeri_v,
            get_error,
            pixel_storei,
            gen_vertex_arrays,
            bind_vertex_array,
            delete_vertex_arrays,
            gen_buffers,
            bind_buffer,
            buffer_data,
            buffer_sub_data,
            copy_buffer_sub_data,
            delete_buffers,
            map_buffer_range,
            unmap_buffer,
            flush_mapped_buffer_range,
            gen_framebuffers,
            delete_framebuffers,
            create_shader,
            shader_source,
            compile_shader,
            get_shaderiv,
            delete_shader,
            get_shader_info_log,
            create_program,
            attach_shader,
            link_program,
            get_programiv,
            delete_program,
            get_program_info_log,
            get_uniform_location,
            get_program_resource_index,
            shader_storage_block_binding,
            use_program,
            bind_buffer_range,
            uniform_1ui,
            dispatch_compute,
            dispatch_compute_indirect,
            fence_sync,
            get_synciv,
            client_wait_sync,
            delete_sync,
            enable,
            debug_message_callback,
            flush,
            finish,
            gen_textures,
            bind_texture,
            delete_textures,
            tex_parameteri,
            tex_image_2d,
            tex_image_3d,
            tex_sub_image_2d,
            tex_sub_image_3d,
            compressed_tex_sub_image_2d,
            compressed_tex_sub_image_3d,
            gen_renderbuffers,
            bind_renderbuffer,
            delete_renderbuffers,
            renderbuffer_storage,
            renderbuffer_storage_multisample,
            gen_samplers,
            sampler_parameteri,
            sampler_parameterfv,
            delete_samplers,
            gen_queries,
            delete_queries,
            begin_query,
            end_query,
            buffer_storage,
            get_buffer_sub_data,
            object_label,
            tex_storage_2d,
            tex_storage_3d,
            tex_storage_2d_multisample,
            tex_image_2d_multisample,
            push_debug_group,
            pop_debug_group,
            query_counter,
            get_query_object_ui64v,
            get_query_object_uiv,
            memory_barrier,
        } = functions.0;
        vec![
            (Some(get_error as usize), "glGetError"),
            (Some(pixel_storei as usize), "glPixelStorei"),
            (Some(gen_vertex_arrays as usize), "glGenVertexArrays"),
            (Some(bind_vertex_array as usize), "glBindVertexArray"),
            (Some(delete_vertex_arrays as usize), "glDeleteVertexArrays"),
            (Some(gen_buffers as usize), "glGenBuffers"),
            (Some(bind_buffer as usize), "glBindBuffer"),
            (Some(buffer_data as usize), "glBufferData"),
            (Some(buffer_sub_data as usize), "glBufferSubData"),
            (Some(copy_buffer_sub_data as usize), "glCopyBufferSubData"),
            (Some(delete_buffers as usize), "glDeleteBuffers"),
            (Some(map_buffer_range as usize), "glMapBufferRange"),
            (Some(unmap_buffer as usize), "glUnmapBuffer"),
            (
                Some(flush_mapped_buffer_range as usize),
                "glFlushMappedBufferRange",
            ),
            (Some(gen_framebuffers as usize), "glGenFramebuffers"),
            (Some(delete_framebuffers as usize), "glDeleteFramebuffers"),
            (Some(create_shader as usize), "glCreateShader"),
            (Some(shader_source as usize), "glShaderSource"),
            (Some(compile_shader as usize), "glCompileShader"),
            (Some(get_shaderiv as usize), "glGetShaderiv"),
            (Some(delete_shader as usize), "glDeleteShader"),
            (Some(get_shader_info_log as usize), "glGetShaderInfoLog"),
            (Some(create_program as usize), "glCreateProgram"),
            (Some(attach_shader as usize), "glAttachShader"),
            (Some(link_program as usize), "glLinkProgram"),
            (Some(get_programiv as usize), "glGetProgramiv"),
            (Some(delete_program as usize), "glDeleteProgram"),
            (Some(get_program_info_log as usize), "glGetProgramInfoLog"),
            (Some(get_uniform_location as usize), "glGetUniformLocation"),
            (
                get_program_resource_index.map(|f| f as usize),
                "glGetProgramResourceIndex",
            ),
            (
                shader_storage_block_binding.map(|f| f as usize),
                "glShaderStorageBlockBinding",
            ),
            (Some(use_program as usize), "glUseProgram"),
            (Some(bind_buffer_range as usize), "glBindBufferRange"),
            (Some(uniform_1ui as usize), "glUniform1ui"),
            (dispatch_compute.map(|f| f as usize), "glDispatchCompute"),
            (
                dispatch_compute_indirect.map(|f| f as usize),
                "glDispatchComputeIndirect",
            ),
            (Some(get_integeri_v as usize), "glGetIntegeri_v"),
            (Some(fence_sync as usize), "glFenceSync"),
            (Some(get_synciv as usize), "glGetSynciv"),
            (Some(client_wait_sync as usize), "glClientWaitSync"),
            (Some(delete_sync as usize), "glDeleteSync"),
            (Some(enable as usize), "glEnable"),
            (Some(flush as usize), "glFlush"),
            (Some(finish as usize), "glFinish"),
            (Some(gen_textures as usize), "glGenTextures"),
            (Some(bind_texture as usize), "glBindTexture"),
            (Some(delete_textures as usize), "glDeleteTextures"),
            (Some(tex_parameteri as usize), "glTexParameteri"),
            (Some(tex_image_2d as usize), "glTexImage2D"),
            (Some(tex_image_3d as usize), "glTexImage3D"),
            (Some(tex_sub_image_2d as usize), "glTexSubImage2D"),
            (Some(tex_sub_image_3d as usize), "glTexSubImage3D"),
            (
                Some(compressed_tex_sub_image_2d as usize),
                "glCompressedTexSubImage2D",
            ),
            (
                Some(compressed_tex_sub_image_3d as usize),
                "glCompressedTexSubImage3D",
            ),
            (Some(gen_renderbuffers as usize), "glGenRenderbuffers"),
            (Some(bind_renderbuffer as usize), "glBindRenderbuffer"),
            (Some(delete_renderbuffers as usize), "glDeleteRenderbuffers"),
            (Some(renderbuffer_storage as usize), "glRenderbufferStorage"),
            (
                Some(renderbuffer_storage_multisample as usize),
                "glRenderbufferStorageMultisample",
            ),
            (Some(gen_samplers as usize), "glGenSamplers"),
            (Some(sampler_parameteri as usize), "glSamplerParameteri"),
            (Some(sampler_parameterfv as usize), "glSamplerParameterfv"),
            (Some(delete_samplers as usize), "glDeleteSamplers"),
            (Some(gen_queries as usize), "glGenQueries"),
            (Some(delete_queries as usize), "glDeleteQueries"),
            (Some(begin_query as usize), "glBeginQuery"),
            (Some(end_query as usize), "glEndQuery"),
            (Some(get_query_object_uiv as usize), "glGetQueryObjectuiv"),
            (buffer_storage.map(|f| f as usize), "glBufferStorage"),
            (
                get_buffer_sub_data.map(|f| f as usize),
                "glGetBufferSubData",
            ),
            (object_label.map(|f| f as usize), "glObjectLabel"),
            (tex_storage_2d.map(|f| f as usize), "glTexStorage2D"),
            (tex_storage_3d.map(|f| f as usize), "glTexStorage3D"),
            (
                tex_storage_2d_multisample.map(|f| f as usize),
                "glTexStorage2DMultisample",
            ),
            (
                tex_image_2d_multisample.map(|f| f as usize),
                "glTexImage2DMultisample",
            ),
            (push_debug_group.map(|f| f as usize), "glPushDebugGroup"),
            (pop_debug_group.map(|f| f as usize), "glPopDebugGroup"),
            (query_counter.map(|f| f as usize), "glQueryCounter"),
            (
                get_query_object_ui64v.map(|f| f as usize),
                "glGetQueryObjectui64v",
            ),
            (memory_barrier.map(|f| f as usize), "glMemoryBarrier"),
            (
                debug_message_callback.map(|f| f as usize),
                "glDebugMessageCallback",
            ),
        ]
    }

    #[test]
    fn each_field_holds_the_address_of_its_own_name() {
        let extensions = &[c"GL_ARB_buffer_storage"];
        let (result, names) = run(c"4.6 vendor", extensions, &[], 0);
        let functions = result.unwrap();
        for (found, name) in fields(&functions) {
            let index = names.iter().position(|listed| listed == name).unwrap();
            assert_eq!(found, Some(0x1000 + 16 * index), "{name}");
        }
        let get_string = get_string as *const () as usize;
        assert_eq!(functions.0.get_string as usize, get_string);
        let get_stringi = get_stringi as *const () as usize;
        assert_eq!(functions.0.get_stringi as usize, get_stringi);
        let get_integerv = get_integerv as *const () as usize;
        assert_eq!(functions.0.get_integerv as usize, get_integerv);
    }

    /// 版と拡張で分かれる欄。名前は、その版の context で引いた名前（引かなければ `-`）。
    fn split(version: &'static CStr, extensions: &'static [&'static CStr]) -> String {
        let (result, names) = run(version, extensions, &[], 0);
        let p = result.unwrap().0;
        let name = |address: Option<usize>| match address {
            Some(address) => names[(address - 0x1000) / 16]
                .trim_start_matches("gl")
                .to_owned(),
            None => "-".to_owned(),
        };
        [
            name(p.buffer_storage.map(|f| f as usize)),
            name(p.get_buffer_sub_data.map(|f| f as usize)),
            name(p.object_label.map(|f| f as usize)),
            name(p.tex_storage_2d.map(|f| f as usize)),
            name(p.tex_storage_2d_multisample.map(|f| f as usize)),
            name(p.tex_image_2d_multisample.map(|f| f as usize)),
            name(p.push_debug_group.map(|f| f as usize)),
            name(p.pop_debug_group.map(|f| f as usize)),
            name(p.query_counter.map(|f| f as usize)),
            name(p.get_query_object_ui64v.map(|f| f as usize)),
            name(p.memory_barrier.map(|f| f as usize)),
            name(p.get_program_resource_index.map(|f| f as usize)),
            name(p.shader_storage_block_binding.map(|f| f as usize)),
            name(p.dispatch_compute.map(|f| f as usize)),
            name(p.dispatch_compute_indirect.map(|f| f as usize)),
        ]
        .join(" ")
    }

    // GL-29
    #[test]
    fn the_debug_callback_function_is_loaded_only_where_it_is_offered() {
        const DEBUG: &[&CStr] = &[c"GL_KHR_debug"];
        for (version, extensions, expected) in [
            (c"3.3", &[][..], None),
            (c"3.3", DEBUG, Some("glDebugMessageCallback")),
            (c"4.3", &[], Some("glDebugMessageCallback")),
            (c"OpenGL ES 3.0", &[], None),
            (c"OpenGL ES 3.1", DEBUG, Some("glDebugMessageCallbackKHR")),
            (c"OpenGL ES 3.2", &[], Some("glDebugMessageCallback")),
        ] {
            let (result, names) = run(version, extensions, &[], 0);
            let found = result.unwrap().0.debug_message_callback;
            let found = found.map(|f| names[(f as usize - 0x1000) / 16].as_str());
            assert_eq!(found, expected, "{version:?} {extensions:?}");
        }
    }

    // GL-176
    #[test]
    fn versions_and_extensions_choose_the_optional_functions() {
        const ALL_DESKTOP: &[&CStr] = &[
            c"GL_ARB_buffer_storage",
            c"GL_KHR_debug",
            c"GL_ARB_texture_storage",
            c"GL_ARB_texture_storage_multisample",
        ];
        const ALL_ES: &[&CStr] = &[
            c"GL_EXT_buffer_storage",
            c"GL_KHR_debug",
            // デスクトップの拡張の名前は、GLES では見ない。
            c"GL_ARB_texture_storage_multisample",
        ];
        const G: &str = "GetBufferSubData";
        const T: &str = "TexStorage2D";
        const M: &str = "TexStorage2DMultisample";
        const I: &str = "TexImage2DMultisample";
        const P: &str = "PushDebugGroup PopDebugGroup";
        const Q: &str = "QueryCounter";
        const R: &str = "GetQueryObjectui64v";
        const B: &str = "MemoryBarrier";
        const X: &str = "GetProgramResourceIndex";
        const S: &str = "ShaderStorageBlockBinding";
        const D: &str = "DispatchCompute";
        const E: &str = "DispatchComputeIndirect";
        for (version, extensions, expected) in [
            (
                c"3.3",
                &[][..],
                format!("- {G} - - - {I} - - {Q} {R} - - - - -"),
            ),
            (
                c"3.3",
                ALL_DESKTOP,
                format!("BufferStorage {G} ObjectLabel {T} {M} {I} {P} {Q} {R} - - - - -"),
            ),
            (
                c"4.1",
                &[],
                format!("- {G} - - - {I} - - {Q} {R} - - - - -"),
            ),
            (
                c"4.2",
                &[],
                format!("- {G} - {T} - {I} - - {Q} {R} {B} - - - -"),
            ),
            (
                c"4.3",
                &[],
                format!("- {G} ObjectLabel {T} {M} {I} {P} {Q} {R} {B} {X} {S} {D} {E}"),
            ),
            (
                c"OpenGL ES 3.0",
                &[],
                format!("- - - {T} - - - - - - - - - - -"),
            ),
            (
                c"OpenGL ES 3.0",
                ALL_ES,
                format!(
                    "BufferStorageEXT - ObjectLabelKHR {T} - - PushDebugGroupKHR PopDebugGroupKHR - - - - - - -"
                ),
            ),
            (
                c"OpenGL ES 3.1",
                &[],
                format!("- - - {T} {M} - - - - - {B} {X} - {D} {E}"),
            ),
            (
                c"OpenGL ES 3.2",
                &[],
                format!("- - ObjectLabel {T} {M} - {P} - - {B} {X} - {D} {E}"),
            ),
        ] {
            assert_eq!(
                split(version, extensions),
                expected,
                "{version:?} {extensions:?}"
            );
        }
    }

    // GL-4
    #[test]
    fn a_context_below_the_minimum_loads_nothing_but_the_version() {
        for version in [c"3.2", c"OpenGL ES 2.0", c"nonsense"] {
            let (result, names) = run(version, &[], &[], 0);
            assert!(matches!(result, Err(LoadError::Version(_))), "{version:?}");
            assert_eq!(names, ["glGetString"]);
        }
    }

    #[test]
    fn an_old_context_without_the_newer_queries_is_reported_by_its_version() {
        let missing = [c"glGetStringi", c"glGetIntegerv"];
        let (result, _) = run(c"OpenGL ES 2.0", &[], &missing, 0);
        let old = Rejection::TooOld(ContextVersion::Es((2, 0)));
        assert_eq!(result.err(), Some(LoadError::Version(old)));
    }

    #[test]
    fn a_required_function_without_an_address_is_named() {
        for null in [0, 1, 2, 3, usize::MAX] {
            for name in [
                c"glGetString",
                c"glGetIntegeri_v",
                c"glFenceSync",
                c"glGetBufferSubData",
                c"glTexImage2DMultisample",
                c"glQueryCounter",
                c"glGetQueryObjectui64v",
            ] {
                let (result, _) = run(c"3.3", &[], &[name], null);
                assert_eq!(
                    result.err(),
                    Some(LoadError::MissingFunction(name)),
                    "{null}"
                );
            }
        }
    }

    #[test]
    fn an_optional_function_without_an_address_is_left_out() {
        let extensions = &[c"GL_ARB_buffer_storage"];
        let missing = [
            c"glBufferStorage",
            c"glObjectLabel",
            c"glPushDebugGroup",
            c"glTexStorage2D",
            c"glMemoryBarrier",
            c"glDispatchComputeIndirect",
        ];
        let (result, _) = run(c"4.6", extensions, &missing, 0);
        let p = result.unwrap().0;
        assert!(p.buffer_storage.is_none());
        assert!(p.object_label.is_none());
        assert!(p.push_debug_group.is_none());
        assert!(p.pop_debug_group.is_some());
        assert!(p.tex_storage_2d.is_none());
        assert!(p.memory_barrier.is_none());
        assert!(p.dispatch_compute_indirect.is_none());
        assert!(p.dispatch_compute.is_some());
        assert!(p.tex_storage_3d.is_some());
    }
}
