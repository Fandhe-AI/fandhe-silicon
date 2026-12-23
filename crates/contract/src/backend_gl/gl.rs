//! GL の背後実装の、EGL と WGL の両方の側で使う子モジュール。

#![cfg_attr(not(test), expect(dead_code, reason = "called only from tests"))]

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

/// 整数の問い合わせの名前。値を 1 つだけ書く名前に限る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IntegerName(u32);

impl IntegerName {
    /// `GL_MAX_TEXTURE_SIZE`。
    pub(super) const MAX_TEXTURE_SIZE: Self = Self(0x0D33);
    /// `GL_NUM_EXTENSIONS`。
    pub(super) const NUM_EXTENSIONS: Self = Self(0x821D);
    /// `GL_MAX_SHADER_STORAGE_BLOCK_SIZE`。
    pub(super) const MAX_SHADER_STORAGE_BLOCK_SIZE: Self = Self(0x90DE);
}

/// 番号を 16 進の 4 桁で書く。
impl std::fmt::Display for IntegerName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:#06X}", self.0)
    }
}
